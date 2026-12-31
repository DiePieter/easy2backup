use crate::models::{BackupJob, Schedule, ScheduleKind};
use chrono::{DateTime, Datelike, Duration, Local, Months, NaiveDate, NaiveTime, TimeZone, Utc};

pub fn parse_time_of_day(raw: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(raw.trim(), "%H:%M").ok()
}

/// The given day `months_ahead` months after `from`'s month, or that month's last day
/// if it is shorter.
fn day_in_month(from: NaiveDate, months_ahead: u32, day: u8) -> Option<NaiveDate> {
    let first = from.with_day(1)?.checked_add_months(Months::new(months_ahead))?;
    let last = first.checked_add_months(Months::new(1))?.pred_opt()?;
    first.with_day(u32::from(day).clamp(1, last.day()))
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
        ScheduleKind::Monthly => {
            let time = schedule
                .time_of_day
                .as_deref()
                .and_then(parse_time_of_day)
                .unwrap_or_else(|| NaiveTime::from_hms_opt(2, 0, 0).unwrap());
            let day = schedule.day_of_month.unwrap_or(1);
            let local_now = after.with_timezone(&Local);

            (0..=2)
                .filter_map(|ahead| day_in_month(local_now.date_naive(), ahead, day))
                .filter_map(|date| Local.from_local_datetime(&date.and_time(time)).earliest())
                .find(|dt| *dt > local_now)
                .map(|dt| dt.with_timezone(&Utc))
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
            day_of_month: None,
            run_on_missed: true,
        };
        let next = compute_next_run(&sched, now).unwrap();
        assert!((next - now).num_minutes() == 30);
    }

    #[test]
    fn monthly_schedule_uses_the_chosen_day_or_the_last_day() {
        let next = |day: Option<u8>, after: &str| {
            let sched = Schedule {
                kind: ScheduleKind::Monthly,
                interval_minutes: None,
                time_of_day: Some("18:30".into()),
                days_of_week: vec![],
                day_of_month: day,
                run_on_missed: true,
            };
            let after = chrono::NaiveDateTime::parse_from_str(after, "%Y-%m-%d %H:%M").unwrap();
            let after = Local.from_local_datetime(&after).unwrap().with_timezone(&Utc);
            compute_next_run(&sched, after)
                .unwrap()
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        };
        assert_eq!(next(Some(15), "2027-01-10 12:00"), "2027-01-15 18:30");
        assert_eq!(next(Some(15), "2027-01-15 18:29"), "2027-01-15 18:30");
        assert_eq!(next(Some(15), "2027-01-15 18:30"), "2027-02-15 18:30");
        assert_eq!(next(Some(1), "2026-12-31 12:00"), "2027-01-01 18:30");
        // Short months fall back to their last day, then return to the chosen day.
        assert_eq!(next(Some(31), "2027-01-31 19:00"), "2027-02-28 18:30");
        assert_eq!(next(Some(31), "2027-02-28 19:00"), "2027-03-31 18:30");
        assert_eq!(next(Some(30), "2028-02-01 00:00"), "2028-02-29 18:30");
        // Missing or invalid days still give a sensible date.
        assert_eq!(next(None, "2027-01-10 12:00"), "2027-02-01 18:30");
        assert_eq!(next(Some(0), "2027-01-10 12:00"), "2027-02-01 18:30");
        assert_eq!(next(Some(99), "2027-04-10 12:00"), "2027-04-30 18:30");
    }

    #[test]
    fn schedules_saved_before_monthly_existed_still_load() {
        let old = r#"{"kind":"weekly","intervalMinutes":null,"timeOfDay":"16:00","daysOfWeek":[1],"runOnMissed":true}"#;
        let sched: Schedule = serde_json::from_str(old).unwrap();
        assert_eq!((sched.kind, sched.day_of_month), (ScheduleKind::Weekly, None));
    }
}
