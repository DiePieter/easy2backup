use super::http_util::{http_error, net_error, send_with_retry, RETRY_DELAYS};
use super::{onedrive_session, StorageBackend};
use crate::models::{CloudDetectionResult, ConnectionTestResult, DestinationType};
use async_trait::async_trait;
use reqwest::blocking::{Body, Client};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone)]
pub struct CloudBackend {
    pub kind: DestinationType,
    pub path: String,
    pub use_oauth: bool,
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    pub access_token: String,
}

impl CloudBackend {
    fn provider_label(&self) -> &'static str {
        match self.kind {
            DestinationType::GoogleDrive => "Google Drive",
            DestinationType::OneDrive => "OneDrive",
            DestinationType::Dropbox => "Dropbox",
            _ => "Cloud Drive",
        }
    }

    fn http_client() -> Result<Client, String> {
        Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| format!("Failed to initialize HTTP client: {}", net_error(e)))
    }

    /// Resolves a usable bearer token either directly from `access_token`
    /// or by exchanging `refresh_token` with the provider's OAuth token endpoint.
    fn resolve_access_token(&self) -> Result<String, String> {
        self.resolve_access_token_with(&RETRY_DELAYS)
    }

    fn resolve_access_token_with(&self, delays: &[Duration]) -> Result<String, String> {
        if !self.refresh_token.trim().is_empty() && !self.client_id.trim().is_empty() {
            let client = Self::http_client()?;
            let token_url = match self.kind {
                DestinationType::GoogleDrive => "https://oauth2.googleapis.com/token",
                DestinationType::OneDrive => {
                    "https://login.microsoftonline.com/common/oauth2/v2.0/token"
                }
                DestinationType::Dropbox => "https://api.dropboxapi.com/oauth2/token",
                _ => return Err("Unsupported OAuth provider.".to_string()),
            };

            let mut form = vec![
                ("grant_type", "refresh_token"),
                ("refresh_token", self.refresh_token.trim()),
                ("client_id", self.client_id.trim()),
            ];
            if !self.client_secret.trim().is_empty() {
                form.push(("client_secret", self.client_secret.trim()));
            }

            let resp = send_with_retry(delays, || Ok(client.post(token_url).form(&form)))
                .map_err(|e| format!("OAuth token refresh request failed: {e}"))?;

            let status = resp.status();
            let raw = resp
                .text()
                .map_err(|e| format!("Failed reading OAuth token response: {}", net_error(e)))?;
            let body: Value = serde_json::from_str(&raw)
                .map_err(|e| format!("Failed parsing OAuth token response: {e}"))?;

            if status.is_success() {
                if let Some(tok) = body.get("access_token").and_then(|v| v.as_str()) {
                    return Ok(tok.to_string());
                }
            }
            return Err(format!(
                "OAuth token refresh failed (HTTP {status}): {}",
                body
            ));
        }

        if !self.access_token.trim().is_empty() {
            return Ok(self.access_token.trim().to_string());
        }

        Err(format!(
            "{} OAuth requires either an Access Token or Client ID + Refresh Token.",
            self.provider_label()
        ))
    }

    fn normalized_key(&self, key: &str) -> String {
        let base = self.path.trim().trim_matches('/').replace('\\', "/");
        let k = key.trim_start_matches('/').replace('\\', "/");
        if base.is_empty() {
            k
        } else {
            format!("{base}/{k}")
        }
    }

    // ---- Dropbox API v2 ----
    fn dropbox_put(&self, token: &str, key: &str, data: &[u8]) -> Result<(), String> {
        let client = Self::http_client()?;
        let api_arg = json!({
            "path": format!("/{}", self.normalized_key(key)),
            "mode": "overwrite",
            "autorename": false,
            "mute": true
        })
        .to_string();

        let resp = client
            .post("https://content.dropboxapi.com/2/files/upload")
            .bearer_auth(token)
            .header("Dropbox-API-Arg", api_arg)
            .header("Content-Type", "application/octet-stream")
            .body(data.to_vec())
            .send()
            .map_err(|e| format!("Dropbox upload failed: {}", net_error(e)))?;

        if resp.status().is_success() {
            Ok(())
        } else {
            Err(format!(
                "Dropbox upload failed (HTTP {}): {}",
                resp.status(),
                resp.text().unwrap_or_default()
            ))
        }
    }

    fn dropbox_get(&self, token: &str, key: &str) -> Result<Vec<u8>, String> {
        let client = Self::http_client()?;
        let api_arg = json!({ "path": format!("/{}", self.normalized_key(key)) }).to_string();

        let resp = client
            .post("https://content.dropboxapi.com/2/files/download")
            .bearer_auth(token)
            .header("Dropbox-API-Arg", api_arg)
            .send()
            .map_err(|e| format!("Dropbox download failed: {}", net_error(e)))?;

        if resp.status().is_success() {
            resp.bytes()
                .map(|b| b.to_vec())
                .map_err(|e| format!("Failed reading Dropbox file body: {}", net_error(e)))
        } else {
            Err(format!(
                "Dropbox download failed (HTTP {})",
                resp.status()
            ))
        }
    }

    fn dropbox_delete(&self, token: &str, key: &str) -> Result<(), String> {
        let client = Self::http_client()?;
        let payload = json!({ "path": format!("/{}", self.normalized_key(key)) }).to_string();
        let resp = client
            .post("https://api.dropboxapi.com/2/files/delete_v2")
            .bearer_auth(token)
            .header("Content-Type", "application/json")
            .body(payload)
            .send()
            .map_err(|e| format!("Dropbox delete failed: {}", net_error(e)))?;

        if resp.status().is_success() || resp.status().as_u16() == 409 {
            Ok(())
        } else {
            Err(format!("Dropbox delete failed (HTTP {})", resp.status()))
        }
    }

    // ---- OneDrive (Microsoft Graph API) ----
    fn onedrive_put(&self, token: &str, key: &str, data: &[u8]) -> Result<(), String> {
        let client = Self::http_client()?;
        let encoded = self.normalized_key(key);
        let url = format!("https://graph.microsoft.com/v1.0/me/drive/root:/{encoded}:/content");

        let resp = send_with_retry(&RETRY_DELAYS, || {
            Ok(client
                .put(&url)
                .timeout(onedrive_session::CHUNK_TIMEOUT)
                .bearer_auth(token)
                .header("Content-Type", "application/octet-stream")
                .body(data.to_vec()))
        })
        .map_err(|e| format!("OneDrive upload failed: {e}"))?;

        if resp.status().is_success() {
            Ok(())
        } else {
            Err(format!("OneDrive upload failed: {}", http_error(resp)))
        }
    }

    /// Uploads a large file through a resumable session, opening a new session
    /// if OneDrive discards the current one.
    fn onedrive_put_large(
        &self,
        mut token: String,
        key: &str,
        local_path: &Path,
        file_len: u64,
    ) -> Result<(), String> {
        const MAX_SESSIONS: usize = 3;
        let client = Self::http_client()?;
        let encoded = self.normalized_key(key);
        let session_url = format!(
            "https://graph.microsoft.com/v1.0/me/drive/root:/{encoded}:/createUploadSession"
        );

        let mut last_error = String::new();
        for session in 0..MAX_SESSIONS {
            if session > 0 {
                // A long upload can outlive the first access token.
                token = self.resolve_access_token()?;
            }
            let resp = send_with_retry(&RETRY_DELAYS, || {
                Ok(client
                    .post(&session_url)
                    .bearer_auth(&token)
                    .header("Content-Type", "application/json")
                    .body(r#"{"item":{"@microsoft.graph.conflictBehavior":"replace"}}"#))
            })
            .map_err(|e| format!("OneDrive upload session failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("OneDrive upload session failed: {}", http_error(resp)));
            }
            let raw = resp
                .text()
                .map_err(|e| format!("Failed reading OneDrive session response: {}", net_error(e)))?;
            let body: Value = serde_json::from_str(&raw)
                .map_err(|e| format!("Invalid OneDrive session JSON: {e}"))?;
            let upload_url = body
                .get("uploadUrl")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "OneDrive session missing uploadUrl".to_string())?;

            match onedrive_session::upload_file(
                &client,
                upload_url,
                local_path,
                file_len,
                &RETRY_DELAYS,
            ) {
                Ok(()) => return Ok(()),
                Err(e) if e.restart => last_error = e.message,
                Err(e) => return Err(format!("OneDrive upload failed: {}", e.message)),
            }
        }
        Err(format!(
            "OneDrive upload failed: the upload session was lost {MAX_SESSIONS} times: {last_error}"
        ))
    }

    fn onedrive_get(&self, token: &str, key: &str) -> Result<Vec<u8>, String> {
        let client = Self::http_client()?;
        let encoded = self.normalized_key(key);
        let url = format!("https://graph.microsoft.com/v1.0/me/drive/root:/{encoded}:/content");

        let resp = client
            .get(&url)
            .bearer_auth(token)
            .send()
            .map_err(|e| format!("OneDrive download failed: {}", net_error(e)))?;

        if resp.status().is_success() {
            resp.bytes()
                .map(|b| b.to_vec())
                .map_err(|e| format!("Failed reading OneDrive body: {}", net_error(e)))
        } else {
            Err(format!("OneDrive download failed (HTTP {})", resp.status()))
        }
    }

    fn onedrive_delete(&self, token: &str, key: &str) -> Result<(), String> {
        let client = Self::http_client()?;
        let encoded = self.normalized_key(key);
        let url = format!("https://graph.microsoft.com/v1.0/me/drive/root:/{encoded}");

        let resp = client
            .delete(&url)
            .bearer_auth(token)
            .send()
            .map_err(|e| format!("OneDrive delete failed: {}", net_error(e)))?;

        if resp.status().is_success() || resp.status().as_u16() == 404 {
            Ok(())
        } else {
            Err(format!("OneDrive delete failed (HTTP {})", resp.status()))
        }
    }

    // ---- Google Drive API v3 ----
    // Stores Easy2Backup keys cleanly inside the file `name` (or appProperties.e2b_key)
    // so deep hierarchies upload in a single multipart request with zero extra folder round-trips.
    fn gdrive_find_file_id(&self, token: &str, full_key: &str) -> Result<Option<String>, String> {
        let client = Self::http_client()?;
        let escaped = full_key.replace('\\', "\\\\").replace('\'', "\\'");
        let q = format!("name = '{escaped}' and trashed = false");
        let resp = client
            .get("https://www.googleapis.com/drive/v3/files")
            .bearer_auth(token)
            .query(&[("q", q.as_str()), ("fields", "files(id,name)"), ("pageSize", "1")])
            .send()
            .map_err(|e| format!("Google Drive search failed: {}", net_error(e)))?;

        if !resp.status().is_success() {
            return Err(format!("Google Drive search failed (HTTP {})", resp.status()));
        }

        let raw = resp
            .text()
            .map_err(|e| format!("Failed reading Google Drive search response: {}", net_error(e)))?;
        let body: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("Failed parsing Google Drive search response: {e}"))?;

        let id = body
            .get("files")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|f| f.get("id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        Ok(id)
    }

    fn gdrive_put(&self, token: &str, key: &str, data: &[u8]) -> Result<(), String> {
        let client = Self::http_client()?;
        let full_key = self.normalized_key(key);

        if let Some(existing_id) = self.gdrive_find_file_id(token, &full_key)? {
            let url = format!(
                "https://www.googleapis.com/upload/drive/v3/files/{existing_id}?uploadType=media"
            );
            let resp = client
                .patch(&url)
                .bearer_auth(token)
                .header("Content-Type", "application/octet-stream")
                .body(data.to_vec())
                .send()
                .map_err(|e| format!("Google Drive update failed: {}", net_error(e)))?;

            return if resp.status().is_success() {
                Ok(())
            } else {
                Err(format!(
                    "Google Drive update failed (HTTP {}): {}",
                    resp.status(),
                    resp.text().unwrap_or_default()
                ))
            };
        }

        let boundary = "easy2backup_boundary_e2b";
        let metadata = json!({
            "name": full_key,
            "mimeType": "application/octet-stream"
        })
        .to_string();

        let mut body = Vec::with_capacity(metadata.len() + data.len() + 256);
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
        body.extend_from_slice(metadata.as_bytes());
        body.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let resp = client
            .post("https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart")
            .bearer_auth(token)
            .header(
                "Content-Type",
                format!("multipart/related; boundary={boundary}"),
            )
            .body(body)
            .send()
            .map_err(|e| format!("Google Drive upload failed: {}", net_error(e)))?;

        if resp.status().is_success() {
            Ok(())
        } else {
            Err(format!(
                "Google Drive upload failed (HTTP {}): {}",
                resp.status(),
                resp.text().unwrap_or_default()
            ))
        }
    }

    fn gdrive_get(&self, token: &str, key: &str) -> Result<Vec<u8>, String> {
        let full_key = self.normalized_key(key);
        let id = self
            .gdrive_find_file_id(token, &full_key)?
            .ok_or_else(|| format!("Google Drive file not found: {full_key}"))?;
        let client = Self::http_client()?;
        let url = format!("https://www.googleapis.com/drive/v3/files/{id}?alt=media");

        let resp = client
            .get(&url)
            .bearer_auth(token)
            .send()
            .map_err(|e| format!("Google Drive download failed: {}", net_error(e)))?;

        if resp.status().is_success() {
            resp.bytes()
                .map(|b| b.to_vec())
                .map_err(|e| format!("Failed reading Google Drive body: {}", net_error(e)))
        } else {
            Err(format!(
                "Google Drive download failed (HTTP {})",
                resp.status()
            ))
        }
    }

    fn gdrive_delete(&self, token: &str, key: &str) -> Result<(), String> {
        let full_key = self.normalized_key(key);
        if let Some(id) = self.gdrive_find_file_id(token, &full_key)? {
            let client = Self::http_client()?;
            let url = format!("https://www.googleapis.com/drive/v3/files/{id}");
            let resp = client
                .delete(&url)
                .bearer_auth(token)
                .send()
                .map_err(|e| format!("Google Drive delete failed: {}", net_error(e)))?;
            if !resp.status().is_success() && resp.status().as_u16() != 404 {
                return Err(format!("Google Drive delete failed (HTTP {})", resp.status()));
            }
        }
        Ok(())
    }
}

#[async_trait]
impl StorageBackend for CloudBackend {
    fn remote_scheme(&self) -> Option<&'static str> {
        if !self.use_oauth {
            return None;
        }
        match self.kind {
            DestinationType::GoogleDrive => Some("gdrive"),
            DestinationType::OneDrive => Some("onedrive"),
            DestinationType::Dropbox => Some("dropbox"),
            _ => None,
        }
    }

    async fn test_connection(&self) -> ConnectionTestResult {
        let provider = self.provider_label();

        if self.use_oauth {
            let clone = self.clone();
            let res = tokio::task::spawn_blocking(move || {
                let token = match clone.resolve_access_token_with(&[]) {
                    Ok(t) => t,
                    Err(e) => {
                        return ConnectionTestResult {
                            ok: false,
                            message: e,
                            detected_path: None,
                        };
                    }
                };
                let client = match Self::http_client() {
                    Ok(c) => c,
                    Err(e) => {
                        return ConnectionTestResult {
                            ok: false,
                            message: e,
                            detected_path: None,
                        };
                    }
                };

                let (resp, label) = match clone.kind {
                    DestinationType::GoogleDrive => (
                        client
                            .get("https://www.googleapis.com/drive/v3/about?fields=user")
                            .bearer_auth(&token)
                            .send(),
                        "Google Drive",
                    ),
                    DestinationType::OneDrive => (
                        client
                            .get("https://graph.microsoft.com/v1.0/me/drive")
                            .bearer_auth(&token)
                            .send(),
                        "OneDrive",
                    ),
                    DestinationType::Dropbox => (
                        client
                            .post("https://api.dropboxapi.com/2/users/get_current_account")
                            .bearer_auth(&token)
                            .send(),
                        "Dropbox",
                    ),
                    _ => return ConnectionTestResult {
                        ok: false,
                        message: "Unsupported cloud provider.".to_string(),
                        detected_path: None,
                    },
                };

                match resp {
                    Ok(r) if r.status().is_success() => ConnectionTestResult {
                        ok: true,
                        message: format!("Connected to {label} OAuth API successfully."),
                        detected_path: clone.remote_scheme().map(|s| format!("{s}://")),
                    },
                    Ok(r) => ConnectionTestResult {
                        ok: false,
                        message: format!(
                            "{label} API returned HTTP {}: {}",
                            r.status(),
                            r.text().unwrap_or_default().chars().take(160).collect::<String>()
                        ),
                        detected_path: None,
                    },
                    Err(e) => ConnectionTestResult {
                        ok: false,
                        message: format!("{label} connection failed: {}", net_error(e)),
                        detected_path: None,
                    },
                }
            })
            .await;

            return res.unwrap_or_else(|e| ConnectionTestResult {
                ok: false,
                message: format!("OAuth test panicked: {e}"),
                detected_path: None,
            });
        }

        let target = if self.path.trim().is_empty() {
            detect_provider_paths(&self.kind).into_iter().next()
        } else {
            Some(self.path.clone())
        };

        match target {
            Some(p) => {
                let pb = PathBuf::from(&p);
                if let Err(e) = fs::create_dir_all(&pb) {
                    return ConnectionTestResult {
                        ok: false,
                        message: format!("Cannot access {provider} folder '{p}': {e}"),
                        detected_path: Some(p),
                    };
                }
                ConnectionTestResult {
                    ok: true,
                    message: format!("{provider} synced folder is ready: {p}"),
                    detected_path: Some(p),
                }
            }
            None => ConnectionTestResult {
                ok: false,
                message: format!(
                    "No local {provider} sync folder detected. Choose a folder manually or enable OAuth API credentials."
                ),
                detected_path: None,
            },
        }
    }

    fn local_root(&self) -> Option<PathBuf> {
        if self.use_oauth {
            return None;
        }
        if !self.path.trim().is_empty() {
            Some(PathBuf::from(&self.path))
        } else {
            detect_provider_paths(&self.kind).into_iter().next().map(PathBuf::from)
        }
    }

    fn put_file_sync(&self, key: &str, local_path: &Path) -> Result<u64, String> {
        if !self.use_oauth {
            return Err("Cloud destination is configured for local synced folder mode.".to_string());
        }
        let token = self.resolve_access_token()?;
        let file_len = fs::metadata(local_path).map_err(|e| e.to_string())?.len();
        const SMALL_LIMIT: u64 = 4 * 1024 * 1024;

        match self.kind {
            DestinationType::OneDrive if file_len > SMALL_LIMIT => {
                self.onedrive_put_large(token, key, local_path, file_len)?;
                Ok(file_len)
            }
            DestinationType::OneDrive => {
                let client = Self::http_client()?;
                let encoded = self.normalized_key(key);
                let url = format!("https://graph.microsoft.com/v1.0/me/drive/root:/{encoded}:/content");
                let resp = send_with_retry(&RETRY_DELAYS, || {
                    let file = File::open(local_path).map_err(|e| e.to_string())?;
                    Ok(client
                        .put(&url)
                        .timeout(onedrive_session::CHUNK_TIMEOUT)
                        .bearer_auth(&token)
                        .header("Content-Type", "application/octet-stream")
                        .body(Body::sized(file, file_len)))
                })
                .map_err(|e| format!("OneDrive upload failed: {e}"))?;
                if resp.status().is_success() {
                    Ok(file_len)
                } else {
                    Err(format!("OneDrive upload failed: {}", http_error(resp)))
                }
            }
            DestinationType::Dropbox => {
                let client = Self::http_client()?;
                let api_arg = json!({
                    "path": format!("/{}", self.normalized_key(key)),
                    "mode": "overwrite",
                    "autorename": false,
                    "mute": true
                })
                .to_string();
                let file = File::open(local_path).map_err(|e| e.to_string())?;
                let resp = client
                    .post("https://content.dropboxapi.com/2/files/upload")
                    .bearer_auth(&token)
                    .header("Dropbox-API-Arg", api_arg)
                    .header("Content-Type", "application/octet-stream")
                    .body(Body::sized(file, file_len))
                    .send()
                    .map_err(|e| format!("Dropbox stream upload failed: {}", net_error(e)))?;
                if resp.status().is_success() {
                    Ok(file_len)
                } else {
                    Err(format!("Dropbox upload failed (HTTP {})", resp.status()))
                }
            }
            DestinationType::GoogleDrive if file_len > SMALL_LIMIT => {
                // Google Drive resumable upload (streams file body without buffering)
                let client = Self::http_client()?;
                let full_key = self.normalized_key(key);
                if let Some(existing_id) = self.gdrive_find_file_id(&token, &full_key)? {
                    let url = format!(
                        "https://www.googleapis.com/upload/drive/v3/files/{existing_id}?uploadType=media"
                    );
                    let file = File::open(local_path).map_err(|e| e.to_string())?;
                    let resp = client
                        .patch(&url)
                        .bearer_auth(&token)
                        .header("Content-Type", "application/octet-stream")
                        .body(Body::sized(file, file_len))
                        .send()
                        .map_err(|e| format!("Google Drive stream update failed: {}", net_error(e)))?;
                    return if resp.status().is_success() {
                        Ok(file_len)
                    } else {
                        Err(format!("Google Drive update failed (HTTP {})", resp.status()))
                    };
                }

                let init_resp = client
                    .post("https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable")
                    .bearer_auth(&token)
                    .header("Content-Type", "application/json; charset=UTF-8")
                    .header("X-Upload-Content-Length", file_len.to_string())
                    .body(json!({ "name": full_key, "mimeType": "application/octet-stream" }).to_string())
                    .send()
                    .map_err(|e| format!("Google Drive resumable init failed: {}", net_error(e)))?;
                if !init_resp.status().is_success() {
                    return Err(format!("Google Drive resumable init failed (HTTP {})", init_resp.status()));
                }
                let upload_url = init_resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| "Google Drive resumable response missing Location".to_string())?
                    .to_string();

                let file = File::open(local_path).map_err(|e| e.to_string())?;
                let resp = client
                    .put(&upload_url)
                    .header("Content-Type", "application/octet-stream")
                    .body(Body::sized(file, file_len))
                    .send()
                    .map_err(|e| format!("Google Drive resumable upload failed: {}", net_error(e)))?;
                if resp.status().is_success() {
                    Ok(file_len)
                } else {
                    Err(format!("Google Drive upload failed (HTTP {})", resp.status()))
                }
            }
            DestinationType::GoogleDrive => {
                let data = fs::read(local_path).map_err(|e| e.to_string())?;
                self.gdrive_put(&token, key, &data)?;
                Ok(file_len)
            }
            _ => Err("Unsupported OAuth provider.".to_string()),
        }
    }

    fn put_bytes_sync(&self, key: &str, data: &[u8]) -> Result<(), String> {
        if !self.use_oauth {
            return Err("Cloud destination is configured for local synced folder mode.".to_string());
        }
        let token = self.resolve_access_token()?;
        match self.kind {
            DestinationType::Dropbox => self.dropbox_put(&token, key, data),
            DestinationType::OneDrive => self.onedrive_put(&token, key, data),
            DestinationType::GoogleDrive => self.gdrive_put(&token, key, data),
            _ => Err("Unsupported OAuth provider.".to_string()),
        }
    }

    fn get_bytes_sync(&self, key: &str) -> Result<Vec<u8>, String> {
        if !self.use_oauth {
            return Err("Cloud destination is configured for local synced folder mode.".to_string());
        }
        let token = self.resolve_access_token()?;
        match self.kind {
            DestinationType::Dropbox => self.dropbox_get(&token, key),
            DestinationType::OneDrive => self.onedrive_get(&token, key),
            DestinationType::GoogleDrive => self.gdrive_get(&token, key),
            _ => Err("Unsupported OAuth provider.".to_string()),
        }
    }

    fn delete_key_sync(&self, key: &str) -> Result<(), String> {
        if !self.use_oauth {
            return Err("Cloud destination is configured for local synced folder mode.".to_string());
        }
        let token = self.resolve_access_token()?;
        match self.kind {
            DestinationType::Dropbox => self.dropbox_delete(&token, key),
            DestinationType::OneDrive => self.onedrive_delete(&token, key),
            DestinationType::GoogleDrive => self.gdrive_delete(&token, key),
            _ => Err("Unsupported OAuth provider.".to_string()),
        }
    }
}

pub fn detect_provider_paths(kind: &DestinationType) -> Vec<String> {
    let mut found = Vec::new();
    let home = dirs::home_dir();

    match kind {
        DestinationType::OneDrive => {
            for env_var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
                if let Ok(val) = std::env::var(env_var) {
                    let p = PathBuf::from(&val);
                    if p.exists() && !found.contains(&val) {
                        found.push(val);
                    }
                }
            }
            if let Some(h) = &home {
                let p = h.join("OneDrive");
                let s = p.to_string_lossy().to_string();
                if p.exists() && !found.contains(&s) {
                    found.push(s);
                }
            }
        }
        DestinationType::GoogleDrive => {
            if let Some(h) = &home {
                for candidate in ["Google Drive", "My Drive", "GoogleDrive"] {
                    let p = h.join(candidate);
                    let s = p.to_string_lossy().to_string();
                    if p.exists() && !found.contains(&s) {
                        found.push(s);
                    }
                }
            }
            #[cfg(windows)]
            {
                for drive in ['G', 'H', 'I', 'D', 'E', 'F'] {
                    let my_drive = PathBuf::from(format!("{drive}:\\My Drive"));
                    if my_drive.exists() {
                        let s = my_drive.to_string_lossy().to_string();
                        if !found.contains(&s) {
                            found.push(s);
                        }
                    }
                }
            }
        }
        DestinationType::Dropbox => {
            if let Some(h) = &home {
                let p = h.join("Dropbox");
                let s = p.to_string_lossy().to_string();
                if p.exists() && !found.contains(&s) {
                    found.push(s);
                }
            }
        }
        _ => {}
    }

    found
}

pub fn detect_all_cloud_folders() -> Vec<CloudDetectionResult> {
    vec![
        CloudDetectionResult {
            provider: "one_drive".to_string(),
            detected_paths: detect_provider_paths(&DestinationType::OneDrive),
        },
        CloudDetectionResult {
            provider: "google_drive".to_string(),
            detected_paths: detect_provider_paths(&DestinationType::GoogleDrive),
        },
        CloudDetectionResult {
            provider: "dropbox".to_string(),
            detected_paths: detect_provider_paths(&DestinationType::Dropbox),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_cloud_keys_and_schemes() {
        let cb = CloudBackend {
            kind: DestinationType::GoogleDrive,
            path: "/Easy2Backup/".into(),
            use_oauth: true,
            client_id: "cid".into(),
            client_secret: "".into(),
            refresh_token: "".into(),
            access_token: "tok".into(),
        };
        assert_eq!(cb.remote_scheme(), Some("gdrive"));
        assert_eq!(cb.normalized_key("job\\file.bin"), "Easy2Backup/job/file.bin");
    }
}
