# AGENTS.md — Easy2Backup Handoff Guide

This document gives any AI coding agent or contributor complete context on how **Easy2Backup** is structured, what invariants must be preserved, how to verify changes, and what remains for future work.

## Quick Facts

- **Repo**: `https://github.com/DiePieter/easy2backup` (branch `main`)
- **Version**: `0.1.9`
- **Stack**: Rust + Tauri v2 backend (`src-tauri/`), React 19 + TypeScript + Vite + Tailwind CSS v4 frontend (`src/`)
- **State file**: `%APPDATA%\Easy2Backup\state.json` (Windows) / OS config dir via `dirs::config_dir()`
- **Package manager**: `npm` (not `pnpm`)
- **Tests**: `40` Rust unit tests passing; frontend builds cleanly to `dist/` (~89 kB gzipped JS)

## Commands

```powershell
# Frontend typecheck + production build
npm run build

# Rust backend unit tests
cargo test --manifest-path src-tauri/Cargo.toml

# Local dev app
npm run tauri dev

# Release executable + NSIS/MSI installers (with updater artifacts)
npm run tauri build
```

> **Windows note**: On this machine, `git` may report dubious ownership because the folder is owned by `BUILTIN\Administrators`. Pass `-c safe.directory=C:/Users/HencoLaptop/Desktop/Antigravity/EasyToBackup` to `git` commands (or add it to global config).

## Key Architectural Invariants

1. **Zero plaintext secrets on disk** ([src-tauri/src/secrets.rs](src-tauri/src/secrets.rs))
   - All secrets (`encryption_password`, destination `secretKey` / `clientSecret` / `refreshToken` / `accessToken`, and the App Lock Argon2id hash `app:lock_password_hash`) live in the OS keyring (`keyring` v3, service name `"Easy2Backup"`).
   - `commands::save_job` and `commands::save_destination` strip secrets before persisting `state.json`.
   - `secrets::hydrate_job` / `secrets::hydrate_destination` load secrets in Rust memory right before execution, testing, or restore.
   - `secrets::migrate_plaintext_secrets` runs automatically on startup to migrate any legacy plaintext entries.
   - **Do not** return secrets to the frontend or store them in `state.json`.

2. **No C-library TLS/SSH dependencies**
   - HTTP uses `reqwest` with `rustls-tls` (and **without** the `json` feature; parse JSON with `serde_json::from_str`).
   - S3 uses a self-contained pure-Rust **AWS SigV4** signer in `src-tauri/src/destinations/s3.rs` (virtual-hosted URLs for AWS; path-style for custom endpoints like R2/B2/MinIO).
   - SFTP uses the system **OpenSSH (`ssh`)** binary via `std::process::Command` with `BatchMode=yes`, `StrictHostKeyChecking=accept-new`, and POSIX-quoted paths (`src-tauri/src/destinations/sftp.rs`).

3. **Streaming uploads for remote backends**
   - `StorageBackend::put_file_sync(&self, key: &str, local_path: &Path) -> Result<u64, String>` streams files from disk instead of buffering in RAM:
     - **S3**: `Body::sized` ≤ 16 MB; 8 MB multipart upload > 16 MB.
     - **OneDrive**: `Body::sized` ≤ 4 MB; resumable upload session > 4 MB (`onedrive_session.rs`): 5 MiB chunks (Graph requires multiples of 320 KiB), 5 min per chunk, retries that resume from `nextExpectedRanges`.
     - **Google Drive**: multipart ≤ 4 MB; resumable upload (`uploadType=resumable`) > 4 MB.
     - **Dropbox**: `Body::sized` directly to `/2/files/upload`.
     - **SFTP**: `std::io::copy` into `ssh` stdin.
   - Encrypted remote uploads write ciphertext to a temporary file in `std::env::temp_dir()`, call `put_file_sync`, and immediately delete the temp file.

   - Upload-session URLs contain temporary access tokens. Format `reqwest` errors with `http_util::net_error` (never `{e}`) so URLs stay out of logs, emails and the UI.

4. **Remote snapshot URI schemes**
   - `engine.rs::parse_remote_uri` recognizes `s3://`, `sftp://`, `gdrive://`, `onedrive://`, and `dropbox://`.
   - Both `restore_snapshot` and `apply_retention` dispatch on `parse_remote_uri` so remote snapshots restore cleanly and pruned remote snapshots delete their objects and `manifest.json`.

5. **Empty / cancelled snapshots are never saved**
   - `engine.rs::run_backup_job` checks `cancel_flag: &AtomicBool` between files and aborts cleanly with `RunStatus::Warning` and `snapshot = None`.
   - If `entries.is_empty()` (e.g. source missing or every file failed), it removes any empty local snapshot dir, marks `RunStatus::Failed` (if warnings exist), and returns `snapshot = None`.
   - `RestoreView.tsx` also filters out legacy `totalFiles === 0 || entries.length === 0` entries.

6. **System tray lifetime on Windows**
   - `lib.rs` embeds `src-tauri/icons/32x32.png` directly via `tauri::image::Image::from_bytes`, uses `show_menu_on_left_click(false)`, calls `unminimize()` before `show()`/`set_focus()`, and keeps the `TrayIcon` handle alive with `app.manage(tray)`.

7. **Security & CSP**
   - `src-tauri/tauri.conf.json` has a tightened CSP:
     `default-src 'self'; img-src 'self' data: asset: https://asset.localhost; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost`
   - Do not revert `csp` to `null`.

8. **Auto-Updater & Release Signing**
   - Configured in `src-tauri/tauri.conf.json` (`bundle.createUpdaterArtifacts: true`, `plugins.updater.endpoints: ["https://github.com/diepieter/easy2backup/releases/latest/download/latest.json"]`).
   - Private key: `%USERPROFILE%\.tauri\easy2backup.key` (also stored as GitHub Actions secret `TAURI_SIGNING_PRIVATE_KEY` on `DiePieter/easy2backup`).
   - Permissions enabled in `src-tauri/capabilities/default.json`: `updater:default`, `process:default`, `dialog:default`, `notification:default`, `opener:default`, `autostart:default`.
   - **Never** re-introduce a manual "Update Feed URL" input in Settings—users receive signed updates automatically from GitHub Releases.

9. **Windows snapshots (VSS)**
   - `shadow.rs` maps sources to snapshot paths; `shadow_windows.rs` holds the pipe client, installer and helper service. The **app must never run elevated**.
   - The helper is a copy of the app's exe in `%ProgramFiles%\Easy2Backup Snapshot Helper`, run as the demand-start LocalSystem service `Easy2BackupSnapshot` (`--snapshot-service`). It only accepts `SNAPSHOT/1 <drive letter>` on a local named pipe; bump that version if the protocol changes. App updates do not update the installed helper.
   - A snapshot lives as long as its pipe connection. If none can be made, the job copies live files and adds a warning.
   - Live test (helper installed): `cargo test --manifest-path src-tauri/Cargo.toml -- --ignored live_snapshot`

10. **Updates never cut off running work**
   - `activity.rs` tracks backups, restores and email reports. Anything that must not be interrupted holds an `ActivityGuard`.
   - Install updates only through `useUpdateInstaller` (it calls `begin_update` first); never call `downloadAndInstall` directly, because on Windows it exits the process.
   - On startup, jobs still marked `Running` are logged as interrupted.

11. **Only one open copy**
   - `tauri-plugin-single-instance` must be the first plugin. Change saved state only from `setup` onwards (`prepare_state`), never before the builder runs, or a second launch could alter the state of the open copy.

12. **Auto-lock follows PC use, not app use**
   - `idle.rs` reads the PC-wide last input time and emits `easy2backup://auto-lock`; `App.tsx` holds the locked state.
   - Keep the screens mounted (hidden) while locked, so unsaved edits and restore progress survive.
   - Every way for a user to close the app must go through `request_quit` in `lib.rs`, which asks for the App Lock password; `quit_app` checks it in Rust.
   - With `appLockScope === "settings"`, anything that changes a job or stops a backup goes through `protect` in `App.tsx`; the Destinations and Settings tabs sit inside `LockedArea`. Running a backup, restoring and clearing logs stay open.

## Current State & Known Cleanup / Future Work

- **Unused legacy update check code**: `commands::check_for_updates` / `commands::check_updates_sync` and `AppSettings.update_manifest_url` still exist in Rust/models (and `parse_semver` has a unit test) even though the frontend now uses `@tauri-apps/plugin-updater`. Safe to remove or keep if a custom non-Tauri check is ever wanted.
- **Uncommitted release build**: Run `npm run tauri build` (or push tag `v0.1.0` to trigger GitHub Actions) to regenerate `.msi` / `-setup.exe` installers containing the latest tray, App Lock, OAuth guide, cancel/selective-restore, streaming, and updater features.
- **Suggested v1.0 hardening items**:
  1. Live end-to-end integration tests against real S3/R2/MinIO, SFTP, and OAuth cloud accounts.
  2. Dropbox chunked upload session support for files > 150 MB (currently streams via `/2/files/upload`).
  3. ~~Replace the placeholder icon.~~ Done: the logo sources are `public/logo.svg` (e2b, 40 px and up) and `public/logo-small.svg` (just the 2, for 32 px and below, including the tray). Regenerate `src-tauri/icons/` from them if they change.
  4. Windows Authenticode code-signing for installers (removes SmartScreen warning).
  5. Optional fallback/warning UX for headless Linux environments without a Secret Service daemon.
  6. ~~Extend the `appLockScope === "settings"` lock to jobs and destinations.~~ Done.
  7. Remove the snapshot helper automatically when the app is uninstalled (currently Settings → Remove Helper).
