use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum DestinationType {
    Local,
    Smb,
    S3,
    Sftp,
    GoogleDrive,
    OneDrive,
    Dropbox,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Destination {
    pub id: String,
    pub name: String,
    pub kind: DestinationType,
    /// Path for Local/SMB/synced cloud folder, or bucket/host summary for remote backends
    pub path: String,
    #[serde(default)]
    pub config: HashMap<String, String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum BackupMode {
    Incremental,
    Mirror,
    Snapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleKind {
    Manual,
    Interval,
    Daily,
    Weekly,
    Monthly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub kind: ScheduleKind,
    /// Interval in minutes when kind == Interval
    pub interval_minutes: Option<u64>,
    /// HH:MM (24h local time) for Daily / Weekly / Monthly
    pub time_of_day: Option<String>,
    /// Days of week (0 = Sun .. 6 = Sat) for Weekly
    #[serde(default)]
    pub days_of_week: Vec<u8>,
    /// Day of the month (1-31) for Monthly. Shorter months use their last day.
    #[serde(default)]
    pub day_of_month: Option<u8>,
    pub run_on_missed: bool,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            kind: ScheduleKind::Daily,
            interval_minutes: Some(60),
            time_of_day: Some("02:00".to_string()),
            days_of_week: vec![1, 2, 3, 4, 5],
            day_of_month: None,
            run_on_missed: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetentionPolicy {
    pub keep_last_n: Option<usize>,
    pub keep_days: Option<u64>,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            keep_last_n: Some(10),
            keep_days: Some(30),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupJob {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub sources: Vec<String>,
    pub destination_id: String,
    pub mode: BackupMode,
    pub schedule: Schedule,
    pub retention: RetentionPolicy,
    #[serde(default)]
    pub exclusions: Vec<String>,
    pub encrypt: bool,
    /// Optional password for AES-256-GCM encryption (stored locally only if user opts in)
    pub encryption_password: Option<String>,
    pub verify_checksums: bool,
    /// Copy from a temporary Windows snapshot so files in use are read consistently
    #[serde(default)]
    pub use_shadow_copy: bool,
    pub last_run_at: Option<DateTime<Utc>>,
    pub last_status: Option<RunStatus>,
    pub last_error: Option<String>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Success,
    Warning,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotFileEntry {
    pub source_root: String,
    pub relative_path: String,
    pub stored_relative_path: String,
    pub size: u64,
    pub modified_epoch_secs: i64,
    pub sha256: Option<String>,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub id: String,
    pub job_id: String,
    pub job_name: String,
    pub destination_path: String,
    pub snapshot_dir: String,
    pub mode: BackupMode,
    pub created_at: DateTime<Utc>,
    pub total_files: usize,
    pub copied_files: usize,
    pub skipped_files: usize,
    pub deleted_files: usize,
    pub total_bytes: u64,
    pub copied_bytes: u64,
    pub encrypted: bool,
    pub verified: bool,
    #[serde(default)]
    pub entries: Vec<SnapshotFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunLog {
    pub id: String,
    pub job_id: String,
    pub job_name: String,
    pub snapshot_id: Option<String>,
    pub status: RunStatus,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub duration_ms: u64,
    pub files_processed: usize,
    pub files_copied: usize,
    pub files_skipped: usize,
    pub files_deleted: usize,
    pub bytes_copied: u64,
    pub message: String,
    #[serde(default)]
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String, // "system" | "light" | "dark"
    pub start_with_os: bool,
    pub minimize_to_tray: bool,
    pub show_notifications: bool,
    pub run_missed_on_startup: bool,
    #[serde(default)]
    pub app_lock_enabled: bool,
    #[serde(default = "default_app_lock_scope")]
    pub app_lock_scope: String, // "app" | "settings"
    /// Lock after this many minutes without anyone using the PC (see `AUTO_LOCK_MINUTES`)
    #[serde(default = "default_auto_lock_minutes")]
    pub auto_lock_minutes: u32,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub skipped_update_version: Option<String>,
    #[serde(default)]
    pub update_manifest_url: String,
    #[serde(default)]
    pub email: EmailSettings,
    #[serde(default = "default_exclusions")]
    pub default_exclusions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailSettings {
    pub enabled: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    /// "starttls" | "ssl" | "none"
    pub security: String,
    pub username: String,
    pub from_email: String,
    pub from_name: String,
    #[serde(default)]
    pub recipients: Vec<String>,
    pub notify_on_success: bool,
    pub notify_on_warning: bool,
    pub notify_on_failed: bool,
    /// "all" | "selected"
    pub job_filter_mode: String,
    #[serde(default)]
    pub selected_job_ids: Vec<String>,
}

impl Default for EmailSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            smtp_host: String::new(),
            smtp_port: 587,
            security: "starttls".to_string(),
            username: String::new(),
            from_email: String::new(),
            from_name: "Easy2Backup".to_string(),
            recipients: Vec::new(),
            notify_on_success: false,
            notify_on_warning: true,
            notify_on_failed: true,
            job_filter_mode: "all".to_string(),
            selected_job_ids: Vec::new(),
        }
    }
}

pub fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub notes: Option<String>,
    pub message: String,
}

/// The auto-lock times offered in Settings.
pub const AUTO_LOCK_MINUTES: [u32; 4] = [5, 30, 60, 360];

pub fn default_auto_lock_minutes() -> u32 {
    30
}

pub fn default_app_lock_scope() -> String {
    "app".to_string()
}

pub fn default_exclusions() -> Vec<String> {
    vec![
        "*.tmp".to_string(),
        "*.temp".to_string(),
        "*.lock".to_string(),
        "Thumbs.db".to_string(),
        ".DS_Store".to_string(),
        "desktop.ini".to_string(),
        "node_modules/**".to_string(),
        "target/**".to_string(),
        ".git/**".to_string(),
    ]
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "system".to_string(),
            start_with_os: false,
            minimize_to_tray: true,
            show_notifications: true,
            run_missed_on_startup: true,
            app_lock_enabled: false,
            app_lock_scope: default_app_lock_scope(),
            auto_lock_minutes: default_auto_lock_minutes(),
            auto_check_updates: true,
            skipped_update_version: None,
            update_manifest_url: String::new(),
            email: EmailSettings::default(),
            default_exclusions: default_exclusions(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppStateData {
    #[serde(default)]
    pub destinations: Vec<Destination>,
    #[serde(default)]
    pub jobs: Vec<BackupJob>,
    #[serde(default)]
    pub snapshots: Vec<Snapshot>,
    #[serde(default)]
    pub logs: Vec<RunLog>,
    #[serde(default)]
    pub settings: AppSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupProgressEvent {
    pub job_id: String,
    pub job_name: String,
    pub phase: String,
    pub current_file: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_copied: u64,
    pub percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRequest {
    pub snapshot_id: String,
    pub target_dir: String,
    pub password: Option<String>,
    /// Optional subset of relative paths to restore. Empty = restore all.
    #[serde(default)]
    pub selected_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub restored_files: usize,
    pub restored_bytes: u64,
    pub verified_files: usize,
    pub target_dir: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub message: String,
    pub detected_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudDetectionResult {
    pub provider: String,
    pub detected_paths: Vec<String>,
}
