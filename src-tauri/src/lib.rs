pub mod commands;
pub mod crypto;
pub mod destinations;
pub mod email;
pub mod engine;
pub mod hasher;
pub mod models;
pub mod scheduler;
pub mod secrets;
pub mod shadow;
pub mod storage;

use commands::{execute_job_internal, AppRuntime};
use scheduler::{compute_next_run, is_job_due};
use storage::StateStore;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::{atomic::AtomicBool, Arc, Mutex};
use std::time::Duration;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager, WindowEvent,
};
use tauri_plugin_autostart::MacosLauncher;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let store = StateStore::load_default();
    let active_jobs = Arc::new(Mutex::new(HashMap::<String, Arc<AtomicBool>>::new()));

    // Migrate any legacy plaintext secrets in state.json into the OS keyring
    secrets::migrate_plaintext_secrets(&store);

    // Ensure enabled scheduled jobs have a valid next_run_at on startup
    let _ = store.update(|state| {
        let now = Utc::now();
        for job in &mut state.jobs {
            if job.enabled && job.next_run_at.is_none() {
                job.next_run_at = compute_next_run(&job.schedule, now);
            }
        }
    });

    let scheduler_store = store.clone();
    let scheduler_active = active_jobs.clone();
    let tray_store = store.clone();
    let update_store = store.clone();

    tauri::Builder::default()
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
            active_jobs,
        })
        .setup(move |app| {
            let app_handle = app.handle().clone();
            let update_app = app_handle.clone();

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
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.unminimize();
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.unminimize();
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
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
                        let active_clone = scheduler_active.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = execute_job_internal(app_clone, store_clone, active_clone, job_id).await;
                        });
                    }

                    tokio::time::sleep(Duration::from_secs(30)).await;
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
                if tray_store.read().settings.minimize_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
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
            commands::restore_from_snapshot,
            commands::save_settings,
            commands::clear_logs,
            commands::verify_app_lock,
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
