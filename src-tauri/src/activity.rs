//! Tracks work that must not be cut off, so an update can wait for it.

use crate::models::{AppStateData, RunLog, RunStatus};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// An update normally closes the app within seconds. If it never does, stop
/// holding back backups after this long.
const UPDATE_HOLD: Duration = Duration::from_secs(600);

struct Running {
    label: String,
    cancel: Arc<AtomicBool>,
    stoppable: bool,
}

#[derive(Default)]
struct Inner {
    running: BTreeMap<String, Running>,
    updating_since: Option<Instant>,
}

#[derive(Clone, Default)]
pub struct Activity(Arc<Mutex<Inner>>);

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningWork {
    pub label: String,
    /// Backups can be stopped early; restores and email reports only finish.
    pub stoppable: bool,
}

/// Marks work as running until it is dropped.
pub struct ActivityGuard {
    activity: Activity,
    key: String,
    pub cancel: Arc<AtomicBool>,
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        self.activity.lock().running.remove(&self.key);
    }
}

impl Inner {
    fn is_updating(&self) -> bool {
        self.updating_since.is_some_and(|t| t.elapsed() < UPDATE_HOLD)
    }
}

impl Activity {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn start(&self, key: String, label: String, stoppable: bool) -> Result<ActivityGuard, String> {
        let mut inner = self.lock();
        if inner.is_updating() {
            return Err("An update is being installed. Try again after Easy2Backup restarts.".into());
        }
        if inner.running.contains_key(&key) {
            return Err("This backup job is already running.".to_string());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        inner.running.insert(
            key.clone(),
            Running { label, cancel: cancel.clone(), stoppable },
        );
        Ok(ActivityGuard { activity: self.clone(), key, cancel })
    }

    pub fn start_backup(&self, job_id: &str, name: &str) -> Result<ActivityGuard, String> {
        self.start(job_id.to_string(), format!("Backup: {name}"), true)
    }

    pub fn start_restore(&self, name: &str) -> Result<ActivityGuard, String> {
        self.start(format!("restore:{}", Uuid::new_v4()), format!("Restore: {name}"), false)
    }

    pub fn start_email(&self, name: &str) -> Result<ActivityGuard, String> {
        self.start(format!("email:{}", Uuid::new_v4()), format!("Email report: {name}"), false)
    }

    pub fn running(&self) -> Vec<RunningWork> {
        self.lock()
            .running
            .values()
            .map(|r| RunningWork { label: r.label.clone(), stoppable: r.stoppable })
            .collect()
    }

    /// Asks one backup to stop after its current file. False if it is not running.
    pub fn cancel(&self, job_id: &str) -> bool {
        match self.lock().running.get(job_id) {
            Some(r) => {
                r.cancel.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    pub fn cancel_all(&self) {
        for r in self.lock().running.values() {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// If nothing is running, holds back new work for an update and returns true.
    /// Only one update can go ahead at a time.
    pub fn begin_update(&self) -> bool {
        let mut inner = self.lock();
        if !inner.running.is_empty() || inner.is_updating() {
            return false;
        }
        inner.updating_since = Some(Instant::now());
        true
    }

    /// The update did not go ahead, so work may start again.
    pub fn end_update(&self) {
        self.lock().updating_since = None;
    }
}

/// Records backups that were still running when the app last closed. Their
/// schedule is left alone, so a missed scheduled run can catch up.
pub fn record_interrupted_backups(state: &mut AppStateData, now: DateTime<Utc>) {
    const MESSAGE: &str = "Backup interrupted: Easy2Backup closed or the PC shut down before it finished. Run it again to complete it.";
    for job in &mut state.jobs {
        if job.last_status != Some(RunStatus::Running) {
            continue;
        }
        job.last_status = Some(RunStatus::Failed);
        job.last_error = Some(MESSAGE.to_string());
        state.logs.insert(
            0,
            RunLog {
                id: Uuid::new_v4().to_string(),
                job_id: job.id.clone(),
                job_name: job.name.clone(),
                snapshot_id: None,
                status: RunStatus::Failed,
                started_at: job.last_run_at.unwrap_or(now),
                finished_at: None,
                duration_ms: 0,
                files_processed: 0,
                files_copied: 0,
                files_skipped: 0,
                files_deleted: 0,
                bytes_copied: 0,
                message: MESSAGE.to_string(),
                details: vec![],
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_waits_for_all_work_and_then_holds_new_work_back() {
        let activity = Activity::default();
        let backup = activity.start_backup("j1", "Pastel").unwrap();
        assert!(activity.start_backup("j1", "Pastel").is_err());
        assert!(!activity.begin_update());

        // The email report starts before the backup is released, leaving no gap.
        let email = activity.start_email("Pastel").unwrap();
        drop(backup);
        assert!(!activity.begin_update());
        assert_eq!(
            activity.running(),
            [RunningWork { label: "Email report: Pastel".into(), stoppable: false }]
        );
        drop(email);

        assert!(activity.begin_update());
        assert!(!activity.begin_update());
        assert!(activity.start_backup("j1", "Pastel").is_err());
        activity.end_update();
        assert!(activity.start_backup("j1", "Pastel").is_ok());
    }

    #[test]
    fn cancels_one_or_all_backups() {
        let activity = Activity::default();
        let a = activity.start_backup("a", "A").unwrap();
        let b = activity.start_backup("b", "B").unwrap();
        assert!(activity.cancel("a"));
        assert!(!activity.cancel("missing"));
        assert!(a.cancel.load(Ordering::SeqCst) && !b.cancel.load(Ordering::SeqCst));
        activity.cancel_all();
        assert!(b.cancel.load(Ordering::SeqCst));
    }

    #[test]
    fn interrupted_backups_are_logged_once_and_keep_their_schedule() {
        let now = Utc::now();
        let job = |id: &str, status: &str| {
            serde_json::json!({
                "id": id, "name": id, "enabled": true, "sources": [], "destinationId": "d",
                "mode": "incremental", "encrypt": false, "encryptionPassword": null,
                "schedule": serde_json::to_value(crate::models::Schedule::default()).unwrap(),
                "retention": serde_json::to_value(crate::models::RetentionPolicy::default()).unwrap(),
                "verifyChecksums": true, "lastRunAt": now, "lastStatus": status,
                "lastError": null, "nextRunAt": now, "createdAt": now
            })
        };
        let mut state = AppStateData {
            jobs: serde_json::from_value(serde_json::json!([
                job("stuck", "running"),
                job("fine", "success")
            ]))
            .unwrap(),
            ..Default::default()
        };

        record_interrupted_backups(&mut state, now);
        record_interrupted_backups(&mut state, now);
        assert_eq!(state.logs.len(), 1);
        assert_eq!((state.logs[0].job_id.as_str(), &state.logs[0].status), ("stuck", &RunStatus::Failed));
        assert_eq!(state.jobs[0].last_status, Some(RunStatus::Failed));
        assert_eq!(state.jobs[0].next_run_at, Some(now));
        assert_eq!(state.jobs[1].last_status, Some(RunStatus::Success));
    }
}
