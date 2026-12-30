//! What came of the yeses the owner gave in Gideon, each for a week: when the answer to one got lost, Gideon asks after it by its ticket
//! (`last_tries` in `contract/yes`). A file in the data folder, written before anything leaves on that yes.
//!
//! It says how the yes ended. What became of a booking itself stands in the history, and a try that has no end when the program starts is
//! told from there (`Tries::open`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::approvals::{Approvals, Status};
use crate::clock::{BACK, DAY, STEP};
use crate::state::now_ms;
use crate::yes::{CHANGED, Came, Ended, stamp};

/// How long a try is kept, in seconds: the 7 days in which Gideon can ask after it, and what the clock may go on or back in one step and be
/// believed at once. Without that a clock that jumped six days would throw away what is a day old, and Gideon would tell that nothing came of it.
const KEPT: u64 = (7 * DAY + STEP + BACK) / 1000;

/// From how many of one action on those that did nothing go before their time, so that they do not fill the disk.
const MOST: usize = 50;

const FILE: &str = "yeses.json";

/// The name of one that could not be read, with the second from which its days count.
const DAMAGED: &str = "yeses.json.damaged-";

/// The same as long as its days do not count: they do from the first time Gideon asks while the clock can be believed (clock.rs).
const NOT_YET: &str = "new-";

/// One yes that was good, and what came of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Try {
    pub ticket: String,
    pub action: String,
    /// What the owner calls the device he said it on.
    pub device: String,
    /// When it began, in seconds since 1970.
    pub at: u64,
    /// From when its days count, in the same seconds: itself when the clock could be believed then (clock.rs), else the first yes at which it can. `at` can be from a clock that was
    /// days behind, and then it would go at the first yes after that clock is right.
    #[serde(default)]
    pub since: Option<u64>,
    /// The proposals it was for.
    #[serde(default)]
    pub ids: Vec<u64>,
    /// The version of each that was said yes to, in the same order. Not there in one of before 0.19.0.
    #[serde(default)]
    pub versions: Vec<u64>,
    /// `None` while it goes on.
    pub ended: Option<How>,
}

/// How a yes ended, with each of its parts where it is for several.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct How {
    pub outcome: Whole,
    pub why: Option<String>,
    pub parts: Option<Vec<Part>>,
}

/// The outcome of a yes. `Partly` stands over parts only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Whole {
    Done,
    NotDone,
    NotKnown,
    Partly,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub outcome: Came,
    pub why: Option<String>,
}

impl How {
    pub fn one(ended: Ended) -> Self {
        Self {
            outcome: match ended.outcome {
                Came::Done => Whole::Done,
                Came::NotDone => Whole::NotDone,
                Came::NotKnown => Whole::NotKnown,
            },
            why: ended.why.map(str::to_owned),
            parts: None,
        }
    }

    /// Of a yes for each of several: one that is not known makes the whole so, all alike makes that, and else it is partly.
    pub fn of(parts: Vec<Part>) -> Self {
        let any = |came| parts.iter().any(|part| part.outcome == came);
        let outcome = match (any(Came::NotKnown), any(Came::Done), any(Came::NotDone)) {
            (true, ..) => Whole::NotKnown,
            (_, true, false) => Whole::Done,
            (_, true, true) => Whole::Partly,
            _ => Whole::NotDone,
        };
        Self {
            outcome,
            why: None,
            parts: Some(parts),
        }
    }

    pub fn body(&self) -> Value {
        json!({"outcome": self.outcome, "why": self.why, "parts": self.parts})
    }
}

impl Part {
    pub fn new(id: u64, ended: Ended) -> Self {
        Self {
            id: id.to_string(),
            outcome: ended.outcome,
            why: ended.why.map(str::to_owned),
        }
    }
}

impl Try {
    fn body(&self) -> Value {
        let mut body = match &self.ended {
            Some(how) => how.body(),
            None => json!({"outcome": null, "why": null, "parts": null}),
        };
        body["ticket"] = json!(self.ticket);
        body["at"] = json!(stamp(self.at));
        body
    }
}

/// How a booking stands that a yes was given to, told from the history: for one nobody waited for.
pub fn how_it_stands(approvals: &Approvals, id: u64) -> Ended {
    let detail = approvals.get(id);
    // Part of it was carried out: that is not nothing, and not what the owner said yes to either.
    if detail.as_ref().is_some_and(|detail| detail.some_done) {
        return Ended::NOT_KNOWN;
    }
    match detail.map(|detail| detail.record.status) {
        Some(Status::Done) => Ended::DONE,
        Some(Status::Failed) => Ended::not_done("failed"),
        Some(Status::Refused | Status::Lapsed) => Ended::not_done("refused"),
        // It waits again, so nothing left.
        Some(Status::Waiting) => Ended::not_done(NOT_LOOKED),
        // It was taken back, or sent back, and that goes only for what waits.
        Some(Status::Withdrawn | Status::Returned) => Ended::not_done(CHANGED),
        // Or it is not there any more, and then nobody can say.
        _ => Ended::NOT_KNOWN,
    }
}

/// The word of an outcome for what could not be looked at, or that nobody knows why it waits again.
pub const NOT_LOOKED: &str = "not_looked";

/// The same for a yes that broke off with the program: a booking that was carried out counts for it only when it was by this very yes, to this version. By
/// another one the owner is told that it is not known, for this yes did not do it.
fn how_this_ended(approvals: &Approvals, one: &Try, at: usize) -> Ended {
    let id = one.ids[at];
    let ended = how_it_stands(approvals, id);
    let ours = approvals.get(id).is_some_and(|detail| {
        detail.yes.as_ref() == Some(&one.ticket)
            && Some(&detail.record.proposal.revision) == one.versions.get(at)
    });
    match ended == Ended::DONE && !ours {
        true => Ended::NOT_KNOWN,
        false => ended,
    }
}

/// Leaves room for one more of this action, by what surely did nothing: the oldest of it first. All others stay their time, however
/// many there are: of one that is not in the list Gideon says that it did nothing.
fn make_room(all: &mut Vec<Try>, action: &str) {
    let did_nothing = |one: &Try| {
        let how = one.ended.as_ref().map(|how| how.outcome);
        one.action == action && how == Some(Whole::NotDone)
    };
    while all.iter().filter(|one| one.action == action).count() >= MOST {
        let Some(at) = all.iter().position(did_nothing) else {
            return;
        };
        all.remove(at);
    }
}

/// Whether tries that can still be asked after stand in a file that was set aside. `believed` as for `Tries::begin`: without a time each counts.
/// The days of one begin here, at the first time there is: it gets that in its name.
fn some_lost(file: &Path, believed: Option<u64>) -> bool {
    let Some(folder) = file.parent() else {
        return true;
    };
    let Ok(files) = std::fs::read_dir(folder) else {
        return true;
    };
    let mut lost = false;
    for one in files {
        // What cannot be read may be one of them.
        let Ok(one) = one else {
            lost = true;
            continue;
        };
        let name = one.file_name();
        let Some(at) = name.to_str().and_then(|name| name.strip_prefix(DAMAGED)) else {
            continue;
        };
        lost |= match (at.parse::<u64>(), believed) {
            (Ok(at), Some(now)) => at.saturating_add(KEPT) > now,
            (Ok(_), None) => true,
            (Err(_), now) if at.starts_with(NOT_YET) => {
                let to = now.map(|now| folder.join(format!("{DAMAGED}{now}")));
                // Never over another one. When it cannot be named, it goes on counting.
                if let Some(to) = to.filter(|to| !to.exists())
                    && let Err(why) = std::fs::rename(one.path(), to)
                {
                    log::error!("the file with yeses that was set aside keeps its name: {why}");
                }
                true
            }
            (Err(_), _) => false,
        };
    }
    lost
}

#[derive(Default)]
pub struct Tries {
    /// Where they are written. Without it they live in memory only.
    file: Option<PathBuf>,
    /// The file of before could not be opened. It stays as it is, and no yes is carried out: that could not be written down.
    closed: bool,
    all: Mutex<Vec<Try>>,
}

impl Tries {
    /// The tries of before. One without an end broke off with the program: `approvals` knows by now what became of its bookings, and of
    /// one that was about something else nobody does.
    pub fn open(data: &Path, approvals: &Approvals) -> Self {
        let file = data.join(FILE);
        let mut closed = false;
        let mut all: Vec<Try> = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                log::error!("what came of earlier yeses is damaged, and is set aside: {e}");
                let aside = data.join(format!("{DAMAGED}{NOT_YET}{}", now_ms() / 1000));
                closed = std::fs::rename(&file, aside).is_err();
                Vec::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                log::error!(
                    "what came of earlier yeses cannot be opened, so none is carried out: {e}"
                );
                closed = true;
                Vec::new()
            }
        };
        for one in all.iter_mut().filter(|one| one.ended.is_none()) {
            one.ended = Some(match one.ids.is_empty() {
                true => How::one(Ended::NOT_KNOWN),
                false => {
                    let part =
                        |at: usize| Part::new(one.ids[at], how_this_ended(approvals, one, at));
                    How::of((0..one.ids.len()).map(part).collect())
                }
            });
        }
        let tries = Self {
            file: Some(file),
            closed,
            all: Mutex::new(all),
        };
        let _ = tries.write(&tries.lock());
        tries
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Try>> {
        self.all.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self, all: &[Try]) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if self.closed {
            return Err("the file of before cannot be opened".into());
        }
        let bytes = serde_json::to_vec(all).map_err(|e| e.to_string())?;
        crate::logstore::write_private(file, &bytes).map_err(|e| e.to_string())
    }

    /// Writes down that a yes is carried out, before anything is. `Err`: it is not on the disk, and then nothing may be. `believed`: the time in
    /// seconds, when it can be (clock.rs). By a clock that jumped ahead those of an hour ago would go, and Gideon would tell that nothing came of
    /// them; without a time none goes, and the days of this one do not count yet.
    pub fn begin(&self, one: Try, believed: Option<u64>) -> Result<(), String> {
        let mut all = self.lock();
        let before = all.clone();
        if let Some(now) = believed {
            all.retain_mut(|one| one.since.get_or_insert(now).saturating_add(KEPT) > now);
        }
        make_room(&mut all, &one.action);
        all.push(Try {
            since: believed,
            ..one
        });
        self.write(&all).inspect_err(|_| *all = before)
    }

    /// Writes down how it ended. When the disk does not take that, it is told from the history at the next start.
    pub fn end(&self, ticket: &str, how: How) {
        let mut all = self.lock();
        if let Some(one) = all.iter_mut().find(|one| one.ticket == ticket) {
            one.ended = Some(how);
        }
        if let Err(why) = self.write(&all) {
            log::error!("how a yes ended is not on the disk: {why}");
        }
    }

    /// Those of these actions, the oldest first, as the contract has them. `None` when some of them may be missing: a yes that is not there
    /// did nothing, and that cannot be said then. `believed` as for `begin`.
    pub fn last(&self, actions: &[&str], believed: Option<u64>) -> Option<Vec<Value>> {
        let lost = |file: &Path| some_lost(file, believed);
        if self.closed || self.file.as_deref().is_some_and(lost) {
            return None;
        }
        let all = self.lock();
        let of = all
            .iter()
            .filter(|one| actions.contains(&one.action.as_str()));
        Some(of.map(Try::body).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(at: u64, ended: Option<Ended>) -> Try {
        Try {
            ticket: at.to_string(),
            action: "booking".into(),
            device: "iPhone".into(),
            at,
            since: None,
            ids: vec![1],
            versions: vec![1],
            ended: ended.map(How::one),
        }
    }

    /// Neither a clock that is days ahead nor one that was days behind throws a try away. Its days count from the first time that can be believed.
    #[test]
    fn a_clock_that_is_wrong_throws_no_try_away() {
        let there = |tries: &Tries| -> Vec<u64> {
            let all = tries.lock();
            all.iter().map(|one| one.at).collect()
        };
        let now = 1_800_000_000;
        let (behind, ahead) = (now - KEPT - 60, now + KEPT + 60);
        let tries = Tries::default();
        tries.begin(one(behind, Some(Ended::DONE)), None).unwrap();
        tries.begin(one(now, None), Some(now)).unwrap();
        tries.begin(one(ahead, None), None).unwrap();
        assert_eq!(there(&tries), [behind, now, ahead]);
        let last = now + KEPT - 1;
        tries.begin(one(last, None), Some(last)).unwrap();
        assert_eq!(there(&tries), [behind, now, ahead, last]);
        // Its days are over then, also of the one from the clock that was behind. The one of the clock ahead was seen at `last`.
        tries.begin(one(last + 1, None), Some(last + 1)).unwrap();
        assert_eq!(there(&tries), [ahead, last, last + 1]);
    }

    /// The clock goes on six days and 23 hours in one step, two days after a yes, and is believed at once. The yes was two days ago, so it stays.
    #[test]
    fn a_step_of_the_clock_that_is_believed_throws_no_try_away() {
        const HOUR: u64 = DAY / 24;
        let clock = crate::clock::Clock::default();
        let start = now_ms();
        clock.believe(start);
        let tries = Tries::default();
        let yes = clock.see(start).unwrap() / 1000;
        tries.begin(one(yes, None), Some(yes)).unwrap();
        for hour in 1..=48 {
            clock.ran.store(HOUR, std::sync::atomic::Ordering::SeqCst);
            assert!(clock.see(start + hour * HOUR).is_some());
        }
        let jumped = clock.see(start + 2 * DAY + STEP - HOUR);
        let jumped = jumped.expect("it is believed at once") / 1000;
        tries.begin(one(jumped, None), Some(jumped)).unwrap();
        assert_eq!(tries.last(&["booking"], Some(jumped)).unwrap().len(), 2);
    }

    /// Of a file that was set aside the days count from the first time that can be believed as well. Until they are over nobody says that a yes
    /// is not there.
    #[test]
    fn a_damaged_file_counts_its_days_by_a_clock_that_can_be_believed() {
        let dir = std::env::temp_dir().join(format!("ebmcp-tries-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = 1_800_000_000;
        // Set aside by a clock that was nine days behind, and by one of long ago.
        let behind = dir.join(format!("{DAMAGED}{NOT_YET}{}", now - 9 * 24 * 60 * 60));
        std::fs::write(&behind, "{").unwrap();
        std::fs::write(dir.join(format!("{DAMAGED}{}", now - KEPT)), "{").unwrap();
        let tries = Tries {
            file: Some(dir.join(FILE)),
            ..Tries::default()
        };
        let known = |believed| tries.last(&["booking"], believed).is_some();
        assert!(!known(None));
        assert!(behind.exists(), "without a time its days do not begin");
        assert!(!known(Some(now)));
        assert!(!behind.exists() && dir.join(format!("{DAMAGED}{now}")).exists());
        // Far ahead nobody believes the clock.
        assert!(!known(None));
        assert!(!known(Some(now + KEPT - 1)));
        assert!(known(Some(now + KEPT)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What surely did nothing makes room, the oldest first. All others stay, also above that number.
    #[test]
    fn only_what_did_nothing_goes_before_its_time() {
        let tries = Tries::default();
        let now = 1_800_000_000;
        let begin = |n: u64, ended: Option<Ended>| {
            tries.begin(one(now + n, None), Some(now + n)).unwrap();
            if let Some(ended) = ended {
                tries.end(&(now + n).to_string(), How::one(ended));
            }
        };
        begin(0, None);
        begin(1, Some(Ended::NOT_KNOWN));
        for n in 2..50 {
            let nothing = n == 7 || n == 9;
            let changed = Ended::not_done("changed");
            begin(n, Some(if nothing { changed } else { Ended::DONE }));
        }
        let mut other = one(now, Some(Ended::not_done("changed")));
        other.action = "right".into();
        {
            let at = other.at;
            tries.begin(other, Some(at)).unwrap();
        }
        let there = || -> Vec<u64> {
            let all = tries.last(&["booking"], None).unwrap();
            let at = |one: &Value| one["ticket"].as_str().unwrap().parse::<u64>().unwrap() - now;
            all.iter().map(at).collect()
        };
        let without =
            |gone: &[u64], to| -> Vec<u64> { (0..to).filter(|n| !gone.contains(n)).collect() };
        for (next, gone) in [(50, &[7][..]), (51, &[7, 9]), (52, &[7, 9]), (53, &[7, 9])] {
            begin(next, Some(Ended::DONE));
            assert_eq!(there(), without(gone, next + 1));
        }
        assert_eq!(
            tries.last(&["right"], None).unwrap().len(),
            1,
            "each action has its own"
        );
        // After its days each goes.
        begin(1 + KEPT, None);
        assert!(!there().contains(&1));
        assert!(there().contains(&2));
    }

    /// The disk does not take it: then no yes is carried out, and the list is what it was.
    #[test]
    fn what_is_not_written_took_nothing_away() {
        let dir = std::env::temp_dir().join(format!("ebmcp-tries-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        let tries = Tries {
            file: Some(file.clone()),
            ..Tries::default()
        };
        let now = 1_800_000_000;
        for n in 0..50 {
            tries.begin(one(now + n, None), Some(now + n)).unwrap();
            tries.end(&(now + n).to_string(), How::one(Ended::not_done("changed")));
        }
        let before = tries.last(&["booking"], None);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(tries.begin(one(now + 50, None), Some(now + 50)).is_err());
        assert_eq!(tries.last(&["booking"], None), before);
        std::fs::remove_dir(&file).unwrap();
        tries.begin(one(now + 50, None), Some(now + 50)).unwrap();
        assert_eq!(tries.last(&["booking"], None).unwrap().len(), 50);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
