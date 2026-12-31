# Easy2Backup

A lightweight, fast desktop backup scheduler built with **Rust + Tauri v2** and **React + TypeScript + Tailwind CSS**.

Repository: https://github.com/DiePieter/easy2backup

## Features

- **Backup Modes**
  - **Incremental**: Copies only new or modified files (size + mtime check).
  - **Mirror**: 1:1 sync that removes destination files/keys deleted from sources.
  - **Versioned Snapshots**: Timestamped snapshots with retention rules (`keepLastN` and `keepDays`), including remote cleanup for pruned snapshots.
- **Destinations**
  - **Local / External USB Drives** & **SMB / NAS Network Shares**
  - **S3-Compatible Cloud Storage** (AWS S3, Cloudflare R2, Backblaze B2, MinIO, Wasabi) via pure-Rust AWS SigV4 + streaming/multipart uploads (8 MB chunks above 16 MB)
  - **SFTP / SSH Servers** via system OpenSSH (`ssh`) streaming with optional private key (`identityFile`)
  - **Google Drive, OneDrive & Dropbox** — auto-detects local synced folders *or* connects directly via OAuth REST APIs (with inline setup guides, required scopes, clickable portal links, and streaming/resumable uploads)
- **Files in use (Windows)**: optional per-job Windows snapshot (VSS) copies open files, such as Pastel databases, as they were at one moment. Needs a small helper service, installed once with administrator approval.
- **Scheduling & Reliability**
  - Manual, Interval, Daily, Weekly, and Monthly schedules (a chosen day or the last day of the month)
  - **Run-on-missed-schedule** catch-up after sleep/shutdown
  - Cancel in-progress backups cleanly
  - Empty/failed runs never pollute the Restore Wizard with `0 files · 0 B` snapshots
  - System tray integration (minimize to tray, click to restore) & Windows desktop toast notifications
  - Optional autostart on login
- **Security & Integrity**
  - Optional **AES-256-GCM + Argon2id** password-based file encryption
  - **SHA-256** checksum generation and verification on backup & restore
  - **App Lock** (password-protect either the entire app on startup, or only changes to settings, jobs and destinations; Argon2id-hashed in the OS keyring). Locks itself after 5 minutes, 30 minutes, 1 hour or 6 hours without anyone using the PC, and asks for the password before quitting
  - All secrets (encryption passwords, S3 secret keys, OAuth tokens, App Lock hash) are stored in the **OS native keyring** via `keyring` v3:
    - Windows → Windows Credential Manager
    - macOS → macOS Keychain
    - Linux → Secret Service API (GNOME Keyring / KWallet)
- **Restore & Logs**
  - One-click Restore Wizard with **selective file restore** (search, checkboxes, Select All / Clear)
  - Automatic decryption and SHA-256 verification after restore
  - Run history & logs viewer with status filtering and warning details
- **Signed Auto-Updates**
  - Powered by `tauri-plugin-updater` + `tauri-plugin-process`
  - Checks `https://github.com/diepieter/easy2backup/releases/latest/download/latest.json` automatically on startup (configurable toggle) or manually from Settings, with Minisign signature verification and in-app download/install/relaunch

## Prerequisites

- **Node.js** (20+ recommended) & `npm`
- **Rust** stable toolchain (`rustc`, `cargo`)
- **Windows**: Visual Studio Build Tools with C++ workload (`link.exe`)
- **SFTP/SSH destination**: OpenSSH client (`ssh`) on `PATH` (built into Windows 10/11, macOS, and Linux)

## Development & Testing

```powershell
# Install frontend dependencies
npm install

# Run the desktop app in development mode
npm run tauri dev

# Type-check & build the frontend
npm run build

# Run Rust backend unit tests (11 tests)
cargo test --manifest-path src-tauri/Cargo.toml
```

## Building & Publishing Releases

```powershell
# Build local release executable & installers (.msi + NSIS -setup.exe)
npm run tauri build
```

Release outputs:
- Standalone executable: `src-tauri/target/release/easy2backup.exe`
- NSIS installer: `src-tauri/target/release/bundle/nsis/Easy2Backup_<ver>_x64-setup.exe`
- MSI installer: `src-tauri/target/release/bundle/msi/Easy2Backup_<ver>_x64_en-US.msi`

### Automated GitHub Releases (Auto-Updater)

1. Bump `version` in `package.json` and `src-tauri/tauri.conf.json` (and `src-tauri/Cargo.toml`).
2. Commit and push a version tag:
   ```powershell
   git tag v0.1.0
   git push origin v0.1.0
   ```
3. `.github/workflows/release.yml` automatically builds on `windows-latest`, signs the artifacts using the `TAURI_SIGNING_PRIVATE_KEY` repository secret, and publishes `latest.json` + installers to GitHub Releases.

> **Important:** The local updater signing private key is stored at `%USERPROFILE%\.tauri\easy2backup.key`. Back it up safely—if lost, existing installations cannot verify future updates.

## Project Structure

```
EasyToBackup/
├── .github/workflows/release.yml   # Automated signed release build & publish
├── AGENTS.md                       # AI agent / developer handoff guide
├── src/                            # React + TypeScript + Tailwind v4 UI
│   ├── App.tsx                     # Shell, sidebar nav, theme, lock gate, updater check
│   ├── lib/api.ts                  # Tauri IPC wrappers, formatters, updater & opener
│   ├── types/backup.ts             # TypeScript models matching Rust serde structs
│   └── components/
│       ├── Dashboard.tsx           # Stats, job cards, live progress, Run/Cancel
│       ├── JobEditorModal.tsx      # Create/edit backup job
│       ├── DestinationsView.tsx    # Local/SMB/S3/SFTP/Cloud + inline OAuth guides
│       ├── RestoreView.tsx         # Snapshot restore wizard + selective file picker
│       ├── LogsView.tsx            # Run history viewer & filters
│       ├── SettingsView.tsx        # Theme, tray, autostart, App Lock, Updates
│       └── LockScreen.tsx          # Password unlock screen (full app or Settings)
└── src-tauri/                      # Rust + Tauri v2 backend
    ├── tauri.conf.json             # App config, tightened CSP, updater endpoints/pubkey
    ├── capabilities/default.json   # Tauri v2 permissions
    ├── Cargo.toml                  # Rust dependencies & release size profile
    └── src/
        ├── lib.rs                  # Tauri setup, system tray, scheduler loop, plugins
        ├── commands.rs             # Tauri IPC commands & legacy semver helper
        ├── models.rs               # Shared serde structs
        ├── storage.rs              # Atomic JSON state store (%APPDATA%\Easy2Backup\state.json)
        ├── secrets.rs              # Cross-platform OS keyring + Argon2id App Lock
        ├── crypto.rs               # AES-256-GCM + Argon2id file/byte encryption
        ├── hasher.rs               # Streaming SHA-256 checksums
        ├── engine.rs               # Backup, cancellation, retention pruning, restore
        ├── scheduler.rs            # Next-run calculation & missed-schedule catch-up
        └── destinations/
            ├── mod.rs              # StorageBackend trait & factory
            ├── local.rs            # Local / USB / SMB UNC paths
            ├── s3.rs               # Pure-Rust AWS SigV4 + streaming/multipart upload
            ├── sftp.rs             # OpenSSH streaming upload/download/delete
            └── cloud.rs            # OneDrive, Google Drive & Dropbox (synced or OAuth API)
```
