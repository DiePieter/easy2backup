//! Shared HTTP helpers: readable errors that never expose URLs, and retry handling.
//!
//! Upload-session URLs carry temporary access tokens in their query string, so a
//! URL must never reach a log, an email or the UI.

use reqwest::blocking::{RequestBuilder, Response};
use serde_json::Value;
use std::error::Error as _;
use std::thread;
use std::time::Duration;

/// Waits between attempts after a temporary failure (five attempts in total).
pub const RETRY_DELAYS: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
];

/// Longest wait we honour when a server asks us to slow down.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);

/// Describes a network error with its underlying reason and without its URL.
pub fn net_error(error: reqwest::Error) -> String {
    let error = error.without_url();
    let summary = if error.is_timeout() {
        "the request timed out (slow or unstable connection)".to_string()
    } else if error.is_connect() {
        "could not connect to the server".to_string()
    } else {
        error.to_string()
    };

    let mut parts = vec![summary];
    let mut source = error.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !parts.iter().any(|p| p.contains(&text)) {
            parts.push(text);
        }
        source = cause.source();
    }
    redact_urls(&parts.join(": "))
}

/// Describes an unsuccessful HTTP response, including the provider's own error message.
pub fn http_error(resp: Response) -> String {
    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    let detail = serde_json::from_str::<Value>(&body).ok().and_then(|v| {
        let error = v.get("error")?;
        let code = error.get("code").and_then(|c| c.as_str()).unwrap_or("");
        let message = error.get("message").and_then(|m| m.as_str()).unwrap_or("");
        let joined = [code, message]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(": ");
        (!joined.is_empty()).then_some(joined)
    });
    match detail {
        Some(d) => format!("HTTP {status}: {}", redact_urls(&d)),
        None => format!("HTTP {status}"),
    }
}

/// Replaces every URL in `text` with just its scheme and host.
pub fn redact_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let start = match (rest.find("https://"), rest.find("http://")) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => break,
        };
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '<' | '>'))
            .unwrap_or(tail.len());
        // Keep sentence punctuation that merely follows the URL.
        let url = tail[..end].trim_end_matches([')', ',', ':', ';', '.']);

        let scheme_len = url.find("://").map_or(0, |i| i + 3);
        let after_scheme = &url[scheme_len..];
        let authority_len = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let host = after_scheme[..authority_len]
            .rsplit('@')
            .next()
            .unwrap_or("");
        out.push_str(&url[..scheme_len]);
        out.push_str(host);
        if after_scheme.len() > authority_len {
            out.push_str("/[hidden]");
        }
        rest = &tail[url.len()..];
    }
    out.push_str(rest);
    out
}

/// True for HTTP statuses that normally succeed when tried again later.
pub fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500 | 502 | 503 | 504 | 509)
}

/// Reads a `Retry-After` header given in seconds, capped to a sensible maximum.
pub fn retry_after(resp: &Response) -> Duration {
    resp.headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|secs| Duration::from_secs(secs).min(MAX_RETRY_AFTER))
        .unwrap_or_default()
}

/// Sends a request, retrying network errors and temporary server errors.
/// `build` runs once per attempt so that streamed bodies are reopened.
pub fn send_with_retry(
    delays: &[Duration],
    build: impl Fn() -> Result<RequestBuilder, String>,
) -> Result<Response, String> {
    let mut attempt = 0;
    loop {
        let delay = delays.get(attempt).copied();
        match (build()?.send(), delay) {
            (Ok(resp), Some(delay)) if is_retryable_status(resp.status().as_u16()) => {
                thread::sleep(delay.max(retry_after(&resp)));
            }
            (Ok(resp), _) => return Ok(resp),
            (Err(_), Some(delay)) => thread::sleep(delay),
            (Err(e), None) => {
                return Err(format!(
                    "gave up after {} attempt(s): {}",
                    attempt + 1,
                    net_error(e)
                ))
            }
        }
        attempt += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_url_paths_and_tokens() {
        let raw = "error sending request for url (https://x-my.sharepoint.com/personal/a/uploadSession?guid=%27e1%27&tempauth=v1.SECRET): closed";
        assert_eq!(
            redact_urls(raw),
            "error sending request for url (https://x-my.sharepoint.com/[hidden]): closed"
        );
        assert_eq!(
            redact_urls(r#"{"a":"http://u:pw@h.com?t=SECRET","b":"https://h2.com"}"#),
            r#"{"a":"http://h.com/[hidden]","b":"https://h2.com"}"#
        );
        assert_eq!(redact_urls("no links é here"), "no links é here");
    }

    #[test]
    fn network_errors_hide_the_url_and_explain_the_cause() {
        // Bind then drop a listener so the port refuses connections.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        let err = client
            .get(format!("http://127.0.0.1:{port}/up?tempauth=SECRET"))
            .send()
            .unwrap_err();
        let text = net_error(err);
        assert!(!text.contains("SECRET"), "{text}");
        assert!(text.starts_with("could not connect to the server: "), "{text}");
    }
}
