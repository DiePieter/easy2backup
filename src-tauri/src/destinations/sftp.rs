use super::StorageBackend;
use crate::models::ConnectionTestResult;
use async_trait::async_trait;
use std::fs::File;
use std::io::{self, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub struct SftpBackend {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub remote_path: String,
    pub identity_file: String,
}

impl SftpBackend {
    fn remote_target(&self) -> String {
        format!("{}@{}", self.username.trim(), self.host.trim())
    }

    fn full_remote_path(&self, key: &str) -> String {
        let base = self.remote_path.trim().trim_end_matches('/');
        let k = key.trim_start_matches('/').replace('\\', "/");
        if base.is_empty() {
            k
        } else {
            format!("{base}/{k}")
        }
    }

    fn posix_quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "'\\''"))
    }

    fn ssh_base_args(&self) -> Vec<String> {
        let mut args = vec![
            "-p".to_string(),
            self.port.to_string(),
            "-o".to_string(),
            "BatchMode=yes".to_string(),
            "-o".to_string(),
            "StrictHostKeyChecking=accept-new".to_string(),
            "-o".to_string(),
            "ConnectTimeout=10".to_string(),
        ];
        if !self.identity_file.trim().is_empty() {
            args.push("-i".to_string());
            args.push(self.identity_file.trim().to_string());
        }
        args.push(self.remote_target());
        args
    }

    pub fn build_uri_prefix(&self, key_prefix: &str) -> String {
        let full = self.full_remote_path(key_prefix);
        format!("sftp://{}@{}:{}{}", self.username.trim(), self.host.trim(), self.port, full)
    }
}

#[async_trait]
impl StorageBackend for SftpBackend {
    fn remote_scheme(&self) -> Option<&'static str> {
        Some("sftp")
    }

    async fn test_connection(&self) -> ConnectionTestResult {
        if self.host.trim().is_empty() || self.username.trim().is_empty() {
            return ConnectionTestResult {
                ok: false,
                message: "SFTP host and username are required.".to_string(),
                detected_path: None,
            };
        }

        let addr_str = format!("{}:{}", self.host.trim(), self.port);
        let tcp_ok = match addr_str.to_socket_addrs() {
            Ok(mut addrs) => match addrs.next() {
                Some(addr) => TcpStream::connect_timeout(&addr, Duration::from_secs(4)),
                None => {
                    return ConnectionTestResult {
                        ok: false,
                        message: format!("No network address resolved for {addr_str}."),
                        detected_path: None,
                    };
                }
            },
            Err(e) => {
                return ConnectionTestResult {
                    ok: false,
                    message: format!("DNS lookup failed for {addr_str}: {e}"),
                    detected_path: None,
                };
            }
        };

        if let Err(e) = tcp_ok {
            return ConnectionTestResult {
                ok: false,
                message: format!("Could not reach {addr_str}: {e}"),
                detected_path: None,
            };
        }

        // Verify SSH command auth & remote path access via OpenSSH
        let mut args = self.ssh_base_args();
        let target_dir = if self.remote_path.trim().is_empty() {
            ".".to_string()
        } else {
            self.remote_path.trim().to_string()
        };
        args.push(format!("mkdir -p {} && echo E2B_OK", Self::posix_quote(&target_dir)));

        match Command::new("ssh").args(&args).output() {
            Ok(out) if out.status.success() => ConnectionTestResult {
                ok: true,
                message: format!(
                    "SSH/SFTP authenticated and writable at {}@{addr_str}:{}",
                    self.username.trim(),
                    target_dir
                ),
                detected_path: Some(format!(
                    "sftp://{}@{addr_str}{}",
                    self.username.trim(),
                    target_dir
                )),
            },
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                ConnectionTestResult {
                    ok: false,
                    message: format!(
                        "Port {addr_str} is reachable, but SSH authentication failed (configure SSH key/agent or Identity File): {stderr}"
                    ),
                    detected_path: None,
                }
            }
            Err(e) => ConnectionTestResult {
                ok: false,
                message: format!("OpenSSH client ('ssh') not found on PATH: {e}"),
                detected_path: None,
            },
        }
    }

    fn local_root(&self) -> Option<PathBuf> {
        None
    }

    fn put_bytes_sync(&self, key: &str, data: &[u8]) -> Result<(), String> {
        let full_path = self.full_remote_path(key);
        let parent = full_path
            .rsplit_once('/')
            .map(|(p, _)| p)
            .unwrap_or(".");
        let remote_cmd = format!(
            "mkdir -p {} && cat > {}",
            Self::posix_quote(parent),
            Self::posix_quote(&full_path)
        );

        let mut args = self.ssh_base_args();
        args.push(remote_cmd);

        let mut child = Command::new("ssh")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to spawn ssh for upload: {e}"))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(data)
                .map_err(|e| format!("Failed streaming upload data to ssh: {e}"))?;
        }

        let output = child
            .wait_with_output()
            .map_err(|e| format!("SSH upload process failed: {e}"))?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(format!("SFTP/SSH upload failed for '{key}': {stderr}"))
        }
    }

    fn put_file_sync(&self, key: &str, local_path: &Path) -> Result<u64, String> {
        let mut file = File::open(local_path).map_err(|e| format!("Failed opening file: {e}"))?;
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let full_path = self.full_remote_path(key);
        let parent = full_path
            .rsplit_once('/')
            .map(|(p, _)| p)
            .unwrap_or(".");
        let remote_cmd = format!(
            "mkdir -p {} && cat > {}",
            Self::posix_quote(parent),
            Self::posix_quote(&full_path)
        );

        let mut args = self.ssh_base_args();
        args.push(remote_cmd);

        let mut child = Command::new("ssh")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to spawn ssh for upload: {e}"))?;

        if let Some(mut stdin) = child.stdin.take() {
            io::copy(&mut file, &mut stdin)
                .map_err(|e| format!("Failed streaming file to ssh: {e}"))?;
        }

        let output = child
            .wait_with_output()
            .map_err(|e| format!("SSH upload process failed: {e}"))?;

        if output.status.success() {
            Ok(len)
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(format!("SFTP/SSH upload failed for '{key}': {stderr}"))
        }
    }

    fn get_bytes_sync(&self, key: &str) -> Result<Vec<u8>, String> {
        let full_path = self.full_remote_path(key);
        let mut args = self.ssh_base_args();
        args.push(format!("cat {}", Self::posix_quote(&full_path)));

        let output = Command::new("ssh")
            .args(&args)
            .output()
            .map_err(|e| format!("Failed to spawn ssh for download: {e}"))?;

        if output.status.success() {
            Ok(output.stdout)
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(format!("SFTP/SSH download failed for '{key}': {stderr}"))
        }
    }

    fn delete_key_sync(&self, key: &str) -> Result<(), String> {
        let full_path = self.full_remote_path(key);
        let mut args = self.ssh_base_args();
        args.push(format!("rm -f {}", Self::posix_quote(&full_path)));

        let output = Command::new("ssh")
            .args(&args)
            .output()
            .map_err(|e| format!("Failed to spawn ssh for delete: {e}"))?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(format!("SFTP/SSH delete failed for '{key}': {stderr}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sftp_paths_and_quotes_safely() {
        let sftp = SftpBackend {
            host: "nas.local".into(),
            port: 2222,
            username: "backup".into(),
            remote_path: "/srv/backups/".into(),
            identity_file: "".into(),
        };
        assert_eq!(
            sftp.full_remote_path("Easy2Backup\\job/file.txt"),
            "/srv/backups/Easy2Backup/job/file.txt"
        );
        assert_eq!(
            SftpBackend::posix_quote("/srv/it's safe/file"),
            "'/srv/it'\\''s safe/file'"
        );
    }
}
