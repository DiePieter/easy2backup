//! Resumable OneDrive / SharePoint upload sessions.
//! See https://learn.microsoft.com/graph/api/driveitem-createuploadsession

use super::http_util::{http_error, is_retryable_status, net_error, retry_after};
use reqwest::blocking::Client;
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::thread;
use std::time::Duration;

/// Microsoft Graph requires every chunk except the last to be a multiple of 320 KiB.
const CHUNK_UNIT: u64 = 320 * 1024;
/// 5 MiB: small enough that slow connections lose little work when a chunk fails.
pub const CHUNK_SIZE: u64 = 16 * CHUNK_UNIT;
/// Allows a 5 MiB chunk to finish at roughly 0.15 Mbps.
pub const CHUNK_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug)]
pub struct SessionError {
    pub message: String,
    /// The session itself is gone, so the upload has to start over in a new one.
    pub restart: bool,
}

impl SessionError {
    fn fatal(message: String) -> Self {
        Self { message, restart: false }
    }

    fn expired(message: String) -> Self {
        Self { message, restart: true }
    }
}

/// Reads the first byte offset the server still needs from a session response.
fn next_expected_offset(body: &str) -> Option<u64> {
    serde_json::from_str::<Value>(body)
        .ok()?
        .get("nextExpectedRanges")?
        .get(0)?
        .as_str()?
        .split('-')
        .next()?
        .parse()
        .ok()
}

/// Uploads `local_path` to an open session. After a failure it asks the server
/// which bytes arrived and resumes there. `delays` applies per stretch without
/// progress, so a long upload can survive many separate interruptions.
pub fn upload_file(
    client: &Client,
    upload_url: &str,
    local_path: &Path,
    file_len: u64,
    delays: &[Duration],
) -> Result<(), SessionError> {
    let mut file = File::open(local_path).map_err(|e| SessionError::fatal(e.to_string()))?;
    let mut offset = 0u64;
    let mut furthest = 0u64;
    let mut failures = 0usize;

    while offset < file_len {
        let size = CHUNK_SIZE.min(file_len - offset);
        let mut chunk = vec![0u8; size as usize];
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.read_exact(&mut chunk))
            .map_err(|e| {
                SessionError::fatal(format!(
                    "could not read the file (it may have changed during the backup): {e}"
                ))
            })?;

        let end = offset + size - 1;
        let sent = client
            .put(upload_url)
            .timeout(CHUNK_TIMEOUT)
            .header("Content-Range", format!("bytes {offset}-{end}/{file_len}"))
            .body(chunk)
            .send();

        let mut server_wait = Duration::ZERO;
        let problem = match sent {
            Ok(resp) => match resp.status().as_u16() {
                200 | 201 => return Ok(()),
                202 => {
                    let body = resp.text().unwrap_or_default();
                    let next = next_expected_offset(&body).unwrap_or(end + 1);
                    if next > furthest {
                        offset = next;
                        furthest = next;
                        failures = 0;
                        continue;
                    }
                    "OneDrive did not keep the uploaded data".to_string()
                }
                401 | 404 | 410 => return Err(SessionError::expired(http_error(resp))),
                // 416: the server already has this range, so resynchronise below.
                status if status == 416 || is_retryable_status(status) => {
                    server_wait = retry_after(&resp);
                    http_error(resp)
                }
                _ => return Err(SessionError::fatal(http_error(resp))),
            },
            Err(e) => net_error(e),
        };

        let Some(delay) = delays.get(failures) else {
            return Err(SessionError::fatal(format!(
                "gave up after {} attempts at {}% of the file: {problem}",
                failures + 1,
                offset * 100 / file_len
            )));
        };
        failures += 1;
        thread::sleep(server_wait.max(*delay));

        // If this check fails too, resend the same chunk and let that decide.
        if let Ok(resp) = client.get(upload_url).send() {
            let status = resp.status();
            if matches!(status.as_u16(), 401 | 404 | 410) {
                return Err(SessionError::expired(http_error(resp)));
            }
            if status.is_success() {
                if let Some(next) = next_expected_offset(&resp.text().unwrap_or_default()) {
                    offset = next;
                    if next > furthest {
                        furthest = next;
                        failures = 0;
                    }
                }
            }
        }
    }

    // Only 200/201 confirms that OneDrive assembled the file.
    Err(SessionError::expired(
        "OneDrive did not confirm that the file was completed".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    const NO_WAIT: [Duration; 2] = [Duration::ZERO; 2];

    /// One scripted reply; `Drop` closes the connection without answering.
    enum Reply {
        Drop,
        Send(u16, &'static str),
    }

    struct Fixture {
        url: String,
        path: PathBuf,
        /// "METHOD content-range" for each request.
        requests: Arc<Mutex<Vec<String>>>,
        /// File contents as assembled from chunks that got a 2xx reply.
        stored: Arc<Mutex<Vec<u8>>>,
        data: Vec<u8>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn fixture(len: usize, script: Vec<Reply>) -> Fixture {
        let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let path = std::env::temp_dir().join(format!("e2b_test_{}.bin", uuid::Uuid::new_v4()));
        std::fs::write(&path, &data).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/uploadSession?tempauth=SECRET",
            listener.local_addr().unwrap()
        );
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stored = Arc::new(Mutex::new(vec![0u8; len]));
        let (seen, sink) = (requests.clone(), stored.clone());

        thread::spawn(move || {
            for reply in script {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let method = line.split(' ').next().unwrap().to_string();
                let (mut length, mut range) = (0usize, String::new());
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let Some((name, value)) = header.trim().split_once(':') else {
                        break;
                    };
                    match name.to_ascii_lowercase().as_str() {
                        "content-length" => length = value.trim().parse().unwrap(),
                        "content-range" => range = value.trim().to_string(),
                        _ => {}
                    }
                }
                let mut body = vec![0u8; length];
                reader.read_exact(&mut body).unwrap();
                seen.lock().unwrap().push(format!("{method} {range}").trim().to_string());

                if let Reply::Send(status, text) = reply {
                    if method == "PUT" && status < 300 {
                        let start: usize = range
                            .trim_start_matches("bytes ")
                            .split('-')
                            .next()
                            .unwrap()
                            .parse()
                            .unwrap();
                        sink.lock().unwrap()[start..start + length].copy_from_slice(&body);
                    }
                    write!(
                        stream,
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                        text.len()
                    )
                    .unwrap();
                }
            }
        });

        Fixture { url, path, requests, stored, data }
    }

    fn run(f: &Fixture) -> Result<(), SessionError> {
        let client = Client::builder().no_proxy().build().unwrap();
        upload_file(&client, &f.url, &f.path, f.data.len() as u64, &NO_WAIT)
    }

    #[test]
    fn chunk_size_is_accepted_by_graph() {
        assert_eq!(CHUNK_SIZE % CHUNK_UNIT, 0);
        assert!(CHUNK_SIZE < 60 * 1024 * 1024);
    }

    #[test]
    fn parses_next_expected_ranges() {
        assert_eq!(next_expected_offset(r#"{"nextExpectedRanges":["26-"]}"#), Some(26));
        assert_eq!(next_expected_offset(r#"{"nextExpectedRanges":["5-9","20-"]}"#), Some(5));
        assert_eq!(next_expected_offset(r#"{"nextExpectedRanges":[]}"#), None);
        assert_eq!(next_expected_offset("oops"), None);
    }

    #[test]
    fn resumes_after_dropped_connection_and_server_error() {
        let f = fixture(
            CHUNK_SIZE as usize + 1000,
            vec![
                Reply::Drop,
                Reply::Send(200, r#"{"nextExpectedRanges":["0-"]}"#),
                Reply::Send(202, r#"{"nextExpectedRanges":["5242880-"]}"#),
                Reply::Send(503, ""),
                Reply::Send(200, r#"{"nextExpectedRanges":["5242880-"]}"#),
                Reply::Send(201, "{}"),
            ],
        );
        run(&f).unwrap();
        assert_eq!(
            *f.requests.lock().unwrap(),
            [
                "PUT bytes 0-5242879/5243880",
                "GET",
                "PUT bytes 0-5242879/5243880",
                "PUT bytes 5242880-5243879/5243880",
                "GET",
                "PUT bytes 5242880-5243879/5243880",
            ]
        );
        assert!(*f.stored.lock().unwrap() == f.data, "uploaded bytes differ");
    }

    #[test]
    fn skips_data_the_server_already_received() {
        // The chunk arrived but its reply was lost.
        let f = fixture(
            CHUNK_SIZE as usize + 1000,
            vec![
                Reply::Drop,
                Reply::Send(200, r#"{"nextExpectedRanges":["5242880-"]}"#),
                Reply::Send(201, "{}"),
            ],
        );
        run(&f).unwrap();
        assert_eq!(
            f.requests.lock().unwrap().last().unwrap(),
            "PUT bytes 5242880-5243879/5243880"
        );
    }

    #[test]
    fn gives_up_with_a_clear_error_and_no_link() {
        let status = r#"{"nextExpectedRanges":["0-"]}"#;
        let f = fixture(
            1000,
            vec![
                Reply::Drop,
                Reply::Send(200, status),
                Reply::Drop,
                Reply::Send(200, status),
                Reply::Drop,
            ],
        );
        let err = run(&f).unwrap_err();
        assert!(!err.restart);
        assert!(err.message.starts_with("gave up after 3 attempts at 0%"), "{}", err.message);
        assert!(!err.message.contains("SECRET"), "{}", err.message);
    }

    #[test]
    fn permanent_errors_fail_at_once_and_lost_sessions_restart() {
        let f = fixture(
            1000,
            vec![Reply::Send(
                507,
                r#"{"error":{"code":"quotaLimitReached","message":"Drive is full"}}"#,
            )],
        );
        let err = run(&f).unwrap_err();
        assert!(!err.restart);
        assert!(err.message.contains("quotaLimitReached: Drive is full"), "{}", err.message);

        let f = fixture(1000, vec![Reply::Send(404, "")]);
        assert!(run(&f).unwrap_err().restart);

        // All bytes accepted, but never confirmed as complete.
        let f = fixture(1000, vec![Reply::Send(202, "{}")]);
        assert!(run(&f).unwrap_err().restart);
    }
}
