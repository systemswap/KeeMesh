//! A clock that goes on in standby.

use std::time::Duration;

/// A point in time, for periods such as the time without activity.
///
/// [`std::time::Instant`] stands still while the computer sleeps, and the
/// time of day can be changed. A computer that was closed for a night would
/// wake up unlocked with one of them. This clock runs on and never goes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(Duration);

impl Moment {
    /// The current time.
    #[must_use]
    pub fn now() -> Self {
        Self(since_start())
    }

    /// The time at this distance from the start of the clock. For tests.
    #[must_use]
    pub const fn from_start(distance: Duration) -> Self {
        Self(distance)
    }

    /// How much time has passed since `earlier`, or nothing if that is in the
    /// future.
    #[must_use]
    pub fn since(self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

/// The time since the start of the computer, with standby.
#[cfg(target_os = "linux")]
fn since_start() -> Duration {
    use rustix::time::{ClockId, clock_gettime};
    Duration::try_from(clock_gettime(ClockId::Boottime)).unwrap_or_default()
}

#[cfg(windows)]
fn since_start() -> Duration {
    crate::windows::since_start()
}

/// The time since the first call. Standby does not count everywhere.
#[cfg(not(any(target_os = "linux", windows)))]
fn since_start() -> Duration {
    use std::{sync::OnceLock, time::Instant};
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The clock of Windows goes on in steps of this length.
    const STEP: Duration = Duration::from_millis(if cfg!(windows) { 16 } else { 0 });

    #[test]
    fn the_clock_goes_on() {
        let first = Moment::now();
        std::thread::sleep(Duration::from_millis(40));
        let second = Moment::now();
        assert!(second.since(first) + STEP >= Duration::from_millis(40));
        assert_eq!(first.since(second), Duration::ZERO);
    }

    /// The clock of the kernel that counts standby is the one that
    /// `/proc/uptime` shows. On a computer that has never slept all clocks
    /// agree, so the test runs itself again in a namespace whose computer has
    /// slept for days.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_clock_counts_standby() {
        use std::{env, process::Command};

        const INSIDE: &str = "KEEMESH_TEST_STANDBY";
        if env::var_os(INSIDE).is_none() {
            let unshare = || {
                let mut command = Command::new("unshare");
                command.args(["--user", "--map-root-user", "--fork"]);
                command.args(["--time", "--boottime", "1000000"]);
                command
            };
            let is_possible = unshare().arg("true").output();
            if !is_possible.is_ok_and(|output| output.status.success()) {
                let reason = "a user without rights cannot set a clock of their own here";
                return crate::testing::skip("unshare", reason);
            }
            let output = unshare()
                .arg(env::current_exe().unwrap())
                .args(["--exact", "moment::tests::the_clock_counts_standby"])
                .env(INSIDE, "1")
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && text.contains("1 passed"),
                "{text}"
            );
            return;
        }

        let before = Moment::now();
        assert!(before.0 >= Duration::from_secs(1_000_000));
        let uptime = std::fs::read_to_string("/proc/uptime").unwrap();
        let uptime: f64 = uptime.split(' ').next().unwrap().parse().unwrap();
        let difference = uptime - before.0.as_secs_f64();
        assert!((-0.1..60.0).contains(&difference), "{difference}");
    }
}
