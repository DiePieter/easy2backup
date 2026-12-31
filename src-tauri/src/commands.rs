use crate::activity::{Activity, RunningWork};
use crate::destinations::{build_backend, cloud::detect_all_cloud_folders};
use crate::email;
use crate::engine::{apply_retention, restore_snapshot, run_backup_job};
use crate::models::{
    AUTO_LOCK_MINUTES,
    AppSettings, AppStateData, BackupJob, BackupProgressEvent, CloudDetectionResult,
    ConnectionTestResult, Destination, EmailSettings, RestoreRequest, RestoreResult, RunLog,
    RunStatus, UpdateCheckResult,
};
use crate::scheduler::compute_next_run;
use crate::secrets;
use crate::storage::StateStore;
use chrono::Utc;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_notification::NotificationExt;
use uuid::Uuid;

pub struct AppRuntime {
    pub store: StateStore,
    pub activity: Activity,
}

fn send_toast(app: &AppHandle, show: bool, title: &str, body: &str) {
    if !show {
        return;
    }
    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .show();
}

pub async fn execute_job_internal(
    app: AppHandle,
    store: StateStore,
    activity: Activity,
    job_id: String,
) -> Result<RunLog, String> {
    let job_name = store
        .read()
        .jobs
        .into_iter()
        .find(|j| j.id == job_id)
        .map(|j| j.name)
        .ok_or_else(|| "Backup job not found.".to_string())?;
    // Held until this function returns; read the state only once it is held.
    let guard = activity.start_backup(&job_id, &job_name)?;
    let cancel_flag = guard.cancel.clone();

    let snapshot_state = store.read();
    let mut job = snapshot_state
        .jobs
        .iter()
        .find(|j| j.id == job_id)
        .cloned()
        .ok_or_else(|| "Backup job not found.".to_string())?;
    secrets::hydrate_job(&mut job);

    let mut destination = snapshot_state
        .destinations
        .iter()
        .find(|d| d.id == job.destination_id)
        .cloned()
        .ok_or_else(|| "Destination not found for this job.".to_string())?;
    secrets::hydrate_destination(&mut destination);

    let previous_snapshot = snapshot_state
        .snapshots
        .iter()
        .filter(|s| s.job_id == job.id)
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
        .cloned();

    let default_exclusions = snapshot_state.settings.default_exclusions.clone();
    let show_notifications = snapshot_state.settings.show_notifications;
    let email_settings = snapshot_state.settings.email.clone();

    // Mark job as running
    let _ = store.update(|state| {
        if let Some(j) = state.jobs.iter_mut().find(|j| j.id == job_id) {
            j.last_status = Some(RunStatus::Running);
            j.last_run_at = Some(Utc::now());
        }
    });
    let _ = app.emit("easy2backup://state-changed", ());

    let app_for_progress = app.clone();
    let job_for_thread = job.clone();
    let dest_for_thread = destination.clone();
    let result = tokio::task::spawn_blocking(move || {
        run_backup_job(
            &job_for_thread,
            &dest_for_thread,
            &default_exclusions,
            previous_snapshot.as_ref(),
            &cancel_flag,
            move |evt: BackupProgressEvent| {
                let _ = app_for_progress.emit("easy2backup://progress", evt);
            },
        )
    })
    .await
    .map_err(|e| format!("Backup worker panicked: {e}"))?;

    let (log, new_snapshot) = result;

    let _ = store.update(|state| {
        if let Some(snap) = new_snapshot.clone() {
            state.snapshots.insert(0, snap);
            // Apply retention policy for snapshot mode (local + remote)
            let pruned = apply_retention(&job, Some(&destination), &state.snapshots);
            if !pruned.is_empty() {
                state.snapshots.retain(|s| !pruned.contains(&s.id));
            }
        }

        state.logs.insert(0, log.clone());
        if state.logs.len() > 500 {
            state.logs.truncate(500);
        }

        if let Some(j) = state.jobs.iter_mut().find(|j| j.id == job_id) {
            j.last_run_at = Some(log.started_at);
            j.last_status = Some(log.status.clone());
            j.last_error = if log.status == RunStatus::Failed {
                Some(log.message.clone())
            } else {
                None
            };
            j.next_run_at = compute_next_run(&j.schedule, Utc::now());
        }
    });

    let toast_title = match log.status {
        RunStatus::Success => format!("Easy2Backup: {} completed", job.name),
        RunStatus::Warning => format!("Easy2Backup: {} finished with warnings", job.name),
        RunStatus::Failed => format!("Easy2Backup: {} failed", job.name),
        RunStatus::Running => format!("Easy2Backup: {} running", job.name),
    };
    send_toast(&app, show_notifications, &toast_title, &log.message);

    // Send SMTP email notification in background if configured for this job & status
    if email::should_send_email(&email_settings, &job.id, &log.status) {
        let smtp_password = secrets::get_smtp_password();
        let (subject, body) = email::build_backup_email_content(&log);
        let email_cfg = email_settings.clone();
        let email_guard = activity.start_email(&job.name).ok();
        tokio::task::spawn_blocking(move || {
            let _email_guard = email_guard;
            let _ = email::send_email_sync(&email_cfg, smtp_password.as_deref(), &subject, &body);
        });
    }

    drop(guard);
    let _ = app.emit("easy2backup://state-changed", ());

    Ok(log)
}

#[tauri::command]
pub fn get_state(runtime: State<'_, AppRuntime>) -> AppStateData {
    runtime.store.read()
}

#[tauri::command]
pub fn save_destination(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    mut destination: Destination,
) -> Result<Destination, String> {
    if destination.id.trim().is_empty() {
        destination.id = Uuid::new_v4().to_string();
        destination.created_at = Utc::now();
    }
    secrets::store_and_strip_destination_secrets(&mut destination)?;

    let saved = destination.clone();
    runtime.store.update(|state| {
        if let Some(existing) = state.destinations.iter_mut().find(|d| d.id == saved.id) {
            *existing = saved.clone();
        } else {
            state.destinations.push(saved.clone());
        }
    })?;
    let _ = app.emit("easy2backup://state-changed", ());
    Ok(saved)
}

#[tauri::command]
pub fn delete_destination(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
) -> Result<(), String> {
    runtime.store.update(|state| {
        if state.jobs.iter().any(|j| j.destination_id == id) {
            return Err("Cannot delete a destination that is still used by a backup job.".to_string());
        }
        state.destinations.retain(|d| d.id != id);
        Ok(())
    })??;
    secrets::delete_destination_secrets(&id);
    let _ = app.emit("easy2backup://state-changed", ());
    Ok(())
}

#[tauri::command]
pub async fn test_destination(mut destination: Destination) -> ConnectionTestResult {
    secrets::hydrate_destination(&mut destination);
    let backend = build_backend(&destination);
    backend.test_connection().await
}

#[tauri::command]
pub fn detect_cloud_folders() -> Vec<CloudDetectionResult> {
    detect_all_cloud_folders()
}

#[tauri::command]
pub fn save_job(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    mut job: BackupJob,
) -> Result<BackupJob, String> {
    if job.id.trim().is_empty() {
        job.id = Uuid::new_v4().to_string();
        job.created_at = Utc::now();
    }
    secrets::store_and_strip_job_secret(&mut job)?;
    job.next_run_at = if job.enabled {
        compute_next_run(&job.schedule, Utc::now())
    } else {
        None
    };

    let saved = job.clone();
    runtime.store.update(|state| {
        if let Some(existing) = state.jobs.iter_mut().find(|j| j.id == saved.id) {
            *existing = saved.clone();
        } else {
            state.jobs.push(saved.clone());
        }
    })?;
    let _ = app.emit("easy2backup://state-changed", ());
    Ok(saved)
}

#[tauri::command]
pub fn delete_job(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
) -> Result<(), String> {
    runtime.store.update(|state| {
        state.jobs.retain(|j| j.id != id);
    })?;
    secrets::delete_job_secrets(&id);
    let _ = app.emit("easy2backup://state-changed", ());
    Ok(())
}

#[tauri::command]
pub fn toggle_job(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    runtime.store.update(|state| {
        if let Some(j) = state.jobs.iter_mut().find(|j| j.id == id) {
            j.enabled = enabled;
            j.next_run_at = if enabled {
                compute_next_run(&j.schedule, Utc::now())
            } else {
                None
            };
        }
    })?;
    let _ = app.emit("easy2backup://state-changed", ());
    Ok(())
}

#[tauri::command]
pub async fn run_job_now(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    id: String,
) -> Result<RunLog, String> {
    execute_job_internal(
        app,
        runtime.store.clone(),
        runtime.activity.clone(),
        id,
    )
    .await
}

#[tauri::command]
pub fn cancel_job(runtime: State<'_, AppRuntime>, id: String) -> Result<bool, String> {
    Ok(runtime.activity.cancel(&id))
}

/// Backups, restores and email reports that an update would cut off.
#[tauri::command]
pub fn running_work(runtime: State<'_, AppRuntime>) -> Vec<RunningWork> {
    runtime.activity.running()
}

#[tauri::command]
pub fn cancel_all_backups(runtime: State<'_, AppRuntime>) {
    runtime.activity.cancel_all();
}

/// Returns true, and holds back new backups, if nothing is running.
#[tauri::command]
pub fn begin_update(runtime: State<'_, AppRuntime>) -> bool {
    runtime.activity.begin_update()
}

#[tauri::command]
pub fn end_update(runtime: State<'_, AppRuntime>) {
    runtime.activity.end_update();
}

#[tauri::command]
pub async fn restore_from_snapshot(
    runtime: State<'_, AppRuntime>,
    request: RestoreRequest,
) -> Result<RestoreResult, String> {
    let state = runtime.store.read();
    let snapshot = state
        .snapshots
        .iter()
        .find(|s| s.id == request.snapshot_id)
        .cloned()
        .ok_or_else(|| "Snapshot not found.".to_string())?;
    let _guard = runtime.activity.start_restore(&snapshot.job_name)?;

    let mut destination = state
        .jobs
        .iter()
        .find(|j| j.id == snapshot.job_id)
        .and_then(|j| state.destinations.iter().find(|d| d.id == j.destination_id))
        .cloned();
    if let Some(ref mut dest) = destination {
        secrets::hydrate_destination(dest);
    }

    tokio::task::spawn_blocking(move || {
        restore_snapshot(&snapshot, destination.as_ref(), &request)
    })
    .await
    .map_err(|e| format!("Restore worker panicked: {e}"))?
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let saved = settings.clone();
    runtime.store.update(|state| {
        state.settings = saved.clone();
    })?;
    let _ = app.emit("easy2backup://state-changed", ());
    Ok(saved)
}

#[tauri::command]
pub fn clear_logs(app: AppHandle, runtime: State<'_, AppRuntime>) -> Result<(), String> {
    runtime.store.update(|state| {
        state.logs.clear();
    })?;
    let _ = app.emit("easy2backup://state-changed", ());
    Ok(())
}

#[tauri::command]
pub fn verify_app_lock(password: String) -> bool {
    secrets::verify_app_lock_password(&password)
}

/// Closes the app. With App Lock on, only the right password does.
#[tauri::command]
pub fn quit_app(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    password: String,
) -> Result<(), String> {
    if runtime.store.app_lock_enabled() && !secrets::verify_app_lock_password(&password) {
        return Err("Incorrect password. Please try again.".to_string());
    }
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub fn set_app_lock(
    app: AppHandle,
    runtime: State<'_, AppRuntime>,
    enabled: bool,
    scope: String,
    auto_lock_minutes: u32,
    password: Option<String>,
    current_password: Option<String>,
) -> Result<AppSettings, String> {
    let currently_enabled = runtime.store.read().settings.app_lock_enabled;

    // Require current password to disable or change an existing lock
    if currently_enabled {
        let curr = current_password.as_deref().unwrap_or("");
        if !secrets::verify_app_lock_password(curr) {
            return Err("Current password is incorrect.".to_string());
        }
    }

    if !AUTO_LOCK_MINUTES.contains(&auto_lock_minutes) {
        return Err("Choose one of the listed auto-lock times.".to_string());
    }

    let normalized_scope = if scope == "settings" {
        "settings".to_string()
    } else {
        "app".to_string()
    };

    if enabled {
        if let Some(ref pwd) = password {
            if !pwd.trim().is_empty() {
                secrets::set_app_lock_password(pwd)?;
            } else if !currently_enabled {
                return Err("Please enter a password to enable App Lock.".to_string());
            }
        } else if !currently_enabled {
            return Err("Please enter a password to enable App Lock.".to_string());
        }
    } else {
        secrets::clear_app_lock_password();
    }

    let updated = runtime.store.update(|state| {
        state.settings.app_lock_enabled = enabled;
        state.settings.app_lock_scope = normalized_scope;
        state.settings.auto_lock_minutes = auto_lock_minutes;
        state.settings.clone()
    })?;

    let _ = app.emit("easy2backup://state-changed", ());
    Ok(updated)
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let core = cleaned.split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn check_updates_sync(manifest_url: &str) -> UpdateCheckResult {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let url = manifest_url.trim();
    if url.is_empty() {
        return UpdateCheckResult {
            current_version: current.clone(),
            latest_version: None,
            update_available: false,
            release_url: None,
            notes: None,
            message: format!(
                "You are on v{current}. Set an Update Feed URL (e.g. your GitHub Releases API URL) to enable remote update checks."
            ),
        };
    }

    let client = match reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent(format!("Easy2Backup/{current}"))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return UpdateCheckResult {
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: None,
                notes: None,
                message: format!("Failed to initialize update client: {e}"),
            };
        }
    };

    let resp = match client.get(url).send() {
        Ok(r) => r,
        Err(e) => {
            return UpdateCheckResult {
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: None,
                notes: None,
                message: format!("Could not reach update server: {e}"),
            };
        }
    };

    if !resp.status().is_success() {
        return UpdateCheckResult {
            current_version: current,
            latest_version: None,
            update_available: false,
            release_url: None,
            notes: None,
            message: format!("Update server returned HTTP {}.", resp.status()),
        };
    }

    let raw = match resp.text() {
        Ok(t) => t,
        Err(e) => {
            return UpdateCheckResult {
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: None,
                notes: None,
                message: format!("Failed reading update response: {e}"),
            };
        }
    };

    let body: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            return UpdateCheckResult {
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: None,
                notes: None,
                message: format!("Invalid JSON in update manifest: {e}"),
            };
        }
    };

    // Supports both GitHub Releases API (`tag_name`, `html_url`, `body`)
    // and simple custom JSON manifests (`version`, `url`, `notes`).
    let latest = body
        .get("tag_name")
        .or_else(|| body.get("version"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_start_matches('v').trim_start_matches('V').to_string());
    let release_url = body
        .get("html_url")
        .or_else(|| body.get("url"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let notes = body
        .get("body")
        .or_else(|| body.get("notes"))
        .and_then(|v| v.as_str())
        .map(|s| s.chars().take(400).collect::<String>());

    let update_available = match (parse_semver(&current), latest.as_deref().and_then(parse_semver))
    {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    };

    let message = match (&latest, update_available) {
        (Some(lat), true) => format!("Update available: v{lat} (you have v{current})."),
        (Some(lat), false) => format!("You're up to date (v{current}, latest is v{lat})."),
        (None, _) => "Update manifest did not contain a valid version field.".to_string(),
    };

    UpdateCheckResult {
        current_version: current,
        latest_version: latest,
        update_available,
        release_url,
        notes,
        message,
    }
}

#[tauri::command]
pub fn save_smtp_password(password: String) -> Result<(), String> {
    if password.trim().is_empty() {
        secrets::clear_smtp_password();
        Ok(())
    } else {
        secrets::set_smtp_password(&password)
    }
}

#[tauri::command]
pub async fn send_test_email(
    email_settings: EmailSettings,
    smtp_password: Option<String>,
) -> Result<(), String> {
    let pwd = smtp_password
        .filter(|p| !p.trim().is_empty())
        .or_else(secrets::get_smtp_password);

    tokio::task::spawn_blocking(move || {
        email::send_email_sync(
            &email_settings,
            pwd.as_deref(),
            "[Easy2Backup] Test Email Notification",
            "Your Easy2Backup SMTP email notifications are configured and working properly.",
        )
    })
    .await
    .map_err(|e| format!("Test email worker panicked: {e}"))?
}

#[tauri::command]
pub async fn check_for_updates(
    runtime: State<'_, AppRuntime>,
    manifest_url: Option<String>,
) -> Result<UpdateCheckResult, String> {
    let url = manifest_url
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| runtime.store.read().settings.update_manifest_url);

    tokio::task::spawn_blocking(move || check_updates_sync(&url))
        .await
        .map_err(|e| format!("Update check panicked: {e}"))
}

#[tauri::command]
pub fn snapshot_helper_installed() -> bool {
    crate::shadow::is_installed()
}

/// Installs the snapshot helper. Windows asks the user for administrator approval.
#[tauri::command]
pub async fn install_snapshot_helper() -> Result<(), String> {
    tokio::task::spawn_blocking(crate::shadow::request_install)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn remove_snapshot_helper() -> Result<(), String> {
    tokio::task::spawn_blocking(crate::shadow::request_remove)
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions() {
        assert_eq!(parse_semver("0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("v1.2.3-beta.1"), Some((1, 2, 3)));
        assert!(parse_semver("v0.2.0").unwrap() > parse_semver("0.1.9").unwrap());
        assert!(!(parse_semver("0.1.0").unwrap() > parse_semver("0.1.0").unwrap()));
    }
}
