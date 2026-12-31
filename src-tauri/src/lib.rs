pub mod activity;
pub mod commands;
pub mod crypto;
pub mod destinations;
pub mod email;
pub mod engine;
pub mod hasher;
pub mod idle;
pub mod models;
pub mod scheduler;
pub mod secrets;
pub mod shadow;
pub mod storage;

use activity::Activity;
use commands::{execute_job_internal, AppRuntime};
use scheduler::{compute_next_run, is_job_due};
use storage::StateStore;
use chrono::Utc;
use std::time::Duration;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager, WindowEvent,
};
use tauri_plugin_autostart::MacosLauncher;

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// Closes the app, or asks for the password first when App Lock is on, so that nobody
/// else can stop the backups.
fn request_quit(app: &tauri::AppHandle, store: &StateStore) {
    if store.app_lock_enabled() {
        show_main_window(app);
        let _ = app.emit("easy2backup://confirm-quit", ());
    } else {
        app.exit(0);
    }
}

/// Repairs saved state at startup. Call it only once this is known to be the only
/// open copy, because it treats jobs still marked as running as interrupted.
fn prepare_state(store: &StateStore) {
    // Migrate any legacy plaintext secrets in state.json into the OS keyring
    secrets::migrate_plaintext_secrets(store);

    let _ = store.update(|state| {
        let now = Utc::now();
        activity::record_interrupted_backups(state, now);
        // Ensure enabled scheduled jobs have a valid next_run_at
        for job in &mut state.jobs {
            if job.enabled && job.next_run_at.is_none() {
                job.next_run_at = compute_next_run(&job.schedule, now);
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let store = StateStore::load_default();
    let activity = Activity::default();

    let scheduler_store = store.clone();
    let scheduler_activity = activity.clone();
    let window_store = store.clone();
    let quit_store = store.clone();
    let update_store = store.clone();
    let setup_store = store.clone();
    let lock_store = store.clone();

    tauri::Builder::default()
        // Must stay the first plugin: a second copy exits here, before it can touch
        // anything, and the copy that is already open comes to the front instead.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !args.iter().any(|a| a == "--minimized") {
                show_main_window(app);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(AppRuntime {
            store,
            activity,
        })
        .setup(move |app| {
            prepare_state(&setup_store);

            let app_handle = app.handle().clone();
            let update_app = app_handle.clone();
            let lock_app = app_handle.clone();

            // Build System Tray with embedded PNG icon and keep handle alive
            let show_i = MenuItem::with_id(app, "show", "Open Easy2Backup", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;

            let tray_icon_img = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))
                .expect("embedded 32x32 tray icon is valid PNG");

            let tray = TrayIconBuilder::with_id("easy2backup-tray")
                .icon(tray_icon_img)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .tooltip("Easy2Backup — Backup Scheduler")
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "quit" => request_quit(app, &quit_store),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(app)?;

            app.manage(tray);

            // Start lightweight background scheduler loop (checks every 30s)
            tauri::async_runtime::spawn(async move {
                // First pass checks missed schedules on startup
                let mut first_tick = true;
                loop {
                    let state = scheduler_store.read();
                    let now = Utc::now();
                    let allow_missed = first_tick && state.settings.run_missed_on_startup;
                    first_tick = false;

                    let due_ids: Vec<String> = state
                        .jobs
                        .iter()
                        .filter(|j| is_job_due(j, now, allow_missed || j.schedule.run_on_missed))
                        .map(|j| j.id.clone())
                        .collect();

                    for job_id in due_ids {
                        let app_clone = app_handle.clone();
                        let store_clone = scheduler_store.clone();
                        let activity_clone = scheduler_activity.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = execute_job_internal(app_clone, store_clone, activity_clone, job_id).await;
                        });
                    }

                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
            });

            // Lock the app once nobody has used the PC for the chosen time
            tauri::async_runtime::spawn(async move {
                let mut watch = idle::IdleWatch::default();
                loop {
                    if let Some((now, last_input)) = idle::read_clock() {
                        if watch.should_lock(now, last_input, lock_store.auto_lock_after()) {
                            let _ = lock_app.emit("easy2backup://auto-lock", ());
                        }
                    }
                    tokio::time::sleep(idle::CHECK_EVERY).await;
                }
            });

            // Silent background update check on startup if enabled and feed URL is set
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(5)).await;
                let settings = update_store.read().settings;
                if settings.auto_check_updates && !settings.update_manifest_url.trim().is_empty() {
                    let url = settings.update_manifest_url;
                    if let Ok(result) =
                        tokio::task::spawn_blocking(move || commands::check_updates_sync(&url)).await
                    {
                        if result.update_available {
                            let _ = update_app.emit("easy2backup://update-available", result);
                        }
                    }
                }
            });

            Ok(())
        })
        .on_window_event(move |window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window_store.read().settings.minimize_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                } else if window_store.app_lock_enabled() {
                    api.prevent_close();
                    request_quit(window.app_handle(), &window_store);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::save_destination,
            commands::delete_destination,
            commands::test_destination,
            commands::detect_cloud_folders,
            commands::save_job,
            commands::delete_job,
            commands::toggle_job,
            commands::run_job_now,
            commands::cancel_job,
            commands::running_work,
            commands::cancel_all_backups,
            commands::begin_update,
            commands::end_update,
            commands::restore_from_snapshot,
            commands::save_settings,
            commands::clear_logs,
            commands::verify_app_lock,
            commands::quit_app,
            commands::set_app_lock,
            commands::save_smtp_password,
            commands::send_test_email,
            commands::check_for_updates,
            commands::snapshot_helper_installed,
            commands::install_snapshot_helper,
            commands::remove_snapshot_helper,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Easy2Backup");
}
