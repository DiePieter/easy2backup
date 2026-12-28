use crate::models::{BackupJob, Schedule, ScheduleKind};
use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, TimeZone, Utc};

pub fn parse_time_of_day(raw: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(raw.trim(), "%H:%M").ok()
}

/// Computes the next scheduled UTC timestamp strictly after `after`.
pub fn compute_next_run(schedule: &Schedule, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
    match schedule.kind {
        ScheduleKind::Manual => None,
        ScheduleKind::Interval => {
            let mins = schedule.interval_minutes.unwrap_or(60).max(1);
            Some(after + Duration::minutes(mins as i64))
        }
        ScheduleKind::Daily => {
            let time = schedule
                .time_of_day
                .as_deref()
                .and_then(parse_time_of_day)
                .unwrap_or_else(|| NaiveTime::from_hms_opt(2, 0, 0).unwrap());

            let local_now = after.with_timezone(&Local);
            let today = local_now.date_naive();
            let candidate = today.and_time(time);
            let next_local = if let Some(dt) = Local.from_local_datetime(&candidate).earliest() {
                if dt > local_now {
                    dt
                } else {
                    let tomorrow = today + Duration::days(1);
                    Local
                        .from_local_datetime(&tomorrow.and_time(time))
                        .earliest()?
                }
            } else {
                let tomorrow = today + Duration::days(1);
                Local
                    .from_local_datetime(&tomorrow.and_time(time))
                    .earliest()?
            };

            Some(next_local.with_timezone(&Utc))
        }
        ScheduleKind::Weekly => {
            let time = schedule
                .time_of_day
                .as_deref()
                .and_then(parse_time_of_day)
                .unwrap_or_else(|| NaiveTime::from_hms_opt(2, 0, 0).unwrap());
            let days: Vec<u8> = if schedule.days_of_week.is_empty() {
                vec![1] // Default Monday
            } else {
                schedule.days_of_week.clone()
            };

            let local_now = after.with_timezone(&Local);
            let today = local_now.date_naive();

            for offset in 0..=7 {
                let date = today + Duration::days(offset);
                let weekday = date.weekday().num_days_from_sunday() as u8;
                if !days.contains(&weekday) {
                    continue;
                }
                if let Some(dt) = Local.from_local_datetime(&date.and_time(time)).earliest() {
                    if dt > local_now {
                        return Some(dt.with_timezone(&Utc));
                    }
                }
            }
            None
        }
    }
}

/// Returns true if a job is due to execute now (including missed schedule catch-up).
pub fn is_job_due(job: &BackupJob, now: DateTime<Utc>, allow_missed: bool) -> bool {
    if !job.enabled || job.schedule.kind == ScheduleKind::Manual {
        return false;
    }

    match job.next_run_at {
        Some(next) if next <= now => {
            let late_by = now - next;
            // Within 2 minutes is a normal tick; older than that counts as a missed schedule
            if late_by <= Duration::minutes(2) {
                true
            } else {
                allow_missed && job.schedule.run_on_missed
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_schedule_advances() {
        let now = Utc::now();
        let sched = Schedule {
            kind: ScheduleKind::Interval,
            interval_minutes: Some(30),
            time_of_day: None,
            days_of_week: vec![],
            run_on_missed: true,
        };
        let next = compute_next_run(&sched, now).unwrap();
        assert!((next - now).num_minutes() == 30);
    }
}
