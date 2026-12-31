pub mod cloud;
pub mod http_util;
pub mod local;
pub mod onedrive_session;
pub mod s3;
pub mod sftp;

use crate::models::{ConnectionTestResult, Destination, DestinationType};
use async_trait::async_trait;
use std::path::{Path, PathBuf};

/// Trait implemented by every storage destination backend so new providers
/// can be added without modifying the core backup engine.
#[async_trait]
pub trait StorageBackend: Send + Sync {
    async fn test_connection(&self) -> ConnectionTestResult;

    /// Returns the filesystem root used by the local copy engine, if applicable.
    fn local_root(&self) -> Option<PathBuf>;

    /// Returns the URI scheme for remote-only backends (e.g. "s3", "sftp", "gdrive", "onedrive", "dropbox").
    fn remote_scheme(&self) -> Option<&'static str> {
        None
    }

    /// Uploads raw bytes to a remote key.
    fn put_bytes_sync(&self, _key: &str, _data: &[u8]) -> Result<(), String> {
        Err("Remote byte upload not supported by this backend.".to_string())
    }

    /// Streams a local file to a remote key without buffering large files in memory.
    fn put_file_sync(&self, key: &str, local_path: &Path) -> Result<u64, String> {
        let data = std::fs::read(local_path).map_err(|e| e.to_string())?;
        let len = data.len() as u64;
        self.put_bytes_sync(key, &data)?;
        Ok(len)
    }

    /// Downloads raw bytes from a remote key.
    fn get_bytes_sync(&self, _key: &str) -> Result<Vec<u8>, String> {
        Err("Remote byte download not supported by this backend.".to_string())
    }

    /// Deletes a remote key.
    fn delete_key_sync(&self, _key: &str) -> Result<(), String> {
        Err("Remote delete not supported by this backend.".to_string())
    }
}

pub fn build_backend(dest: &Destination) -> Box<dyn StorageBackend> {
    match dest.kind {
        DestinationType::Local | DestinationType::Smb => Box::new(local::LocalBackend {
            path: PathBuf::from(&dest.path),
            is_smb: dest.kind == DestinationType::Smb,
        }),
        DestinationType::S3 => Box::new(s3::S3Backend {
            endpoint: dest.config.get("endpoint").cloned().unwrap_or_default(),
            bucket: dest
                .config
                .get("bucket")
                .cloned()
                .unwrap_or_else(|| dest.path.clone()),
            region: dest
                .config
                .get("region")
                .cloned()
                .filter(|r| !r.trim().is_empty())
                .unwrap_or_else(|| "us-east-1".to_string()),
            prefix: dest.config.get("prefix").cloned().unwrap_or_default(),
            access_key: dest.config.get("accessKey").cloned().unwrap_or_default(),
            secret_key: dest.config.get("secretKey").cloned().unwrap_or_default(),
        }),
        DestinationType::Sftp => Box::new(sftp::SftpBackend {
            host: dest.config.get("host").cloned().unwrap_or_default(),
            port: dest
                .config
                .get("port")
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(22),
            username: dest.config.get("username").cloned().unwrap_or_default(),
            remote_path: dest.path.clone(),
            identity_file: dest.config.get("identityFile").cloned().unwrap_or_default(),
        }),
        DestinationType::GoogleDrive | DestinationType::OneDrive | DestinationType::Dropbox => {
            Box::new(cloud::CloudBackend {
                kind: dest.kind.clone(),
                path: dest.path.clone(),
                use_oauth: dest
                    .config
                    .get("useOAuth")
                    .map(|v| v == "true")
                    .unwrap_or(false),
                client_id: dest.config.get("clientId").cloned().unwrap_or_default(),
                client_secret: dest.config.get("clientSecret").cloned().unwrap_or_default(),
                refresh_token: dest.config.get("refreshToken").cloned().unwrap_or_default(),
                access_token: dest.config.get("accessToken").cloned().unwrap_or_default(),
            })
        }
    }
}
