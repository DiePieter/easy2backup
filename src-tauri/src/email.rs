use crate::models::{EmailSettings, RunLog, RunStatus};
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message, SmtpTransport, Transport};

/// Determines whether an email alert should be sent for the given job & run status.
pub fn should_send_email(settings: &EmailSettings, job_id: &str, status: &RunStatus) -> bool {
    if !settings.enabled || settings.smtp_host.trim().is_empty() || settings.recipients.is_empty() {
        return false;
    }

    if settings.job_filter_mode == "selected"
        && !settings.selected_job_ids.iter().any(|id| id == job_id)
    {
        return false;
    }

    match status {
        RunStatus::Success => settings.notify_on_success,
        RunStatus::Warning => settings.notify_on_warning,
        RunStatus::Failed => settings.notify_on_failed,
        RunStatus::Running => false,
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx < units.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{val:.1} {}", units[idx])
    }
}

fn format_duration(ms: u64) -> String {
    if ms < 1000 {
        return format!("{ms} ms");
    }
    let secs = ms as f64 / 1000.0;
    if secs < 60.0 {
        return format!("{secs:.1} s");
    }
    let mins = (secs / 60.0).floor() as u64;
    let rem = (secs % 60.0).round() as u64;
    format!("{mins}m {rem}s")
}

fn status_label(status: &RunStatus) -> &'static str {
    match status {
        RunStatus::Success => "SUCCESS",
        RunStatus::Warning => "WARNING",
        RunStatus::Failed => "FAILED",
        RunStatus::Running => "RUNNING",
    }
}

pub fn build_backup_email_content(log: &RunLog) -> (String, String) {
    let label = status_label(&log.status);
    let subject = format!("[Easy2Backup] [{label}] {}", log.job_name);

    let mut body = String::new();
    body.push_str(&format!("Backup Job: {}\n", log.job_name));
    body.push_str(&format!("Status:     {label}\n"));
    body.push_str(&format!(
        "Started:    {}\n",
        log.started_at.format("%Y-%m-%d %H:%M:%S UTC")
    ));
    body.push_str(&format!("Duration:   {}\n", format_duration(log.duration_ms)));
    body.push_str(&format!(
        "Files:      {} copied, {} skipped, {} deleted\n",
        log.files_copied, log.files_skipped, log.files_deleted
    ));
    body.push_str(&format!("Data Sent:  {}\n\n", format_bytes(log.bytes_copied)));
    body.push_str(&format!("Summary:\n{}\n", log.message));

    if !log.details.is_empty() {
        body.push_str("\nDetails / Warnings:\n");
        for line in log.details.iter().take(25) {
            body.push_str(&format!("- {line}\n"));
        }
        if log.details.len() > 25 {
            body.push_str(&format!("...and {} more.\n", log.details.len() - 25));
        }
    }

    (subject, body)
}

pub fn send_email_sync(
    settings: &EmailSettings,
    smtp_password: Option<&str>,
    subject: &str,
    body: &str,
) -> Result<(), String> {
    let host = settings.smtp_host.trim();
    if host.is_empty() {
        return Err("SMTP host is required.".to_string());
    }

    let from_addr = if settings.from_email.trim().is_empty() {
        settings.username.trim()
    } else {
        settings.from_email.trim()
    };
    if from_addr.is_empty() {
        return Err("From Email (or SMTP Username) is required.".to_string());
    }

    let from_name = if settings.from_name.trim().is_empty() {
        None
    } else {
        Some(settings.from_name.trim().to_string())
    };
    let from_mailbox: Mailbox = from_addr
        .parse()
        .map_err(|e| format!("Invalid From Email '{from_addr}': {e}"))?;
    let from_mailbox = Mailbox::new(from_name, from_mailbox.email);

    let recipients: Vec<String> = settings
        .recipients
        .iter()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .collect();
    if recipients.is_empty() {
        return Err("Add at least one recipient email address.".to_string());
    }

    let mut builder = Message::builder()
        .from(from_mailbox)
        .subject(subject);

    for rcpt in &recipients {
        let mb: Mailbox = rcpt
            .parse()
            .map_err(|e| format!("Invalid recipient email '{rcpt}': {e}"))?;
        builder = builder.to(mb);
    }

    let message = builder
        .body(body.to_string())
        .map_err(|e| format!("Failed building email message: {e}"))?;

    let mut transport_builder = match settings.security.as_str() {
        "ssl" => SmtpTransport::relay(host)
            .map_err(|e| format!("Invalid SSL SMTP host '{host}': {e}"))?,
        "none" => SmtpTransport::builder_dangerous(host),
        _ => SmtpTransport::starttls_relay(host)
            .map_err(|e| format!("Invalid STARTTLS SMTP host '{host}': {e}"))?,
    };

    transport_builder = transport_builder.port(if settings.smtp_port == 0 {
        587
    } else {
        settings.smtp_port
    });

    if !settings.username.trim().is_empty() {
        let pass = smtp_password.unwrap_or("").to_string();
        transport_builder = transport_builder.credentials(Credentials::new(
            settings.username.trim().to_string(),
            pass,
        ));
    }

    let mailer = transport_builder.build();
    mailer
        .send(&message)
        .map_err(|e| format!("Failed to send email via {host}: {e}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn filters_emails_by_status_and_selected_jobs() {
        let mut s = EmailSettings::default();
        s.enabled = true;
        s.smtp_host = "smtp.example.com".into();
        s.recipients = vec!["admin@example.com".into()];
        s.notify_on_success = false;
        s.notify_on_warning = true;
        s.notify_on_failed = true;
        s.job_filter_mode = "selected".into();
        s.selected_job_ids = vec!["job-a".into()];

        assert!(!should_send_email(&s, "job-a", &RunStatus::Success));
        assert!(should_send_email(&s, "job-a", &RunStatus::Failed));
        assert!(should_send_email(&s, "job-a", &RunStatus::Warning));
        assert!(!should_send_email(&s, "job-b", &RunStatus::Failed));

        s.job_filter_mode = "all".into();
        assert!(should_send_email(&s, "job-b", &RunStatus::Failed));
    }

    #[test]
    fn formats_backup_email_subject_and_body() {
        let log = RunLog {
            id: "r1".into(),
            job_id: "j1".into(),
            job_name: "Docs Backup".into(),
            snapshot_id: Some("s1".into()),
            status: RunStatus::Success,
            started_at: Utc::now(),
            finished_at: Some(Utc::now()),
            duration_ms: 2500,
            files_processed: 5,
            files_copied: 2,
            files_skipped: 3,
            files_deleted: 0,
            bytes_copied: 2048,
            message: "Backup complete.".into(),
            details: vec![],
        };
        let (subject, body) = build_backup_email_content(&log);
        assert_eq!(subject, "[Easy2Backup] [SUCCESS] Docs Backup");
        assert!(body.contains("2 copied, 3 skipped, 0 deleted"));
        assert!(body.contains("2.0 KB"));
    }
}
