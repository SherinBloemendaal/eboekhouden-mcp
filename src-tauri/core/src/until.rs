//! Until when a yes is good, or a look at what is there, by two clocks: it is over as soon as either of them says so.
//!
//! The one of the machine can be set back while a yes is on its way, and what hangs on it alone is good for longer then. So the time that went by
//! is measured as well, by a clock nobody sets and that goes on while the machine sleeps. That one says nothing after a restart, and neither
//! does a yes: it is only in the memory of the program that made its statement.
//!
//! No `Instant`, of std or of tokio: on a Mac it stands still while the machine sleeps, so five minutes would last for hours. (`clocks.rs` of
//! gideon-app, and the same in mail-mcp and whatsapp-mcp.)

use std::time::Duration;

/// A moment by both clocks. It means something in this run of the program only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// In milliseconds since 1970.
    wall: u64,
    /// What went by since the machine started, with its sleep.
    gone: Duration,
}

impl Now {
    pub fn here() -> Self {
        Self {
            wall: crate::state::now_ms(),
            gone: since_the_start(),
        }
    }

    #[cfg(test)]
    pub fn at(wall_s: u64, gone_s: u64) -> Self {
        Self {
            wall: wall_s * 1000,
            gone: Duration::from_secs(gone_s),
        }
    }

    /// The end of what begins now.
    pub fn within(self, lasts: Duration) -> Until {
        let millis = u64::try_from(lasts.as_millis()).unwrap_or(u64::MAX);
        Until(Self {
            wall: self.wall.saturating_add(millis),
            gone: self.gone.saturating_add(lasts),
        })
    }

    /// The end of what began before this run of the program, in milliseconds since 1970: only the clock of the machine knows how long ago that
    /// was. What it says began later than now is over, for nobody can tell.
    pub fn of_before(self, began: u64, lasts: Duration) -> Until {
        let left = self
            .wall
            .checked_sub(began)
            .and_then(|age| lasts.checked_sub(Duration::from_millis(age)));
        self.within(left.unwrap_or_default())
    }

    /// The same in whole seconds of the clock of the machine, as a statement says it.
    pub fn until(self, lasts: Duration) -> Until {
        Until(Self {
            wall: (self.wall / 1000).saturating_add(lasts.as_secs()) * 1000,
            gone: self.gone.saturating_add(lasts),
        })
    }
}

/// The end of something that was begun in this run of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Until(Now);

impl Until {
    pub fn is_over(self, now: Now) -> bool {
        now.wall >= self.0.wall || now.gone >= self.0.gone
    }

    /// How long until then.
    pub fn left(self, now: Now) -> Duration {
        let by_wall = Duration::from_millis(self.0.wall.saturating_sub(now.wall));
        self.0.gone.saturating_sub(now.gone).min(by_wall)
    }

    /// By the clock of the machine, in seconds since 1970: what a statement says, and what the program that checks it goes by.
    pub fn stamp(self) -> u64 {
        self.0.wall / 1000
    }

    /// Of several, which ends first.
    pub fn order(self) -> (Duration, u64) {
        (self.0.gone, self.0.wall)
    }
}

#[cfg(unix)]
fn since_the_start() -> Duration {
    #[cfg(target_os = "macos")]
    const WITH_SLEEP: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
    #[cfg(not(target_os = "macos"))]
    const WITH_SLEEP: libc::clockid_t = libc::CLOCK_BOOTTIME;
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` lives as long as the call.
    let done = unsafe { libc::clock_gettime(WITH_SLEEP, &raw mut time) };
    // Every system this runs on has it. Without it nothing would ever be over by this clock.
    assert_eq!(done, 0, "the machine has no clock that counts its sleep");
    let nanos = u32::try_from(time.tv_nsec).unwrap_or_default();
    Duration::new(u64::try_from(time.tv_sec).unwrap_or_default(), nanos)
}

/// On Windows, where no yes is taken, the clock of std goes on through sleep.
#[cfg(not(unix))]
fn since_the_start() -> Duration {
    static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    BEGAN.get_or_init(std::time::Instant::now).elapsed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_over_when_either_clock_says_so() {
        let until = Now::at(1_000, 50).until(Duration::from_secs(300));
        assert_eq!(until.stamp(), 1_300);
        for (now, over, what) in [
            (Now::at(1_299, 349), false, "neither"),
            (Now::at(1_300, 350), true, "both"),
            (Now::at(4_600, 3_650), true, "an hour of sleep"),
            (Now::at(1_300, 51), true, "the clock was put forward"),
            (Now::at(10, 350), true, "it was put back"),
            (Now::at(10, 349), false, "it was put back just now"),
        ] {
            assert_eq!(until.is_over(now), over, "{what}");
        }
    }

    #[test]
    fn what_is_left_is_the_least_of_both() {
        let until = Now::at(1_000, 50).within(Duration::from_secs(10));
        for (now, left) in [
            (Now::at(1_004, 54), 6),
            (Now::at(1_001, 57), 3),
            (Now::at(900, 57), 3),
            (Now::at(1_008, 51), 2),
            (Now::at(1_000, 3_650), 0),
        ] {
            assert_eq!(until.left(now), Duration::from_secs(left), "{now:?}");
            assert_eq!(until.is_over(now), left == 0, "{now:?}");
        }
    }

    #[test]
    fn what_began_before_a_restart_has_what_is_left_of_it() {
        let now = Now::at(1_000, 50);
        let half_an_hour = Duration::from_secs(1_800);
        for (began, left) in [(1_000, 1_800), (400, 1_200), (1_001, 0), (0, 800)] {
            let until = now.of_before(began * 1000, half_an_hour);
            assert_eq!(until.left(now), Duration::from_secs(left), "{began}");
        }
        let old = Now::at(9_000, 50).of_before(1_000_000, half_an_hour);
        assert!(old.is_over(Now::at(9_000, 50)));
    }

    #[test]
    fn a_part_of_a_second_makes_it_no_longer() {
        let now = Now {
            wall: 1_999,
            gone: Duration::from_millis(500),
        };
        let until = now.until(Duration::from_secs(1));
        assert_eq!(until.stamp(), 2);
        assert!(!until.is_over(now) && until.is_over(Now { wall: 2_000, ..now }));
    }

    #[test]
    fn both_clocks_of_the_machine_go_on() {
        let first = Now::here();
        std::thread::sleep(Duration::from_millis(20));
        let next = Now::here();
        let went = next.gone - first.gone;
        assert!(went >= Duration::from_millis(15) && went < Duration::from_secs(10));
        assert!(next.wall > first.wall);
        // On Windows it counts from the first look at it.
        #[cfg(unix)]
        assert!(first.gone > Duration::ZERO);
    }
}
