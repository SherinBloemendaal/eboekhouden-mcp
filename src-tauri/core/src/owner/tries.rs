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
use crate::state::now_ms;
use crate::yes::{Came, Ended, stamp};

/// How long a try is kept.
const KEPT: u64 = 8 * 24 * 60 * 60;

/// From how many of one action on those that did nothing go before their time, so that they do not fill the disk.
const MOST: usize = 50;

const FILE: &str = "yeses.json";

/// The name of one that could not be read, with the second it was set aside.
const DAMAGED: &str = "yeses.json.damaged-";

/// One yes that was good, and what came of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Try {
    pub ticket: String,
    pub action: String,
    /// What the owner calls the device he said it on.
    pub device: String,
    /// When it began, in seconds since 1970.
    pub at: u64,
    /// The proposals it was for.
    #[serde(default)]
    pub ids: Vec<u64>,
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
    // Part of it was carried out before it failed: that is not nothing.
    if detail.as_ref().is_some_and(|detail| detail.some_done) {
        return Ended::NOT_KNOWN;
    }
    match detail.map(|detail| detail.record.status) {
        Some(Status::Done) => Ended::DONE,
        Some(Status::Failed) => Ended::not_done("failed"),
        Some(Status::Refused | Status::Lapsed) => Ended::not_done("refused"),
        // It waits again, so nothing left.
        Some(Status::Waiting) => Ended::not_done("not_looked"),
        // Or it is not there any more, and then nobody can say.
        _ => Ended::NOT_KNOWN,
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

/// Whether tries of the last days stand in a file that was set aside.
fn some_lost(file: &Path) -> bool {
    let since = (now_ms() / 1000).saturating_sub(KEPT);
    let Some(Ok(files)) = file.parent().map(std::fs::read_dir) else {
        return true;
    };
    files.flatten().any(|one| {
        let name = one.file_name();
        let at = name.to_str().and_then(|name| name.strip_prefix(DAMAGED));
        at.is_some_and(|at| at.parse::<u64>().is_ok_and(|at| at > since))
    })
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
                let aside = data.join(format!("{DAMAGED}{}", now_ms() / 1000));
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
                    let part = |id: &u64| Part::new(*id, how_it_stands(approvals, *id));
                    How::of(one.ids.iter().map(part).collect())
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
    /// them; without a time none goes.
    pub fn begin(&self, one: Try, believed: Option<u64>) -> Result<(), String> {
        let mut all = self.lock();
        if let Some(now) = believed {
            all.retain(|one| one.at + KEPT > now);
        }
        let before = all.clone();
        make_room(&mut all, &one.action);
        all.push(one);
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

    /// Those of an action, the oldest first, as the contract has them. `None` when some of them may be missing: a yes that is not there
    /// did nothing, and that cannot be said then.
    pub fn last(&self, action: &str) -> Option<Vec<Value>> {
        if self.closed || self.file.as_deref().is_some_and(some_lost) {
            return None;
        }
        let all = self.lock();
        let of = all.iter().filter(|one| one.action == action);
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
            ids: vec![1],
            ended: ended.map(How::one),
        }
    }

    /// A clock that is nine days ahead throws none of them away, and one that can be believed what is too old.
    #[test]
    fn a_clock_that_is_wrong_throws_no_try_away() {
        let tries = Tries::default();
        let (now, later) = (1_800_000_000, 1_800_000_000 + KEPT + 60);
        tries.begin(one(now, Some(Ended::DONE)), Some(now)).unwrap();
        tries.begin(one(later, None), None).unwrap();
        let there = |tries: &Tries| tries.last("booking").unwrap().len();
        assert_eq!(there(&tries), 2);
        tries.begin(one(later + 1, None), Some(later + 1)).unwrap();
        assert_eq!(there(&tries), 2, "the first one went");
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
            let all = tries.last("booking").unwrap();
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
            tries.last("right").unwrap().len(),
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
        let before = tries.last("booking");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(tries.begin(one(now + 50, None), Some(now + 50)).is_err());
        assert_eq!(tries.last("booking"), before);
        std::fs::remove_dir(&file).unwrap();
        tries.begin(one(now + 50, None), Some(now + 50)).unwrap();
        assert_eq!(tries.last("booking").unwrap().len(), 50);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
