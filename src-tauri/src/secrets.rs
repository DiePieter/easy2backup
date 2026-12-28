use crate::models::{BackupJob, Destination};
use crate::storage::StateStore;
use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use keyring::Entry;
use rand::rngs::OsRng;

const SERVICE_NAME: &str = "Easy2Backup";
const APP_LOCK_HASH_KEY: &str = "app:lock_password_hash";

/// Destination config keys that must be stored in the OS keyring rather than `state.json`.
pub const SECRET_DEST_FIELDS: &[&str] = &[
    "secretKey",
    "clientSecret",
    "refreshToken",
    "accessToken",
];

fn entry_for(key: &str) -> Result<Entry, String> {
    Entry::new(SERVICE_NAME, key).map_err(|e| format!("OS keyring unavailable: {e}"))
}

pub fn job_password_key(job_id: &str) -> String {
    format!("job:{job_id}:encryption_password")
}

pub fn dest_secret_key(dest_id: &str, field: &str) -> String {
    format!("dest:{dest_id}:{field}")
}

pub fn set_secret(key: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return delete_secret(key);
    }
    let entry = entry_for(key)?;
    entry
        .set_password(value)
        .map_err(|e| format!("Failed saving secret to OS keyring: {e}"))
}

pub fn get_secret(key: &str) -> Option<String> {
    let entry = Entry::new(SERVICE_NAME, key).ok()?;
    entry.get_password().ok().filter(|s| !s.is_empty())
}

pub fn delete_secret(key: &str) -> Result<(), String> {
    let entry = entry_for(key)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed deleting secret from OS keyring: {e}")),
    }
}

/// Moves a job's encryption password into the OS keyring and strips it from the struct
/// so plaintext passwords never touch `state.json`.
pub fn store_and_strip_job_secret(job: &mut BackupJob) -> Result<(), String> {
    if !job.encrypt {
        job.encryption_password = None;
        let _ = delete_secret(&job_password_key(&job.id));
        return Ok(());
    }

    if let Some(pwd) = job.encryption_password.take() {
        if !pwd.trim().is_empty() {
            set_secret(&job_password_key(&job.id), &pwd)?;
        }
    }
    Ok(())
}

/// Loads a job's encryption password from the OS keyring into memory just before backup.
pub fn hydrate_job(job: &mut BackupJob) {
    if job.encrypt && job.encryption_password.as_deref().unwrap_or("").is_empty() {
        job.encryption_password = get_secret(&job_password_key(&job.id));
    }
}

pub fn delete_job_secrets(job_id: &str) {
    let _ = delete_secret(&job_password_key(job_id));
}

/// Moves secret destination config fields into the OS keyring and strips them from `dest.config`
/// so plaintext API keys/tokens never touch `state.json`.
pub fn store_and_strip_destination_secrets(dest: &mut Destination) -> Result<(), String> {
    for &field in SECRET_DEST_FIELDS {
        if let Some(val) = dest.config.remove(field) {
            if !val.trim().is_empty() {
                set_secret(&dest_secret_key(&dest.id, field), &val)?;
            }
        }
    }
    Ok(())
}

/// Loads secret destination config fields from the OS keyring into memory just before use.
pub fn hydrate_destination(dest: &mut Destination) {
    for &field in SECRET_DEST_FIELDS {
        let missing = dest
            .config
            .get(field)
            .map(|v| v.trim().is_empty())
            .unwrap_or(true);
        if missing {
            if let Some(secret) = get_secret(&dest_secret_key(&dest.id, field)) {
                dest.config.insert(field.to_string(), secret);
            }
        }
    }
}

pub fn delete_destination_secrets(dest_id: &str) {
    for &field in SECRET_DEST_FIELDS {
        let _ = delete_secret(&dest_secret_key(dest_id, field));
    }
}

/// One-time automatic migration: moves any existing plaintext secrets out of `state.json`
/// into the OS keyring and rewrites `state.json` cleanly without secrets.
pub fn migrate_plaintext_secrets(store: &StateStore) {
    let _ = store.update(|state| {
        for job in &mut state.jobs {
            if let Some(pwd) = job.encryption_password.take() {
                if !pwd.trim().is_empty() {
                    if set_secret(&job_password_key(&job.id), &pwd).is_err() {
                        // Put back if OS keyring is unavailable (e.g. headless Linux)
                        job.encryption_password = Some(pwd);
                    }
                }
            }
        }
        for dest in &mut state.destinations {
            for &field in SECRET_DEST_FIELDS {
                if let Some(val) = dest.config.get(field).cloned() {
                    if !val.trim().is_empty() {
                        if set_secret(&dest_secret_key(&dest.id, field), &val).is_ok() {
                            dest.config.remove(field);
                        }
                    } else {
                        dest.config.remove(field);
                    }
                }
            }
        }
    });
}

pub fn hash_app_lock_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("Failed hashing lock password: {e}"))
}

pub fn verify_password_hash(password: &str, hash_str: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash_str) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn set_app_lock_password(password: &str) -> Result<(), String> {
    let hash = hash_app_lock_password(password)?;
    set_secret(APP_LOCK_HASH_KEY, &hash)
}

pub fn verify_app_lock_password(password: &str) -> bool {
    match get_secret(APP_LOCK_HASH_KEY) {
        Some(hash) => verify_password_hash(password, &hash),
        None => true,
    }
}

pub fn clear_app_lock_password() {
    let _ = delete_secret(APP_LOCK_HASH_KEY);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_stable_keyring_identifiers() {
        assert_eq!(job_password_key("abc"), "job:abc:encryption_password");
        assert_eq!(dest_secret_key("d1", "secretKey"), "dest:d1:secretKey");
    }

    #[test]
    fn argon2_app_lock_hash_and_verify() {
        let hash = hash_app_lock_password("hunter2!").unwrap();
        assert_ne!(hash, "hunter2!");
        assert!(verify_password_hash("hunter2!", &hash));
        assert!(!verify_password_hash("wrong", &hash));
    }
}
