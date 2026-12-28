use super::StorageBackend;
use crate::models::ConnectionTestResult;
use async_trait::async_trait;
use std::fs;
use std::path::PathBuf;

pub struct LocalBackend {
    pub path: PathBuf,
    pub is_smb: bool,
}

#[async_trait]
impl StorageBackend for LocalBackend {
    async fn test_connection(&self) -> ConnectionTestResult {
        if self.path.as_os_str().is_empty() {
            return ConnectionTestResult {
                ok: false,
                message: "Destination path is empty.".to_string(),
                detected_path: None,
            };
        }

        if let Err(e) = fs::create_dir_all(&self.path) {
            let label = if self.is_smb { "SMB/NAS share" } else { "local folder" };
            return ConnectionTestResult {
                ok: false,
                message: format!("Cannot access {label} '{}': {e}", self.path.display()),
                detected_path: None,
            };
        }

        let probe = self.path.join(".easy2backup_write_test");
        match fs::write(&probe, b"ok") {
            Ok(_) => {
                let _ = fs::remove_file(&probe);
                ConnectionTestResult {
                    ok: true,
                    message: format!("Ready and writable: {}", self.path.display()),
                    detected_path: Some(self.path.to_string_lossy().to_string()),
                }
            }
            Err(e) => ConnectionTestResult {
                ok: false,
                message: format!("Directory exists but is not writable: {e}"),
                detected_path: None,
            },
        }
    }

    fn local_root(&self) -> Option<PathBuf> {
        Some(self.path.clone())
    }
}
