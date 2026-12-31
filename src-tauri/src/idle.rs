//! Locks the app once nobody has used the PC for a while. Any keyboard or mouse use
//! counts, not just use of Easy2Backup.

use std::time::Duration;

/// How often the PC's last input time is checked.
pub const CHECK_EVERY: Duration = Duration::from_secs(2);

/// Works out when to lock from readings of a wrapping millisecond clock.
#[derive(Default)]
pub struct IdleWatch {
    last_input: Option<u32>,
    /// This idle stretch has already been handled, so unlocking isn't undone by it.
    handled: bool,
}

impl IdleWatch {
    /// True once per idle stretch of at least `limit`. `limit` is `None` while
    /// auto-lock is off.
    pub fn should_lock(&mut self, now: u32, last_input: u32, limit: Option<Duration>) -> bool {
        let long_enough = |idle: u32| limit.is_some_and(|l| u128::from(idle) >= l.as_millis());
        let already_handled = self.handled;

        // A PC that was asleep may only be checked after it is in use again, so an
        // idle stretch that has just ended counts too.
        if let Some(previous) = self.last_input.replace(last_input) {
            if previous != last_input {
                self.handled = false;
                if !already_handled && long_enough(elapsed(previous, last_input)) {
                    return true;
                }
            }
        }
        if !self.handled && long_enough(elapsed(last_input, now)) {
            self.handled = true;
            return true;
        }
        false
    }
}

/// Milliseconds between two readings. The clock restarts every 49.7 days, and Windows
/// can report an input slightly ahead of it.
fn elapsed(from: u32, to: u32) -> u32 {
    let ms = to.wrapping_sub(from);
    if ms > u32::MAX - 60_000 { 0 } else { ms }
}

/// The clock and the time of the last keyboard or mouse input, in milliseconds.
#[cfg(windows)]
pub fn read_clock() -> Option<(u32, u32)> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is valid for writes and carries its own size, as the call requires.
    let ok = unsafe { GetLastInputInfo(&mut info) } != 0;
    // SAFETY: takes no arguments and cannot fail.
    ok.then(|| (unsafe { GetTickCount() }, info.dwTime))
}

/// Auto-lock is only available on Windows, the one platform released so far.
#[cfg(not(windows))]
pub fn read_clock() -> Option<(u32, u32)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u32 = 60_000;
    const LIMIT: Option<Duration> = Some(Duration::from_secs(300));

    #[test]
    fn locks_once_after_the_limit_and_again_after_new_use() {
        let mut w = IdleWatch::default();
        assert!(!w.should_lock(1_000, 1_000, LIMIT));
        assert!(!w.should_lock(1_000 + 5 * MIN - 1, 1_000, LIMIT));
        assert!(w.should_lock(1_000 + 5 * MIN, 1_000, LIMIT));
        assert!(!w.should_lock(1_000 + 9 * MIN, 1_000, LIMIT));
        // Someone comes back and unlocks: the old idle stretch must not lock it again.
        let back = 1_000 + 10 * MIN;
        assert!(!w.should_lock(back + 5, back, LIMIT));
        assert!(w.should_lock(back + 5 * MIN, back, LIMIT));
    }

    #[test]
    fn regular_use_never_locks() {
        let mut w = IdleWatch::default();
        for i in 0..100 {
            let input = i * 4 * MIN;
            assert!(!w.should_lock(input + 3 * MIN, input, LIMIT));
        }
    }

    #[test]
    fn locks_when_the_pc_wakes_from_sleep_already_in_use() {
        let mut w = IdleWatch::default();
        assert!(!w.should_lock(2_000, 1_000, LIMIT));
        let woke = 1_000 + 480 * MIN;
        assert!(w.should_lock(woke + 500, woke, LIMIT));
        assert!(!w.should_lock(woke + 2_500, woke + 2_000, LIMIT));
    }

    #[test]
    fn stays_open_while_auto_lock_is_off() {
        let mut w = IdleWatch::default();
        assert!(!w.should_lock(500 * MIN, 0, None));
        assert!(!w.should_lock(501 * MIN, 500 * MIN, None));
    }

    #[test]
    fn survives_the_clock_restarting() {
        let mut w = IdleWatch::default();
        let input = u32::MAX - MIN;
        assert!(!w.should_lock(input.wrapping_add(2 * MIN), input, LIMIT));
        assert!(w.should_lock(input.wrapping_add(5 * MIN), input, LIMIT));
        // An input reported just ahead of the clock is not a long idle time.
        assert!(!IdleWatch::default().should_lock(1_000, 1_010, LIMIT));
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_windows_input_clock() {
        let (now, input) = read_clock().unwrap();
        assert!(elapsed(input, now) < u32::MAX / 2);
    }
}
