//! Whether the clock of the computer can be believed when something is thrown away for good by its age.
//!
//! What is asked in here is only for the contents that EB MCP forgets (approvals.rs, reqlog.rs). A clock that runs ahead, by a fault
//! or by a hand, would make everything old at once. So a time is believed when it goes on from the last one that was,
//! and a jump has to prove itself: the program has to see the clock go on from there for a week, on several days. In that week
//! nothing is thrown away. A computer that was off for a month jumps as well, and is a week late with it.
//!
//! The first time there is nothing to go on from. That week is also the one in which the owner reads what is going to happen
//! (`starts_at`), before the first of it is gone.
//!
//! What it does not see: a wrong clock that stays wrong for that week. By then no sign-in at e-Boekhouden works any more, since
//! its certificate is not valid at such a time.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::logstore;

pub const DAY: u64 = 24 * 60 * 60 * 1000;

/// Before this no clock is right: it is when this was written (24 December 2026).
const EARLIEST: u64 = 1_798_070_400_000;

/// How far the clock can go on in one step and be believed at once: a weekend, a long one. So a jump throws away at most what
/// would have gone within a week.
const STEP: u64 = 7 * DAY;

/// How long a clock that jumped has to go on from there.
const PROOF: u64 = 7 * DAY;

/// How much of that one step can prove. Another jump proves no more than this.
const ONE_STEP: u64 = 2 * DAY;

/// How far it may go back without being another clock: a correction, not a jump.
const BACK: u64 = DAY;

/// Before this there was no EB MCP (1 January 2026).
const BORN: u64 = 1_767_225_600_000;

/// Whether `at` was written by a clock that was wrong, seen from `now`: it did not come yet, or there was no EB MCP then.
pub fn is_no_date(at: u64, now: u64) -> bool {
    at > now + BACK || at < BORN
}

const FORMAT: u32 = 1;

/// What is known of the clock, and what is kept of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Seen {
    format: u32,
    /// The last time that was believed. `None` before the first.
    believed: Option<u64>,
    /// The last time that was seen, while it still has to prove itself.
    last: Option<u64>,
    /// How much of `PROOF` it went on.
    proved: u64,
}

impl Seen {
    /// Takes in what the clock says now. The time when it can be believed.
    fn see(&mut self, now: u64) -> Option<u64> {
        if now < EARLIEST {
            return None;
        }
        if let Some(believed) = self.believed
            && (believed.saturating_sub(BACK)..=believed + STEP).contains(&now)
        {
            self.believe(now);
            return Some(now);
        }
        match self.last {
            Some(last) if now + BACK >= last => {
                self.proved += now.saturating_sub(last).min(ONE_STEP);
                self.last = Some(last.max(now));
            }
            _ => {
                self.proved = 0;
                self.last = Some(now);
            }
        }
        if self.proved < PROOF {
            return None;
        }
        self.believe(now);
        Some(now)
    }

    fn believe(&mut self, now: u64) {
        *self = Self {
            format: FORMAT,
            believed: Some(now),
            last: None,
            proved: 0,
        };
    }
}

/// The clock, with what is kept of it in the data folder.
#[derive(Default)]
pub struct Clock {
    file: OnceLock<PathBuf>,
    seen: Mutex<Seen>,
    /// When `seen` was written last, by the clock itself.
    written: Mutex<u64>,
}

/// Where it is kept. Development builds have their own, as they have their own history.
pub fn file(dir: &Path) -> PathBuf {
    dir.join(if cfg!(debug_assertions) {
        "dev-clock.json"
    } else {
        "clock.json"
    })
}

impl Clock {
    /// Reads what was kept. Without it, or when it cannot be read, the clock proves itself from the start.
    pub fn open(&self, dir: &Path) {
        let file = file(dir);
        let seen: Option<Seen> = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .filter(|seen: &Seen| seen.format == FORMAT);
        if let Some(seen) = seen {
            *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = seen;
        }
        let _ = self.file.set(file);
    }

    /// The time, when it can be believed.
    pub fn see(&self, now: u64) -> Option<u64> {
        /// How often it is written while nothing special happens.
        const EVERY: u64 = 60 * 60 * 1000;
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let time = seen.see(now);
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        // The first time this program looks, and a jump, since that is further than this.
        if now.abs_diff(*written) >= EVERY
            && now >= EARLIEST
            && let Some(file) = self.file.get()
        {
            seen.format = FORMAT;
            match serde_json::to_vec(&*seen).map(|text| logstore::write_private(file, &text)) {
                Ok(Ok(())) => *written = now,
                other => log::warn!("the clock is not kept: {other:?}"),
            }
        }
        time
    }

    /// From when on things are thrown away for the first time, when that did not begin yet: at the earliest, since the program
    /// has to run on several days until then.
    pub fn starts_at(&self) -> Option<u64> {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        match (seen.believed, seen.last) {
            (None, Some(last)) => Some(last + PROOF.saturating_sub(seen.proved)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = EARLIEST + 10 * DAY;

    /// Sees the clock every hour from `from` for as many days, and says at which hour it was believed first.
    fn run(seen: &mut Seen, from: u64, days: u64) -> Option<u64> {
        (0..days * 24)
            .map(|hour| from + hour * DAY / 24)
            .find(|now| seen.see(*now).is_some())
    }

    #[test]
    fn the_first_week_nothing_is_believed() {
        let mut seen = Seen::default();
        assert_eq!(run(&mut seen, START, 7), None);
        assert_eq!(seen.see(START + 7 * DAY), Some(START + 7 * DAY));
        // From there on every time that goes on, for months.
        for day in 8..200 {
            assert!(seen.see(START + day * DAY).is_some());
        }
        // A weekend, and a clock that is put right by a few minutes.
        assert!(seen.see(START + 203 * DAY).is_some());
        assert!(seen.see(START + 203 * DAY - 600_000).is_some());
    }

    #[test]
    fn a_jump_has_to_prove_itself() {
        let mut seen = Seen::default();
        seen.believe(START);
        let ahead = START + 3650 * DAY;
        assert_eq!(seen.see(ahead), None);
        assert_eq!(run(&mut seen, ahead, 6), None);
        // Put right again: as if nothing happened, and the next jump begins anew.
        let right = START + 6 * DAY;
        assert_eq!(seen.see(right), Some(right));
        assert_eq!(run(&mut seen, ahead, 7), None);
        // One that goes on for a week is the time.
        assert_eq!(seen.see(ahead + 7 * DAY), Some(ahead + 7 * DAY));

        // Jump upon jump proves nothing, also not in the first week.
        for start in [None, Some(START)] {
            let mut seen = Seen::default();
            if let Some(start) = start {
                seen.believe(start);
            }
            for jump in 1..=3 {
                assert_eq!(seen.see(START + jump * 400 * DAY), None, "{jump}");
            }
        }
        // A jump in the first week that is put right does not keep it from beginning.
        let mut seen = Seen::default();
        seen.see(START);
        seen.see(START + 4000 * DAY);
        assert_eq!(run(&mut seen, START + DAY, 7), None);
        assert!(seen.see(START + 8 * DAY).is_some());
        // Back and forth neither.
        let mut seen = Seen::default();
        seen.believe(START);
        for _ in 0..50 {
            assert_eq!(seen.see(START + 400 * DAY), None);
            assert_eq!(seen.see(START + 100 * DAY), None);
        }
    }

    #[test]
    fn a_clock_from_before_this_program_is_wrong() {
        let mut seen = Seen::default();
        assert_eq!(run(&mut seen, 0, 30), None);
        assert_eq!(seen, Seen::default());
        seen.believe(START);
        assert_eq!(run(&mut seen, EARLIEST - 100 * DAY, 30), None);
        assert_eq!(seen.see(START + DAY), Some(START + DAY));
        // Back to a time that can be, and staying there: that one has to prove itself as well.
        seen.believe(START + 100 * DAY);
        assert_eq!(run(&mut seen, START, 7), None);
        assert!(seen.see(START + 7 * DAY).is_some());
    }

    /// The program is opened now and then: a day in a month is enough to get there.
    #[test]
    fn a_computer_that_is_off_a_lot_gets_there() {
        let mut seen = Seen::default();
        seen.believe(START);
        let opened: Vec<bool> = (1..=8)
            .map(|n| seen.see(START + n * 30 * DAY).is_some())
            .collect();
        assert_eq!(
            opened,
            [false, false, false, false, true, false, false, false]
        );
    }

    #[test]
    fn it_is_kept_over_a_restart() {
        let dir = std::env::temp_dir().join(format!("ebmcp-clock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let opened = || {
            let clock = Clock::default();
            clock.open(&dir);
            clock
        };
        assert_eq!(opened().starts_at(), None, "nothing seen yet");
        // A new program for each day.
        for day in 0..7 {
            let clock = opened();
            assert_eq!(clock.see(START + day * DAY), None, "{day}");
            assert_eq!(clock.starts_at(), Some(START + 7 * DAY), "{day}");
        }
        let clock = opened();
        assert!(clock.see(START + 7 * DAY).is_some());
        assert_eq!(clock.starts_at(), None, "it began");
        // The jump itself is kept, so a restart is no way round it, and it is no beginning.
        assert_eq!(opened().see(START + 900 * DAY), None);
        let clock = opened();
        assert_eq!(clock.see(START + 900 * DAY + 60_000), None);
        assert_eq!(clock.starts_at(), None);
        // Not every minute.
        let written = || std::fs::metadata(file(&dir)).unwrap().modified().unwrap();
        let before = written();
        for minute in 2..50 {
            clock.see(START + 900 * DAY + minute * 60_000);
        }
        assert_eq!(written(), before);
        std::fs::write(file(&dir), b"{").unwrap();
        assert_eq!(
            opened().see(START + 7 * DAY),
            None,
            "damaged: from the start"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
