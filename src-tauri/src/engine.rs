use crate::crypto;
use crate::destinations::{build_backend, http_util::redact_urls};
use crate::hasher::sha256_file;
use crate::models::{
    BackupJob, BackupMode, BackupProgressEvent, Destination, RestoreRequest,
    RestoreResult, RunLog, RunStatus, Snapshot, SnapshotFileEntry,
};
use crate::shadow::{self, Shadow, SourceView};
use chrono::{Duration as ChronoDuration, Utc};
use globset::{Glob, GlobSet, GlobSetBuilder};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, UNIX_EPOCH};
use uuid::Uuid;
use walkdir::WalkDir;

fn build_exclusion_set(patterns: &[String]) -> Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for raw in patterns {
        let p = raw.trim();
        if p.is_empty() {
            continue;
        }
        let normalized = p.replace('\\', "/");
        if let Ok(g) = Glob::new(&normalized) {
            builder.add(g);
        } else {
            return Err(format!("Invalid exclusion pattern: {p}"));
        }
        if !normalized.contains('/') {
            if let Ok(g) = Glob::new(&format!("**/{normalized}")) {
                builder.add(g);
            }
        }
    }
    builder
        .build()
        .map_err(|e| format!("Failed to compile exclusions: {e}"))
}

fn file_mtime_secs(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn sanitize_folder_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else if c.is_whitespace() {
            out.push('_');
        }
    }
    if out.is_empty() {
        "backup".to_string()
    } else {
        out
    }
}

fn source_bucket_name(source: &Path, index: usize) -> String {
    let leaf = source
        .file_name()
        .and_then(|s| s.to_str())
        .map(sanitize_folder_name)
        .unwrap_or_else(|| format!("source_{index}"));
    format!("{index:02}_{leaf}")
}

fn is_safe_relative(rel: &str) -> bool {
    let p = Path::new(rel);
    !p.is_absolute()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

#[derive(Debug)]
struct SourceFile {
    source_root: String,
    source_bucket: String,
    full_path: PathBuf,
    relative_path: String,
    size: u64,
    mtime: i64,
}

/// True when a listed file has since disappeared while its source is still reachable.
/// If the source itself is gone (e.g. a disconnected drive), the original error is
/// more useful, so this returns false.
fn vanished_during_backup(sf: &SourceFile) -> bool {
    // Files cannot vanish from a snapshot; if one seems to, the snapshot itself was lost.
    if shadow::is_shadow_path(&sf.full_path) {
        return false;
    }
    let root = Path::new(&sf.source_root);
    let source_reachable = if root == sf.full_path {
        root.parent().is_some_and(Path::exists)
    } else {
        root.exists()
    };
    source_reachable && matches!(sf.full_path.try_exists(), Ok(false))
}

fn vanished_warning(relative_path: &str) -> String {
    format!(
        "Not backed up: {relative_path} was no longer there when the backup reached it. \
         It may have been a temporary file, or it was moved, renamed or deleted."
    )
}

fn collect_source_files(
    sources: &[String],
    exclusions: &GlobSet,
    view: &SourceView,
) -> (Vec<SourceFile>, Vec<String>) {
    let mut files = Vec::new();
    let mut warnings = Vec::new();

    for (idx, src_str) in sources.iter().enumerate() {
        let src_path = view.resolve(src_str);
        if !src_path.exists() {
            warnings.push(format!("Source path does not exist: {src_str}"));
            continue;
        }
        let bucket = source_bucket_name(Path::new(src_str), idx);

        if src_path.is_file() {
            let name = src_path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".to_string());
            if exclusions.is_match(&name) {
                continue;
            }
            let meta = match fs::metadata(&src_path) {
                Ok(m) => m,
                Err(e) => {
                    warnings.push(format!("Cannot read metadata for {src_str}: {e}"));
                    continue;
                }
            };
            files.push(SourceFile {
                source_root: src_str.clone(),
                source_bucket: bucket,
                full_path: src_path.clone(),
                relative_path: name,
                size: meta.len(),
                mtime: file_mtime_secs(&src_path),
            });
            continue;
        }

        for entry in WalkDir::new(&src_path).follow_links(false) {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    warnings.push(format!("Skipped unreadable entry: {e}"));
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let rel = match entry.path().strip_prefix(&src_path) {
                Ok(r) => r.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            if exclusions.is_match(&rel) {
                continue;
            }
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(e) => {
                    warnings.push(format!("Cannot read metadata for {rel}: {e}"));
                    continue;
                }
            };
            files.push(SourceFile {
                source_root: src_str.clone(),
                source_bucket: bucket.clone(),
                full_path: entry.path().to_path_buf(),
                relative_path: rel,
                size: meta.len(),
                mtime: file_mtime_secs(entry.path()),
            });
        }
    }

    (files, warnings)
}

fn failed_log(
    run_id: String,
    job: &BackupJob,
    started_at: chrono::DateTime<Utc>,
    timer: Instant,
    msg: String,
) -> (RunLog, Option<Snapshot>) {
    (
        RunLog {
            id: run_id,
            job_id: job.id.clone(),
            job_name: job.name.clone(),
            snapshot_id: None,
            status: RunStatus::Failed,
            started_at,
            finished_at: Some(Utc::now()),
            duration_ms: timer.elapsed().as_millis() as u64,
            files_processed: 0,
            files_copied: 0,
            files_skipped: 0,
            files_deleted: 0,
            bytes_copied: 0,
            message: msg.clone(),
            details: vec![msg],
        },
        None,
    )
}

fn parse_remote_uri(uri: &str) -> Option<(&str, &str)> {
    for scheme in ["s3://", "sftp://", "gdrive://", "onedrive://", "dropbox://"] {
        if let Some(rest) = uri.strip_prefix(scheme) {
            return Some((scheme, rest));
        }
    }
    None
}

pub fn run_backup_job<F>(
    job: &BackupJob,
    destination: &Destination,
    default_exclusions: &[String],
    previous_snapshot: Option<&Snapshot>,
    cancel_flag: &AtomicBool,
    on_progress: F,
) -> (RunLog, Option<Snapshot>)
where
    F: FnMut(BackupProgressEvent),
{
    run_backup_job_with(
        job,
        destination,
        default_exclusions,
        previous_snapshot,
        cancel_flag,
        on_progress,
        shadow::acquire,
    )
}

/// `acquire_shadow` makes a Windows snapshot of a drive; tests substitute their own.
fn run_backup_job_with<F>(
    job: &BackupJob,
    destination: &Destination,
    default_exclusions: &[String],
    previous_snapshot: Option<&Snapshot>,
    cancel_flag: &AtomicBool,
    mut on_progress: F,
    acquire_shadow: impl Fn(char) -> Result<Shadow, String>,
) -> (RunLog, Option<Snapshot>)
where
    F: FnMut(BackupProgressEvent),
{
    let started_at = Utc::now();
    let timer = Instant::now();
    let run_id = Uuid::new_v4().to_string();

    let backend = build_backend(destination);
    let local_root = backend.local_root();
    let remote_scheme = backend.remote_scheme();
    let is_remote = remote_scheme.is_some();

    if local_root.is_none() && !is_remote {
        let msg = format!(
            "Destination '{}' ({:?}) is not configured with a local folder or remote API credentials.",
            destination.name, destination.kind
        );
        return failed_log(run_id, job, started_at, timer, msg);
    }

    if job.encrypt && job.encryption_password.as_deref().unwrap_or("").is_empty() {
        return failed_log(
            run_id,
            job,
            started_at,
            timer,
            "Encryption is enabled for this job, but no password is set.".to_string(),
        );
    }

    let mut all_patterns = default_exclusions.to_vec();
    all_patterns.extend(job.exclusions.iter().cloned());
    let exclusion_set = match build_exclusion_set(&all_patterns) {
        Ok(set) => set,
        Err(e) => return failed_log(run_id, job, started_at, timer, e),
    };

    on_progress(BackupProgressEvent {
        job_id: job.id.clone(),
        job_name: job.name.clone(),
        phase: "scanning".to_string(),
        current_file: String::new(),
        files_done: 0,
        files_total: 0,
        bytes_copied: 0,
        percent: 0.0,
    });

    // `view` holds any Windows snapshots; they are released when this function returns.
    let (view, mut warnings) = if job.use_shadow_copy {
        SourceView::open(&job.sources, acquire_shadow)
    } else {
        Default::default()
    };
    let (source_files, scan_warnings) = collect_source_files(&job.sources, &exclusion_set, &view);
    warnings.extend(scan_warnings);
    let total_files = source_files.len();

    let sanitized_job = sanitize_folder_name(&job.name);
    let snapshot_id = Uuid::new_v4().to_string();
    let timestamp = started_at.format("%Y%m%d_%H%M%S").to_string();

    // Local filesystem target path OR remote key prefix (for S3)
    let remote_prefix = match job.mode {
        BackupMode::Snapshot => format!("Easy2Backup/{sanitized_job}/snapshots/{timestamp}"),
        BackupMode::Incremental | BackupMode::Mirror => {
            format!("Easy2Backup/{sanitized_job}/current")
        }
    };

    let target_dir = local_root.as_ref().map(|root| {
        let job_root = root.join("Easy2Backup").join(&sanitized_job);
        match job.mode {
            BackupMode::Snapshot => job_root.join("snapshots").join(&timestamp),
            BackupMode::Incremental | BackupMode::Mirror => job_root.join("current"),
        }
    });

    if let Some(ref dir) = target_dir {
        if let Err(e) = fs::create_dir_all(dir) {
            return failed_log(
                run_id,
                job,
                started_at,
                timer,
                format!("Failed to create destination folder '{}': {e}", dir.display()),
            );
        }
    }

    let prev_index: HashMap<String, &SnapshotFileEntry> = previous_snapshot
        .map(|s| {
            s.entries
                .iter()
                .map(|e| (format!("{}|{}", e.source_root, e.relative_path), e))
                .collect()
        })
        .unwrap_or_default();

    let mut copied_files = 0usize;
    let mut skipped_files = 0usize;
    let mut deleted_files = 0usize;
    let mut total_bytes = 0u64;
    let mut copied_bytes = 0u64;
    let mut entries = Vec::with_capacity(total_files);
    let mut expected_stored: HashSet<String> = HashSet::new();
    let password = job.encryption_password.as_deref().unwrap_or("");

    for (i, sf) in source_files.iter().enumerate() {
        if cancel_flag.load(Ordering::Relaxed) {
            if let Some(ref dir) = target_dir {
                if entries.is_empty() {
                    let _ = fs::remove_dir(dir);
                }
            }
            on_progress(BackupProgressEvent {
                job_id: job.id.clone(),
                job_name: job.name.clone(),
                phase: "done".to_string(),
                current_file: String::new(),
                files_done: i,
                files_total: total_files,
                bytes_copied: copied_bytes,
                percent: 100.0,
            });
            return (
                RunLog {
                    id: run_id,
                    job_id: job.id.clone(),
                    job_name: job.name.clone(),
                    snapshot_id: None,
                    status: RunStatus::Warning,
                    started_at,
                    finished_at: Some(Utc::now()),
                    duration_ms: timer.elapsed().as_millis() as u64,
                    files_processed: i,
                    files_copied: copied_files,
                    files_skipped: skipped_files,
                    files_deleted: deleted_files,
                    bytes_copied: copied_bytes,
                    message: format!(
                        "Backup cancelled by user ({copied_files} copied, {skipped_files} skipped)."
                    ),
                    details: warnings,
                },
                None,
            );
        }

        total_bytes += sf.size;
        let stored_rel_plain = format!("{}/{}", sf.source_bucket, sf.relative_path);
        let stored_rel = if job.encrypt {
            format!("{stored_rel_plain}.e2b")
        } else {
            stored_rel_plain.clone()
        };
        expected_stored.insert(stored_rel.replace('\\', "/"));

        let key = format!("{}|{}", sf.source_root, sf.relative_path);
        let local_dst_exists = target_dir
            .as_ref()
            .map(|d| d.join(&stored_rel).exists())
            .unwrap_or(true);

        let unchanged = matches!(job.mode, BackupMode::Incremental | BackupMode::Mirror)
            && local_dst_exists
            && prev_index
                .get(&key)
                .map(|prev| {
                    prev.size == sf.size
                        && prev.modified_epoch_secs == sf.mtime
                        && prev.encrypted == job.encrypt
                })
                .unwrap_or(false);

        let percent = if total_files == 0 {
            100.0
        } else {
            ((i + 1) as f64 / total_files as f64) * 100.0
        };

        on_progress(BackupProgressEvent {
            job_id: job.id.clone(),
            job_name: job.name.clone(),
            phase: if unchanged {
                "checking"
            } else if is_remote {
                "uploading"
            } else {
                "copying"
            }
            .to_string(),
            current_file: sf.relative_path.clone(),
            files_done: i + 1,
            files_total: total_files,
            bytes_copied: copied_bytes,
            percent,
        });

        if unchanged {
            skipped_files += 1;
            let sha256 = prev_index.get(&key).and_then(|p| p.sha256.clone());
            entries.push(SnapshotFileEntry {
                source_root: sf.source_root.clone(),
                relative_path: sf.relative_path.clone(),
                stored_relative_path: stored_rel,
                size: sf.size,
                modified_epoch_secs: sf.mtime,
                sha256,
                encrypted: job.encrypt,
            });
            continue;
        }

        let checksum_src = if job.verify_checksums {
            match sha256_file(&sf.full_path) {
                Ok(h) => Some(h),
                Err(_) if vanished_during_backup(sf) => {
                    warnings.push(vanished_warning(&sf.relative_path));
                    continue;
                }
                Err(e) => {
                    warnings.push(format!("Failed to hash source file {}: {e}", sf.relative_path));
                    None
                }
            }
        } else {
            None
        };

        let write_result: Result<u64, String> = if let Some(ref dir) = target_dir {
            let dst_path = dir.join(&stored_rel);
            if let Some(parent) = dst_path.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    warnings.push(format!("Cannot create folder for {}: {e}", sf.relative_path));
                    continue;
                }
            }
            if job.encrypt {
                crypto::encrypt_file(&sf.full_path, &dst_path, password).map_err(|e| e.to_string())
            } else {
                fs::copy(&sf.full_path, &dst_path).map_err(|e| e.to_string())
            }
        } else {
            // Remote streaming upload (S3 / SFTP / OAuth cloud)
            let remote_key = format!("{remote_prefix}/{stored_rel}");
            if job.encrypt {
                let tmp_enc = std::env::temp_dir().join(format!("e2b_enc_{}.tmp", Uuid::new_v4()));
                let enc_res = crypto::encrypt_file(&sf.full_path, &tmp_enc, password)
                    .map_err(|e| e.to_string())
                    .and_then(|_| backend.put_file_sync(&remote_key, &tmp_enc));
                let _ = fs::remove_file(&tmp_enc);
                enc_res
            } else {
                backend.put_file_sync(&remote_key, &sf.full_path)
            }
        };

        match write_result {
            Ok(written) => {
                copied_files += 1;
                copied_bytes += written;
                let mut verified_checksum = checksum_src.clone();

                if job.verify_checksums && !job.encrypt {
                    if let (Some(ref dir), Some(ref src_hash)) = (&target_dir, &checksum_src) {
                        let dst_path = dir.join(&stored_rel);
                        match sha256_file(&dst_path) {
                            Ok(dst_hash) if &dst_hash == src_hash => {}
                            Ok(_) => {
                                verified_checksum = None;
                                warnings.push(format!(
                                    "Checksum mismatch detected for {}",
                                    sf.relative_path
                                ));
                            }
                            Err(e) => {
                                verified_checksum = None;
                                warnings.push(format!(
                                    "Failed to verify destination checksum for {}: {e}",
                                    sf.relative_path
                                ));
                            }
                        }
                    }
                }

                entries.push(SnapshotFileEntry {
                    source_root: sf.source_root.clone(),
                    relative_path: sf.relative_path.clone(),
                    stored_relative_path: stored_rel,
                    size: sf.size,
                    modified_epoch_secs: sf.mtime,
                    sha256: verified_checksum,
                    encrypted: job.encrypt,
                });
            }
            Err(_) if vanished_during_backup(sf) => {
                warnings.push(vanished_warning(&sf.relative_path));
            }
            Err(e) => {
                // Links can carry temporary access tokens, and warnings end up in logs and emails.
                warnings.push(format!(
                    "Failed to back up {}: {}",
                    sf.relative_path,
                    redact_urls(&e)
                ));
            }
        }
    }

    // Mirror mode removes destination files that no longer exist in sources
    if job.mode == BackupMode::Mirror {
        if let Some(ref dir) = target_dir {
            let mut to_remove = Vec::new();
            for entry in WalkDir::new(dir).follow_links(false) {
                if let Ok(e) = entry {
                    if e.file_type().is_file() {
                        if let Ok(rel) = e.path().strip_prefix(dir) {
                            let rel_norm = rel.to_string_lossy().replace('\\', "/");
                            if rel_norm == "manifest.json" {
                                continue;
                            }
                            if !expected_stored.contains(&rel_norm) {
                                to_remove.push(e.path().to_path_buf());
                            }
                        }
                    }
                }
            }
            for path in to_remove {
                if fs::remove_file(&path).is_ok() {
                    deleted_files += 1;
                }
            }
        } else if let Some(prev) = previous_snapshot {
            for old_entry in &prev.entries {
                let norm = old_entry.stored_relative_path.replace('\\', "/");
                if !expected_stored.contains(&norm) {
                    let remote_key = format!("{remote_prefix}/{norm}");
                    if backend.delete_key_sync(&remote_key).is_ok() {
                        deleted_files += 1;
                    }
                }
            }
        }
    }

    // Do not save an empty snapshot when nothing was actually backed up (e.g. source missing or all copies failed)
    if entries.is_empty() {
        if let Some(ref dir) = target_dir {
            let _ = fs::remove_dir(dir);
        }
        let status = if warnings.is_empty() {
            RunStatus::Warning
        } else {
            RunStatus::Failed
        };
        let message = if warnings.is_empty() {
            "No files matched to back up; no snapshot was created.".to_string()
        } else {
            format!(
                "Backup failed: 0 files backed up ({} error(s)).",
                warnings.len()
            )
        };
        on_progress(BackupProgressEvent {
            job_id: job.id.clone(),
            job_name: job.name.clone(),
            phase: "done".to_string(),
            current_file: String::new(),
            files_done: total_files,
            files_total: total_files,
            bytes_copied: copied_bytes,
            percent: 100.0,
        });
        let log = RunLog {
            id: run_id,
            job_id: job.id.clone(),
            job_name: job.name.clone(),
            snapshot_id: None,
            status,
            started_at,
            finished_at: Some(Utc::now()),
            duration_ms: timer.elapsed().as_millis() as u64,
            files_processed: total_files,
            files_copied: copied_files,
            files_skipped: skipped_files,
            files_deleted: deleted_files,
            bytes_copied: copied_bytes,
            message,
            details: warnings,
        };
        return (log, None);
    }

    let snapshot_dir_str = target_dir
        .as_ref()
        .map(|d| d.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("{}://{remote_prefix}", remote_scheme.unwrap_or("remote")));

    let snapshot = Snapshot {
        id: snapshot_id.clone(),
        job_id: job.id.clone(),
        job_name: job.name.clone(),
        destination_path: if is_remote {
            destination
                .config
                .get("bucket")
                .or_else(|| destination.config.get("host"))
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| destination.path.clone())
        } else {
            destination.path.clone()
        },
        snapshot_dir: snapshot_dir_str,
        mode: job.mode.clone(),
        created_at: started_at,
        total_files,
        copied_files,
        skipped_files,
        deleted_files,
        total_bytes,
        copied_bytes,
        encrypted: job.encrypt,
        verified: job.verify_checksums && warnings.is_empty(),
        entries,
    };

    if let Ok(manifest_json) = serde_json::to_string_pretty(&snapshot) {
        if let Some(ref dir) = target_dir {
            let _ = fs::write(dir.join("manifest.json"), manifest_json);
        } else if is_remote {
            let _ = backend.put_bytes_sync(
                &format!("{remote_prefix}/manifest.json"),
                manifest_json.as_bytes(),
            );
        }
    }

    let status = if warnings.is_empty() {
        RunStatus::Success
    } else {
        RunStatus::Warning
    };

    let message = if warnings.is_empty() {
        format!(
            "Backup complete: {} copied, {} skipped, {} deleted.",
            copied_files, skipped_files, deleted_files
        )
    } else {
        format!(
            "Backup finished with {} warning(s): {} copied, {} skipped.",
            warnings.len(),
            copied_files,
            skipped_files
        )
    };

    on_progress(BackupProgressEvent {
        job_id: job.id.clone(),
        job_name: job.name.clone(),
        phase: "done".to_string(),
        current_file: String::new(),
        files_done: total_files,
        files_total: total_files,
        bytes_copied: copied_bytes,
        percent: 100.0,
    });

    let log = RunLog {
        id: run_id,
        job_id: job.id.clone(),
        job_name: job.name.clone(),
        snapshot_id: Some(snapshot_id),
        status,
        started_at,
        finished_at: Some(Utc::now()),
        duration_ms: timer.elapsed().as_millis() as u64,
        files_processed: total_files,
        files_copied: copied_files,
        files_skipped: skipped_files,
        files_deleted: deleted_files,
        bytes_copied: copied_bytes,
        message,
        details: warnings,
    };

    (log, Some(snapshot))
}

/// Applies retention rules (keep last N and/or keep X days) to a job's snapshots.
/// Deletes both local snapshot folders and remote snapshot objects when pruned.
pub fn apply_retention(
    job: &BackupJob,
    destination: Option<&Destination>,
    snapshots: &[Snapshot],
) -> Vec<String> {
    if job.mode != BackupMode::Snapshot {
        return Vec::new();
    }

    let mut job_snaps: Vec<&Snapshot> = snapshots
        .iter()
        .filter(|s| s.job_id == job.id && s.mode == BackupMode::Snapshot)
        .collect();
    job_snaps.sort_by(|a, b| b.created_at.cmp(&a.created_at));

    let now = Utc::now();
    let max_age = job
        .retention
        .keep_days
        .map(|d| ChronoDuration::days(d as i64));

    let remote_backend = destination.map(build_backend);
    let mut pruned = Vec::new();
    for (idx, snap) in job_snaps.iter().enumerate() {
        let over_count = job.retention.keep_last_n.map(|n| idx >= n).unwrap_or(false);
        let over_age = max_age.map(|age| now - snap.created_at > age).unwrap_or(false);

        if (over_count || over_age) && idx > 0 {
            if let Some((_, remote_prefix)) = parse_remote_uri(&snap.snapshot_dir) {
                if let Some(ref backend) = remote_backend {
                    for entry in &snap.entries {
                        let key = format!("{remote_prefix}/{}", entry.stored_relative_path);
                        let _ = backend.delete_key_sync(&key);
                    }
                    let _ = backend.delete_key_sync(&format!("{remote_prefix}/manifest.json"));
                }
            } else {
                let dir = PathBuf::from(&snap.snapshot_dir);
                if dir.exists() {
                    let _ = fs::remove_dir_all(&dir);
                }
            }
            pruned.push(snap.id.clone());
        }
    }

    pruned
}

pub fn restore_snapshot(
    snapshot: &Snapshot,
    destination: Option<&Destination>,
    req: &RestoreRequest,
) -> Result<RestoreResult, String> {
    let target_root = PathBuf::from(&req.target_dir);
    fs::create_dir_all(&target_root)
        .map_err(|e| format!("Failed to create restore directory: {e}"))?;

    let parsed_remote = parse_remote_uri(&snapshot.snapshot_dir);
    let remote_prefix = parsed_remote.map(|(_, rest)| rest).unwrap_or("");
    let backend = if parsed_remote.is_some() {
        let dest = destination.ok_or_else(|| {
            "Original remote destination no longer exists; cannot download snapshot.".to_string()
        })?;
        Some(build_backend(dest))
    } else {
        None
    };

    let snap_dir = PathBuf::from(&snapshot.snapshot_dir);
    let selected: HashSet<&str> = req.selected_paths.iter().map(|s| s.as_str()).collect();
    let password = req.password.as_deref().unwrap_or("");

    if snapshot.encrypted && password.is_empty() {
        return Err("This snapshot is encrypted. Please provide the decryption password.".to_string());
    }

    let mut restored_files = 0usize;
    let mut restored_bytes = 0u64;
    let mut verified_files = 0usize;
    let mut warnings = Vec::new();

    for entry in &snapshot.entries {
        if !selected.is_empty() && !selected.contains(entry.relative_path.as_str()) {
            continue;
        }
        if !is_safe_relative(&entry.relative_path) || !is_safe_relative(&entry.stored_relative_path) {
            warnings.push(format!("Skipped unsafe path: {}", entry.relative_path));
            continue;
        }

        let dst = target_root.join(&entry.relative_path);
        if let Some(parent) = dst.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                warnings.push(format!("Cannot create restore subfolder: {e}"));
                continue;
            }
        }

        let res = if let Some(ref remote) = backend {
            let remote_key = format!("{remote_prefix}/{}", entry.stored_relative_path);
            match remote.get_bytes_sync(&remote_key) {
                Ok(data) => {
                    let plaintext = if entry.encrypted {
                        match crypto::decrypt_bytes(&data, password) {
                            Ok(p) => p,
                            Err(e) => {
                                return Err(format!("Failed to decrypt {}: {e}", entry.relative_path));
                            }
                        }
                    } else {
                        data
                    };
                    let len = plaintext.len() as u64;
                    fs::write(&dst, &plaintext)
                        .map(|_| len)
                        .map_err(|e| e.to_string())
                }
                Err(e) => Err(e),
            }
        } else {
            let src = snap_dir.join(&entry.stored_relative_path);
            if !src.exists() {
                warnings.push(format!("Backup file missing: {}", entry.stored_relative_path));
                continue;
            }
            if entry.encrypted {
                crypto::decrypt_file(&src, &dst, password).map_err(|e| e.to_string())
            } else {
                fs::copy(&src, &dst).map_err(|e| e.to_string())
            }
        };

        match res {
            Ok(bytes) => {
                restored_files += 1;
                restored_bytes += bytes;
                if let Some(expected) = &entry.sha256 {
                    match sha256_file(&dst) {
                        Ok(actual) if &actual == expected => verified_files += 1,
                        Ok(_) => warnings.push(format!(
                            "Checksum mismatch after restore: {}",
                            entry.relative_path
                        )),
                        Err(e) => warnings.push(format!(
                            "Could not verify restored file {}: {e}",
                            entry.relative_path
                        )),
                    }
                }
            }
            Err(e) => {
                if entry.encrypted {
                    return Err(format!("Failed to decrypt {}: {e}", entry.relative_path));
                }
                warnings.push(format!("Failed to restore {}: {e}", entry.relative_path));
            }
        }
    }

    Ok(RestoreResult {
        restored_files,
        restored_bytes,
        verified_files,
        target_dir: req.target_dir.clone(),
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DestinationType, RetentionPolicy, Schedule};

    #[test]
    fn incremental_and_encrypted_restore_roundtrip() {
        let base = std::env::temp_dir().join(format!("e2b_test_{}", Uuid::new_v4()));
        let src = base.join("src");
        let dst = base.join("dst");
        let restore = base.join("restore");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();

        fs::write(src.join("notes.txt"), b"hello backup").unwrap();
        fs::write(src.join("ignore.tmp"), b"skip me").unwrap();

        let dest = Destination {
            id: "d1".into(),
            name: "Local".into(),
            kind: DestinationType::Local,
            path: dst.to_string_lossy().into(),
            config: HashMap::new(),
            created_at: Utc::now(),
        };

        let job = BackupJob {
            id: "j1".into(),
            name: "TestJob".into(),
            enabled: true,
            sources: vec![src.to_string_lossy().into()],
            destination_id: "d1".into(),
            mode: BackupMode::Incremental,
            schedule: Schedule::default(),
            retention: RetentionPolicy::default(),
            exclusions: vec!["*.tmp".into()],
            encrypt: true,
            encryption_password: Some("pass123".into()),
            verify_checksums: true,
            use_shadow_copy: false,
            last_run_at: None,
            last_status: None,
            last_error: None,
            next_run_at: None,
            created_at: Utc::now(),
        };

        let cancel = AtomicBool::new(false);
        let (log1, snap1) = run_backup_job(&job, &dest, &[], None, &cancel, |_| {});
        assert_eq!(log1.status, RunStatus::Success);
        assert_eq!(log1.files_copied, 1);
        let snap1 = snap1.unwrap();

        let (log2, _snap2) = run_backup_job(&job, &dest, &[], Some(&snap1), &cancel, |_| {});
        assert_eq!(log2.files_copied, 0);
        assert_eq!(log2.files_skipped, 1);

        let res = restore_snapshot(
            &snap1,
            Some(&dest),
            &RestoreRequest {
                snapshot_id: snap1.id.clone(),
                target_dir: restore.to_string_lossy().into(),
                password: Some("pass123".into()),
                selected_paths: vec![],
            },
        )
        .unwrap();

        assert_eq!(res.restored_files, 1);
        assert_eq!(res.verified_files, 1);
        assert_eq!(fs::read(restore.join("notes.txt")).unwrap(), b"hello backup");

        // Pre-set cancel flag aborts cleanly without creating a snapshot
        let cancelled = AtomicBool::new(true);
        let (log_cancel, snap_cancel) =
            run_backup_job(&job, &dest, &[], None, &cancelled, |_| {});
        assert!(snap_cancel.is_none());
        assert!(log_cancel.message.contains("cancelled"));

        let _ = fs::remove_dir_all(&base);
    }

    /// A local job with one source folder and SHA-256 verification.
    fn local_job(base: &Path, src: &Path) -> (BackupJob, Destination) {
        let dest = Destination {
            id: "d1".into(),
            name: "Local".into(),
            kind: DestinationType::Local,
            path: base.join("dst").to_string_lossy().into(),
            config: HashMap::new(),
            created_at: Utc::now(),
        };
        let job = BackupJob {
            id: "j1".into(),
            name: "TestJob".into(),
            enabled: true,
            sources: vec![src.to_string_lossy().into()],
            destination_id: "d1".into(),
            mode: BackupMode::Incremental,
            schedule: Schedule::default(),
            retention: RetentionPolicy::default(),
            exclusions: vec![],
            encrypt: false,
            encryption_password: None,
            verify_checksums: true,
            use_shadow_copy: false,
            last_run_at: None,
            last_status: None,
            last_error: None,
            next_run_at: None,
            created_at: Utc::now(),
        };
        (job, dest)
    }

    #[test]
    fn copies_directly_with_a_warning_when_no_snapshot_can_be_made() {
        let base = std::env::temp_dir().join(format!("e2b_test_{}", Uuid::new_v4()));
        let src = base.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), b"a").unwrap();
        let (mut job, dest) = local_job(&base, &src);
        let run = |job: &BackupJob| {
            let cancel = AtomicBool::new(false);
            run_backup_job_with(job, &dest, &[], None, &cancel, |_| {}, |_| {
                Err("helper missing".to_string())
            })
            .0
        };

        job.use_shadow_copy = true;
        let log = run(&job);
        assert_eq!((log.files_copied, log.status), (1, RunStatus::Warning));
        assert_eq!(log.details.len(), 1);
        assert!(log.details[0].contains("helper missing"), "{:?}", log.details);

        // Switched off, the job must not ask for a snapshot at all.
        job.use_shadow_copy = false;
        assert_eq!(run(&job).status, RunStatus::Success);
        let _ = fs::remove_dir_all(&base);
    }

    /// Needs the real helper: install it from the app, then run with `--ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs the installed snapshot helper"]
    fn live_snapshot_copies_locked_and_deleted_files() {
        use std::os::windows::fs::OpenOptionsExt;
        let base = std::env::temp_dir().join(format!("e2b_test_{}", Uuid::new_v4()));
        let src = base.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a_locked.dat"), b"locked").unwrap();
        fs::write(src.join("b_deleted.dat"), b"deleted").unwrap();
        let _lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(src.join("a_locked.dat"))
            .unwrap();

        let (mut job, dest) = local_job(&base, &src);
        job.use_shadow_copy = true;
        let device = std::cell::RefCell::new(PathBuf::new());
        let (log, snap) = run_backup_job_with(
            &job,
            &dest,
            &[],
            None,
            &AtomicBool::new(false),
            |p| {
                if p.phase == "copying" {
                    let _ = fs::remove_file(src.join("b_deleted.dat"));
                }
            },
            |drive| {
                let shadow = shadow::acquire(drive)?;
                *device.borrow_mut() = shadow.root();
                Ok(shadow)
            },
        );
        assert_eq!(log.details, Vec::<String>::new());
        assert_eq!((log.files_copied, log.status), (2, RunStatus::Success));
        let stored = base.join("dst/Easy2Backup/TestJob/current/00_src");
        assert_eq!(fs::read(stored.join("a_locked.dat")).unwrap(), b"locked");
        assert_eq!(fs::read(stored.join("b_deleted.dat")).unwrap(), b"deleted");
        // The live path is recorded, so restores and incremental runs are unaffected.
        assert_eq!(snap.unwrap().entries[0].source_root, job.sources[0]);

        // The helper removes the snapshot once the backup lets go of it.
        let gone = (0..60).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(500));
            !device.borrow().exists()
        });
        assert!(gone, "the snapshot was not removed");
        let _ = fs::remove_dir_all(&base);
    }

    /// Backs up a.txt and b.txt, calling `interfere` when the backup reaches b.txt.
    fn run_with_interference(verify_checksums: bool, interfere: impl Fn(&Path)) -> RunLog {
        let base = std::env::temp_dir().join(format!("e2b_test_{}", Uuid::new_v4()));
        let src = base.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), b"a").unwrap();
        fs::write(src.join("b.txt"), b"b").unwrap();

        let (mut job, dest) = local_job(&base, &src);
        job.verify_checksums = verify_checksums;

        let (log, _) = run_backup_job(&job, &dest, &[], None, &AtomicBool::new(false), |p| {
            if p.phase == "copying" && p.current_file == "b.txt" {
                interfere(&src);
            }
        });
        let _ = fs::remove_dir_all(&base);
        log
    }

    #[test]
    fn file_that_disappears_gives_one_plain_warning() {
        for verify_checksums in [true, false] {
            let log = run_with_interference(verify_checksums, |src| {
                fs::remove_file(src.join("b.txt")).unwrap();
            });
            assert_eq!(log.status, RunStatus::Warning);
            assert_eq!(log.details, [vanished_warning("b.txt")]);
            assert!(!log.details[0].contains("os error"));
        }
    }

    #[test]
    fn lost_source_folder_keeps_the_original_errors() {
        let log = run_with_interference(true, |src| {
            fs::remove_dir_all(src).unwrap();
        });
        assert_eq!(log.status, RunStatus::Warning);
        assert_eq!(log.details.len(), 2);
        assert!(log.details.iter().all(|d| d.contains("os error")), "{:?}", log.details);
    }
}
