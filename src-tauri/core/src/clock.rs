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
//! What the clock says is held against how long the program really ran, which no change of the clock touches. A step that does not
//! follow from that is a jump, or a computer that slept or was off: the two look the same from here. So one is taken only after
//! the program ran for half an hour since the last one (`REST`), and many jumps at once prove nothing.
//!
//! What it does not see: a clock that is wrong and goes on for that week, also in jumps with half an hour between them. By then no
//! sign-in at e-Boekhouden works any more, since its certificate is not valid at such a time. And a change that was decided while
//! the clock was behind, with a date that can be (`is_no_date`).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::logstore;

pub const DAY: u64 = 24 * 60 * 60 * 1000;

/// Before this no clock is right: it is when this was written (24 December 2026).
const EARLIEST: u64 = 1_798_070_400_000;

/// How far the clock can go on in one step and be believed at once: a weekend, a long one. So a jump throws away at most what
/// would have gone within a week.
pub const STEP: u64 = 7 * DAY;

/// How long a clock that jumped has to go on from there.
const PROOF: u64 = 7 * DAY;

/// How much of that one step can prove. Another jump proves no more than this.
const ONE_STEP: u64 = 2 * DAY;

/// How long the program has to run between two steps that do not follow from how long it ran.
const REST: u64 = 30 * MINUTE;

/// How much more the clock may go on than the program ran, and still go on by itself.
const SLACK: u64 = 10 * MINUTE;

const MINUTE: u64 = 60_000;

/// No time is past this, and no sum with one comes near its end.
const MOST: u64 = 1 << 48;

/// How far it may go back without being another clock: a correction, not a jump.
pub const BACK: u64 = DAY;

/// Before this there was no EB MCP (1 January 2026).
const BORN: u64 = 1_767_225_600_000;

/// Whether `at` can only be from a clock that was wrong, seen from `now`: it did not come yet, or there was no EB MCP then. A clock
/// that was behind and still in a time with EB MCP writes a date that can be, and that one counts.
pub fn is_no_date(at: u64, now: u64) -> bool {
    at > now.saturating_add(BACK) || at < BORN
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
    /// How long the program ran since `believed` or `last` was set.
    since: u64,
    /// How long it ran since the last step that did not follow from that, up to `REST`.
    rested: u64,
}

impl Seen {
    /// Takes in what the clock says now, `ran` after the look before. The time when it can be believed.
    fn see(&mut self, now: u64, ran: u64) -> Option<u64> {
        self.since = self.since.saturating_add(ran);
        self.rested = self.rested.saturating_add(ran).min(REST);
        if !(EARLIEST..MOST).contains(&now) {
            return None;
        }
        if let Some(believed) = self.believed
            && (believed.saturating_sub(BACK)..=believed.saturating_add(STEP)).contains(&now)
        {
            if !self.goes_on(believed, now) {
                return None;
            }
            self.believe(now);
            return Some(now);
        }
        match self.last {
            Some(last) if now + BACK >= last => {
                if !self.goes_on(last, now) {
                    return None;
                }
                let step = now.saturating_sub(last).min(ONE_STEP);
                self.proved = self.proved.saturating_add(step);
                self.last = Some(last.max(now));
            }
            _ => {
                self.proved = 0;
                self.last = Some(now);
            }
        }
        self.since = 0;
        if self.proved < PROOF {
            return None;
        }
        self.believe(now);
        Some(now)
    }

    /// Whether the step to `now` follows from how long the program ran, or may be taken all the same.
    fn goes_on(&mut self, from: u64, now: u64) -> bool {
        if now.saturating_sub(from) <= self.since.saturating_add(SLACK) {
            return true;
        }
        if self.rested < REST {
            return false;
        }
        self.rested = 0;
        true
    }

    fn believe(&mut self, now: u64) {
        *self = Self {
            format: FORMAT,
            believed: Some(now),
            rested: self.rested,
            ..Self::default()
        };
    }

    /// Whether it can be what this program wrote.
    fn can_be(&self) -> bool {
        self.format == FORMAT
            && [self.believed, self.last]
                .into_iter()
                .flatten()
                .all(|at| (EARLIEST..MOST).contains(&at))
            && self.proved < PROOF
    }
}

/// The clock, with what is kept of it in the data folder.
#[derive(Default)]
pub struct Clock {
    file: OnceLock<PathBuf>,
    seen: Mutex<Seen>,
    /// When this program looked last, by a clock nobody can set. On some systems it stands still while the computer sleeps.
    looked: Mutex<Option<std::time::Instant>>,
    /// How much longer a test says that the program ran since then.
    #[cfg(test)]
    pub ran: std::sync::atomic::AtomicU64,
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
    #[cfg(all(test, unix))]
    pub fn believe(&self, now: u64) {
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .believe(now);
    }

    /// Reads what was kept. Without it, or when it cannot be read, the clock proves itself from the start.
    pub fn open(&self, dir: &Path) {
        let file = file(dir);
        let seen: Option<Seen> = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .filter(Seen::can_be);
        if let Some(seen) = seen {
            *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = seen;
        }
        let _ = self.file.set(file);
    }

    /// The time, when it can be believed.
    pub fn see(&self, now: u64) -> Option<u64> {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let ran = self
            .looked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(std::time::Instant::now())
            .map_or(0, |at| at.elapsed().as_millis() as u64);
        #[cfg(test)]
        let ran = ran + self.ran.swap(0, std::sync::atomic::Ordering::SeqCst);
        let before = seen.rested;
        let time = seen.see(now, ran);
        // How often it is written while nothing special happens. A program that is open for a few minutes each day gets to its
        // half hour as well.
        let every = if before < REST { 1 } else { 60 } * MINUTE;
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        // The first time this program looks, and a jump, since that is further than this.
        if now.abs_diff(*written) >= every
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
            (None, Some(last)) => Some(last.saturating_add(PROOF.saturating_sub(seen.proved))),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = EARLIEST + 10 * DAY;
    const HOUR: u64 = DAY / 24;

    /// Sees the clock every hour from `from` for as many days while the program runs, and says at which hour it was believed first.
    fn run(seen: &mut Seen, from: u64, days: u64) -> Option<u64> {
        (0..days * 24)
            .map(|hour| from + hour * HOUR)
            .find(|now| seen.see(*now, HOUR).is_some())
    }

    fn believing(at: u64) -> Seen {
        let mut seen = Seen::default();
        seen.believe(at);
        seen
    }

    #[test]
    fn the_first_week_nothing_is_believed() {
        let mut seen = Seen::default();
        assert_eq!(run(&mut seen, START, 7), None);
        assert_eq!(seen.see(START + 7 * DAY, HOUR), Some(START + 7 * DAY));
        // From there on every time that goes on, for months, also of a computer that is on for an hour a day.
        for day in 8..200 {
            assert!(seen.see(START + day * DAY, HOUR).is_some());
        }
        // A weekend, and a clock that is put right by a few minutes.
        assert!(seen.see(START + 203 * DAY, HOUR).is_some());
        assert!(seen.see(START + 203 * DAY - 600_000, 1).is_some());
    }

    #[test]
    fn a_jump_has_to_prove_itself() {
        let mut seen = believing(START);
        let ahead = START + 3650 * DAY;
        assert_eq!(seen.see(ahead, 1), None);
        assert_eq!(run(&mut seen, ahead, 6), None);
        // Put right again: as if nothing happened, and the next jump begins anew.
        let right = START + 6 * DAY;
        assert_eq!(seen.see(right, HOUR), Some(right));
        assert_eq!(run(&mut seen, ahead, 7), None);
        // One that goes on for a week is the time.
        assert_eq!(seen.see(ahead + 7 * DAY, HOUR), Some(ahead + 7 * DAY));

        // A jump in the first week that is put right does not keep it from beginning, taken or not.
        for ran in [1, HOUR] {
            let mut seen = Seen::default();
            seen.see(START, 1);
            assert_eq!(seen.see(START + 4000 * DAY, ran), None);
            assert_eq!(run(&mut seen, START + DAY, 6), None);
            assert!(seen.see(START + 8 * DAY, HOUR).is_some());
        }
        // Back and forth proves nothing.
        let mut seen = believing(START);
        for _ in 0..50 {
            assert_eq!(seen.see(START + 400 * DAY, HOUR), None);
            assert_eq!(seen.see(START + 100 * DAY, HOUR), None);
        }
    }

    /// Many jumps, one right after the other: the program did not run in between, so they are not days.
    #[test]
    fn jumps_in_a_row_are_no_days() {
        for step in [7, 2, 1, 400] {
            for mut seen in [Seen::default(), believing(START)] {
                // It ran for long before that, so the first one could be a computer that slept.
                seen.see(START, DAY);
                let taken = (1..=100)
                    .filter(|jump| seen.see(START + jump * step * DAY, 60_000 / 100).is_some())
                    .count();
                assert!(taken <= 1, "{step}: {taken}");
                assert!(seen.believed.is_none_or(|at| at <= START + STEP), "{step}");
                assert!(seen.proved <= ONE_STEP, "{step}");
            }
        }
        // A program that looks every minute rests as well: a night of sleep is taken at once, each day.
        let mut seen = believing(START);
        let mut now = START;
        for day in 0..5 {
            for _ in 0..40 {
                now += MINUTE;
                assert!(seen.see(now, MINUTE).is_some());
            }
            now += DAY - 40 * MINUTE;
            assert!(seen.see(now, MINUTE).is_some(), "{day}");
        }
        // A step that is not taken yet is after half an hour, and nothing of it is lost.
        let mut seen = believing(START);
        assert_eq!(seen.see(START + 3 * DAY, MINUTE), None);
        assert_eq!(seen.see(START + 3 * DAY + 28 * MINUTE, 28 * MINUTE), None);
        let now = START + 3 * DAY + 29 * MINUTE;
        assert_eq!(seen.see(now, MINUTE), Some(now));
    }

    #[test]
    fn a_clock_from_before_this_program_is_wrong() {
        let mut seen = Seen::default();
        assert_eq!(run(&mut seen, 0, 30), None);
        assert_eq!((seen.believed, seen.last), (None, None));
        let mut seen = believing(START);
        assert_eq!(run(&mut seen, EARLIEST - 100 * DAY, 30), None);
        assert_eq!(seen.see(START + DAY, HOUR), Some(START + DAY));
        // Back to a time that can be, and staying there: that one has to prove itself as well.
        let mut seen = believing(START + 100 * DAY);
        assert_eq!(run(&mut seen, START, 7), None);
        assert!(seen.see(START + 7 * DAY, HOUR).is_some());
    }

    /// The program is opened now and then: an hour in a month is enough to get there.
    #[test]
    fn a_computer_that_is_off_a_lot_gets_there() {
        let mut seen = believing(START);
        let opened: Vec<bool> = (1..=8)
            .map(|n| seen.see(START + n * 30 * DAY, HOUR).is_some())
            .collect();
        assert_eq!(
            opened,
            [false, false, false, false, true, false, false, false]
        );
    }

    /// It counts itself how long it ran, and not only what a test says.
    #[test]
    fn it_counts_how_long_it_ran() {
        let clock = Clock::default();
        *clock.seen.lock().unwrap() = believing(START);
        assert_eq!(clock.see(START + DAY), None);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(clock.see(START + DAY), None);
        let seen = clock.seen.lock().unwrap();
        assert!(seen.since >= 20 && seen.rested >= 20, "{seen:?}");
    }

    /// A few minutes a day add up to that half hour, over all the restarts: it gets there late, and not never.
    #[test]
    fn a_program_that_is_open_for_minutes_gets_there() {
        let dir = std::env::temp_dir().join(format!("ebmcp-clock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let believed = (0..60).find(|day| {
            let clock = Clock::default();
            clock.open(&dir);
            (0..=3).any(|minute: u64| {
                let ran = minute.min(1) * MINUTE;
                clock.ran.store(ran, std::sync::atomic::Ordering::SeqCst);
                clock.see(START + day * DAY + minute * MINUTE).is_some()
            })
        });
        assert!(believed.is_some_and(|day| day >= 7), "{believed:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// No number makes it fail, whoever wrote it, and what this program cannot have written counts for nothing.
    #[test]
    fn impossible_numbers_count_for_nothing() {
        let numbers = [
            0,
            1,
            EARLIEST,
            START,
            MOST - 1,
            MOST,
            u64::MAX - 1,
            u64::MAX,
        ];
        for believed in numbers.map(Some).into_iter().chain([None]) {
            for last in numbers.map(Some).into_iter().chain([None]) {
                for other in [0, u64::MAX] {
                    for now in numbers {
                        let mut seen = Seen {
                            format: FORMAT,
                            believed,
                            last,
                            proved: other,
                            since: other,
                            rested: other,
                        };
                        seen.see(now, other);
                        is_no_date(other, now);
                    }
                }
            }
        }
        let dir = std::env::temp_dir().join(format!("ebmcp-clock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for (key, value) in [
            ("believed", u64::MAX),
            ("believed", 1),
            ("last", u64::MAX - DAY),
            ("proved", u64::MAX),
        ] {
            let mut kept =
                serde_json::json!({"format": 1, "believed": START, "last": null, "proved": 0});
            kept[key] = value.into();
            std::fs::write(file(&dir), kept.to_string()).unwrap();
            let clock = Clock::default();
            clock.open(&dir);
            assert_eq!(clock.see(START), None, "{key}: from the start");
            assert_eq!(clock.starts_at(), Some(START + 7 * DAY), "{key}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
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
        // As if the program ran that long since its last look.
        let after = |clock: &Clock, ran: u64, now: u64| {
            clock.ran.store(ran, std::sync::atomic::Ordering::SeqCst);
            clock.see(now)
        };
        assert_eq!(opened().starts_at(), None, "nothing seen yet");
        // A new program for each day, that runs for a little over half an hour.
        for day in 0..7 {
            let clock = opened();
            let now = START + day * DAY;
            for (minutes, ran) in [(0, 0), (15, 15), (31, 16)] {
                assert_eq!(
                    after(&clock, ran * MINUTE, now + minutes * MINUTE),
                    None,
                    "{day}"
                );
            }
            let at = clock.starts_at().unwrap();
            assert!(
                (START + 7 * DAY..=START + 7 * DAY + HOUR).contains(&at),
                "{day}: {at}"
            );
        }
        let clock = opened();
        let now = START + 7 * DAY + HOUR;
        assert!(clock.see(now).is_some());
        assert_eq!(clock.starts_at(), None, "it began");
        assert_eq!(
            opened().see(now + DAY),
            None,
            "half an hour first, over a restart as well"
        );
        // The jump itself is kept, so a restart is no way round it, and it is no beginning.
        assert_eq!(opened().see(START + 900 * DAY), None);
        let clock = opened();
        assert_eq!(after(&clock, HOUR, START + 900 * DAY + HOUR), None);
        assert_eq!(clock.starts_at(), None);
        // Not every minute.
        let written = || std::fs::metadata(file(&dir)).unwrap().modified().unwrap();
        let before = written();
        for minute in 1..50 {
            after(&clock, MINUTE, START + 900 * DAY + HOUR + minute * MINUTE);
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
