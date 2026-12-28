use super::StorageBackend;
use crate::models::ConnectionTestResult;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use reqwest::blocking::{Body, Client};
use reqwest::Method;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

type HmacSha256 = Hmac<Sha256>;

pub struct S3Backend {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn derive_signing_key(secret_key: &str, date_stamp: &str, region: &str, service: &str) -> Vec<u8> {
    let k_date = hmac_sha256(format!("AWS4{secret_key}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    hmac_sha256(&k_service, b"aws4_request")
}

/// Percent-encodes an S3 object key segment per RFC 3986 while preserving `/`.
fn encode_s3_path(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            let mut out = String::new();
            for b in seg.bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    out.push(b as char);
                } else {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("/")
}

impl S3Backend {
    pub fn build_url(&self, object_key: Option<&str>) -> Result<(Url, String), String> {
        let bucket = self.bucket.trim();
        if bucket.is_empty() {
            return Err("S3 bucket name is required.".to_string());
        }

        let clean_prefix = self.prefix.trim().trim_matches('/');
        let full_key = match object_key {
            Some(k) => {
                let ck = k.trim_start_matches('/').replace('\\', "/");
                if clean_prefix.is_empty() {
                    ck
                } else {
                    format!("{clean_prefix}/{ck}")
                }
            }
            None => String::new(),
        };

        let raw_endpoint = self.endpoint.trim().trim_end_matches('/');
        let (base, path_prefix) = if raw_endpoint.is_empty() {
            // Standard AWS virtual-hosted-style URL
            let host = format!("{bucket}.s3.{}.amazonaws.com", self.region.trim());
            (format!("https://{host}"), String::new())
        } else {
            // Path-style URL for S3-compatible providers (R2, B2, MinIO, Wasabi, etc.)
            let with_scheme = if raw_endpoint.starts_with("http://")
                || raw_endpoint.starts_with("https://")
            {
                raw_endpoint.to_string()
            } else {
                format!("https://{raw_endpoint}")
            };
            (with_scheme, format!("/{bucket}"))
        };

        let canonical_uri = if full_key.is_empty() {
            if path_prefix.is_empty() {
                "/".to_string()
            } else {
                format!("{path_prefix}/")
            }
        } else {
            format!("{path_prefix}/{}", encode_s3_path(&full_key))
        };

        let full_url_str = format!("{base}{canonical_uri}");
        let url = Url::parse(&full_url_str)
            .map_err(|e| format!("Invalid S3 URL '{full_url_str}': {e}"))?;

        Ok((url, canonical_uri))
    }

    pub fn sign_headers_with_hash(
        &self,
        method: &str,
        url: &Url,
        canonical_uri: &str,
        canonical_query: &str,
        payload_hash: &str,
        now: DateTime<Utc>,
    ) -> Result<Vec<(String, String)>, String> {
        if self.access_key.trim().is_empty() || self.secret_key.trim().is_empty() {
            return Err("S3 access key and secret key are both required.".to_string());
        }

        let host = match url.port() {
            Some(p) => format!("{}:{p}", url.host_str().unwrap_or("")),
            None => url.host_str().unwrap_or("").to_string(),
        };

        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();

        let canonical_headers = format!(
            "host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n"
        );
        let signed_headers = "host;x-amz-content-sha256;x-amz-date";

        let canonical_request = format!(
            "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
        );

        let region = self.region.trim();
        let scope = format!("{date_stamp}/{region}/s3/aws4_request");
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            sha256_hex(canonical_request.as_bytes())
        );

        let signing_key = derive_signing_key(self.secret_key.trim(), &date_stamp, region, "s3");
        let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));

        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
            self.access_key.trim()
        );

        Ok(vec![
            ("Host".to_string(), host),
            ("x-amz-content-sha256".to_string(), payload_hash.to_string()),
            ("x-amz-date".to_string(), amz_date),
            ("Authorization".to_string(), authorization),
        ])
    }

    pub fn sign_headers(
        &self,
        method: &str,
        url: &Url,
        canonical_uri: &str,
        canonical_query: &str,
        payload: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Vec<(String, String)>, String> {
        let payload_hash = sha256_hex(payload);
        self.sign_headers_with_hash(method, url, canonical_uri, canonical_query, &payload_hash, now)
    }

    fn http_client() -> Result<Client, String> {
        Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| format!("Failed to initialize HTTP client: {e}"))
    }

    fn send_signed(
        &self,
        method: Method,
        object_key: Option<&str>,
        query: &str,
        payload: &[u8],
    ) -> Result<reqwest::blocking::Response, String> {
        let (mut url, canonical_uri) = self.build_url(object_key)?;
        if !query.is_empty() {
            url.set_query(Some(query));
        }

        let headers = self.sign_headers(
            method.as_str(),
            &url,
            &canonical_uri,
            query,
            payload,
            Utc::now(),
        )?;

        let client = Self::http_client()?;
        let mut req = client.request(method, url);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        if !payload.is_empty() {
            req = req.body(payload.to_vec());
        }

        req.send()
            .map_err(|e| format!("S3 request failed: {e}"))
    }
}

#[async_trait]
impl StorageBackend for S3Backend {
    async fn test_connection(&self) -> ConnectionTestResult {
        if self.bucket.trim().is_empty() {
            return ConnectionTestResult {
                ok: false,
                message: "S3 bucket name is required.".to_string(),
                detected_path: None,
            };
        }
        if self.access_key.trim().is_empty() || self.secret_key.trim().is_empty() {
            return ConnectionTestResult {
                ok: false,
                message: "Both S3 Access Key ID and Secret Access Key are required.".to_string(),
                detected_path: None,
            };
        }

        let endpoint = self.endpoint.clone();
        let bucket = self.bucket.clone();
        let region = self.region.clone();
        let prefix = self.prefix.clone();
        let access_key = self.access_key.clone();
        let secret_key = self.secret_key.clone();

        let res = tokio::task::spawn_blocking(move || {
            let probe = S3Backend {
                endpoint,
                bucket: bucket.clone(),
                region: region.clone(),
                prefix,
                access_key,
                secret_key,
            };
            let target = probe
                .build_url(None)
                .map(|(u, _)| u.to_string())
                .unwrap_or_else(|_| format!("s3://{bucket}"));

            match probe.send_signed(Method::GET, None, "list-type=2&max-keys=1", &[]) {
                Ok(resp) if resp.status().is_success() => ConnectionTestResult {
                    ok: true,
                    message: format!("Connected to S3 bucket '{bucket}' ({region}) via AWS SigV4."),
                    detected_path: Some(target),
                },
                Ok(resp) => {
                    let status = resp.status();
                    let body = resp.text().unwrap_or_default();
                    let snippet: String = body.chars().take(180).collect();
                    ConnectionTestResult {
                        ok: false,
                        message: format!("S3 returned HTTP {status}: {snippet}"),
                        detected_path: Some(target),
                    }
                }
                Err(e) => ConnectionTestResult {
                    ok: false,
                    message: e,
                    detected_path: Some(target),
                },
            }
        })
        .await;

        res.unwrap_or_else(|e| ConnectionTestResult {
            ok: false,
            message: format!("Connection test failed: {e}"),
            detected_path: None,
        })
    }

    fn remote_scheme(&self) -> Option<&'static str> {
        Some("s3")
    }

    fn local_root(&self) -> Option<PathBuf> {
        None
    }

    fn put_file_sync(&self, key: &str, local_path: &Path) -> Result<u64, String> {
        const MULTIPART_THRESHOLD: u64 = 16 * 1024 * 1024;
        const CHUNK_SIZE: usize = 8 * 1024 * 1024;

        let meta = std::fs::metadata(local_path).map_err(|e| e.to_string())?;
        let file_len = meta.len();

        if file_len <= MULTIPART_THRESHOLD {
            let file_hash = crate::hasher::sha256_file(local_path).map_err(|e| e.to_string())?;
            let file = File::open(local_path).map_err(|e| e.to_string())?;
            let (url, canonical_uri) = self.build_url(Some(key))?;
            let headers = self.sign_headers_with_hash(
                "PUT",
                &url,
                &canonical_uri,
                "",
                &file_hash,
                Utc::now(),
            )?;
            let client = Self::http_client()?;
            let mut req = client.put(url).body(Body::sized(file, file_len));
            for (k, v) in headers {
                req = req.header(k, v);
            }
            let resp = req.send().map_err(|e| format!("S3 stream PUT failed: {e}"))?;
            if resp.status().is_success() {
                return Ok(file_len);
            }
            return Err(format!(
                "S3 PUT failed for '{key}' (HTTP {}): {}",
                resp.status(),
                resp.text().unwrap_or_default().chars().take(200).collect::<String>()
            ));
        }

        // Large file: S3 Multipart Upload in 8 MB chunks
        let init_resp = self.send_signed(Method::POST, Some(key), "uploads=", &[])?;
        if !init_resp.status().is_success() {
            return Err(format!(
                "S3 multipart init failed (HTTP {})",
                init_resp.status()
            ));
        }
        let init_xml = init_resp.text().unwrap_or_default();
        let upload_id = extract_xml_tag(&init_xml, "UploadId")
            .ok_or_else(|| "S3 multipart response missing UploadId".to_string())?;

        let mut file = File::open(local_path).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; CHUNK_SIZE];
        let mut part_num = 1usize;
        let mut completed_parts = Vec::new();

        loop {
            let mut filled = 0;
            while filled < CHUNK_SIZE {
                let n = file.read(&mut buf[filled..]).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            if filled == 0 {
                break;
            }

            let query = format!("partNumber={part_num}&uploadId={upload_id}");
            let part_resp = match self.send_signed(Method::PUT, Some(key), &query, &buf[..filled]) {
                Ok(r) if r.status().is_success() => r,
                Ok(r) => {
                    let _ = self.send_signed(Method::DELETE, Some(key), &format!("uploadId={upload_id}"), &[]);
                    return Err(format!("S3 multipart part {part_num} failed (HTTP {})", r.status()));
                }
                Err(e) => {
                    let _ = self.send_signed(Method::DELETE, Some(key), &format!("uploadId={upload_id}"), &[]);
                    return Err(e);
                }
            };

            let etag = part_resp
                .headers()
                .get("etag")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("\"\"")
                .to_string();
            completed_parts.push((part_num, etag));
            part_num += 1;
        }

        let mut xml = String::from("<CompleteMultipartUpload>");
        for (num, etag) in completed_parts {
            xml.push_str(&format!("<Part><PartNumber>{num}</PartNumber><ETag>{etag}</ETag></Part>"));
        }
        xml.push_str("</CompleteMultipartUpload>");

        let fin_resp = self.send_signed(
            Method::POST,
            Some(key),
            &format!("uploadId={upload_id}"),
            xml.as_bytes(),
        )?;
        if fin_resp.status().is_success() {
            Ok(file_len)
        } else {
            Err(format!("S3 multipart complete failed (HTTP {})", fin_resp.status()))
        }
    }

    fn put_bytes_sync(&self, key: &str, data: &[u8]) -> Result<(), String> {
        let resp = self.send_signed(Method::PUT, Some(key), "", data)?;
        if resp.status().is_success() {
            Ok(())
        } else {
            let status = resp.status();
            let body = resp.text().unwrap_or_default();
            Err(format!(
                "S3 PUT failed for '{key}' (HTTP {status}): {}",
                body.chars().take(200).collect::<String>()
            ))
        }
    }

    fn get_bytes_sync(&self, key: &str) -> Result<Vec<u8>, String> {
        let resp = self.send_signed(Method::GET, Some(key), "", &[])?;
        if resp.status().is_success() {
            resp.bytes()
                .map(|b| b.to_vec())
                .map_err(|e| format!("Failed reading S3 body for '{key}': {e}"))
        } else {
            Err(format!("S3 GET failed for '{key}' (HTTP {})", resp.status()))
        }
    }

    fn delete_key_sync(&self, key: &str) -> Result<(), String> {
        let resp = self.send_signed(Method::DELETE, Some(key), "", &[])?;
        if resp.status().is_success() || resp.status().as_u16() == 404 {
            Ok(())
        } else {
            Err(format!(
                "S3 DELETE failed for '{key}' (HTTP {})",
                resp.status()
            ))
        }
    }
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn builds_aws_and_custom_endpoint_urls() {
        let aws = S3Backend {
            endpoint: String::new(),
            bucket: "my-bucket".into(),
            region: "eu-west-1".into(),
            prefix: "easy2backup".into(),
            access_key: "AKIA".into(),
            secret_key: "SECRET".into(),
        };
        let (url, uri) = aws.build_url(Some("docs/hello world.txt")).unwrap();
        assert_eq!(url.host_str(), Some("my-bucket.s3.eu-west-1.amazonaws.com"));
        assert_eq!(uri, "/easy2backup/docs/hello%20world.txt");

        let minio = S3Backend {
            endpoint: "http://127.0.0.1:9000".into(),
            bucket: "backups".into(),
            region: "us-east-1".into(),
            prefix: "".into(),
            access_key: "minio".into(),
            secret_key: "minio123".into(),
        };
        let (url2, uri2) = minio.build_url(Some("a/b.bin")).unwrap();
        assert_eq!(url2.as_str(), "http://127.0.0.1:9000/backups/a/b.bin");
        assert_eq!(uri2, "/backups/a/b.bin");
    }

    #[test]
    fn sigv4_produces_deterministic_authorization_header() {
        let s3 = S3Backend {
            endpoint: String::new(),
            bucket: "examplebucket".into(),
            region: "us-east-1".into(),
            prefix: String::new(),
            access_key: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
        };
        let (url, uri) = s3.build_url(Some("test.txt")).unwrap();
        let fixed_time = Utc.with_ymd_and_hms(2026, 12, 28, 10, 0, 0).unwrap();
        let headers = s3
            .sign_headers("PUT", &url, &uri, "", b"hello", fixed_time)
            .unwrap();
        let auth = headers
            .iter()
            .find(|(k, _)| k == "Authorization")
            .map(|(_, v)| v.as_str())
            .unwrap();
        assert!(auth.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20261228/us-east-1/s3/aws4_request"
        ));
        assert!(auth.contains("Signature="));
    }
}
