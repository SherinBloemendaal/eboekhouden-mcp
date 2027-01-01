//! Which lines of a bank statement were read in before, on which account: so that the same file, or another one with the same lines in it, is
//! not read in twice without a word.
//!
//! Of each import that is about to leave stands here which proposal it was and a hash of each of its lines (`statement::key_of`): not what
//! they say. It is on the disk before anything goes, and stays when the history is cleared or forgets: money does not become less so by its
//! age. One that surely did not go counts for nothing (`Approvals::may_have_gone`).
//!
//! **What cannot be read is not taken for nothing.** Then no statement is read in on that account until somebody looked at the file.
//!
//! It knows only what went through this program. A line that came in by the link of a bank or by e-Boekhouden itself is not here, and for those
//! there is no more than what e-Boekhouden leaves out itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::statement::{Key, ReadBefore};

const FORMAT: u32 = 1;
const FOLDER: &str = "imported";

/// One that went, or was about to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    pub proposal: u64,
    /// When that proposal was made: its number can be given out once more after a history that was lost.
    pub asked_at: u64,
    /// Of the file it came from.
    sha256: String,
    /// Each in hexadecimal, with which one it was of the lines in that file that say the same: the first is 1. By how often a line was sent alone
    /// nobody could tell the second of two that are the same, sent later, from the first once more. And the number it has in the file.
    lines: Vec<(String, u32, usize)>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OnDisk {
    format: u32,
    imports: Vec<Import>,
}

/// The account a statement is read in on, by its number at e-Boekhouden. That is its own over all administrations, and the number of a company here
/// is not: one that was taken away and added again gets another, and one administration can stand here twice.
type Place = u64;

#[derive(Default)]
pub struct Imported {
    /// Without one it is in memory alone, as in a test.
    folder: std::sync::OnceLock<PathBuf>,
    memory: Mutex<BTreeMap<Place, Vec<Import>>>,
    /// Held from the last look until it is written down. Two companies here can be one administration, and each goes in a line of its own.
    going: Mutex<()>,
}

/// Why what is about to go may not.
#[derive(Debug, PartialEq, Eq)]
pub enum MayNotGo {
    /// By now there is more read in than was looked at.
    More,
    /// It could not be read or written down.
    NotWritten(String),
}

impl Imported {
    pub fn open_in(&self, data: &Path) {
        let _ = self.folder.set(data.join(FOLDER));
    }

    fn memory(&self) -> MutexGuard<'_, BTreeMap<Place, Vec<Import>>> {
        self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn file(place: Place, folder: &Path) -> PathBuf {
        folder.join(format!("{place}.json"))
    }

    fn read(&self, place: Place) -> Result<Vec<Import>, String> {
        let Some(folder) = self.folder.get() else {
            return Ok(self.memory().get(&place).cloned().unwrap_or_default());
        };
        let path = Self::file(place, folder);
        let text = match std::fs::read(&path) {
            Ok(text) => text,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(why) => return Err(format!("{}: {why}", path.display())),
        };
        let all: OnDisk =
            serde_json::from_slice(&text).map_err(|why| format!("{}: {why}", path.display()))?;
        if all.format != FORMAT {
            return Err(format!("{}: form {}", path.display(), all.format));
        }
        Ok(all.imports)
    }

    /// What was read in there before, held against a file. `counts`: whether that one went, or can have gone. The first of some lines that are
    /// the same is the same one in two files, and the second is another.
    pub fn known(
        &self,
        place: Place,
        sha256: &str,
        counts: impl Fn(&Import) -> bool,
    ) -> Result<Arc<ReadBefore>, String> {
        let mut known = ReadBefore::default();
        for one in self.read(place)?.iter().filter(|one| counts(one)) {
            for (line, nth, number) in &one.lines {
                if one.sha256 == sha256 {
                    known.of_this_file.insert(*number);
                }
                let key = Key::from_str_radix(line, 16).map_err(|why| why.to_string())?;
                known.lines.entry(key).or_default().insert(*nth);
            }
        }
        Ok(Arc::new(known))
    }

    /// Writes down that these are about to go there, when what was read in before still says the same of the file. It asks the queue by `counts`, so the
    /// queue may not be held.
    pub fn goes_as_seen(
        &self,
        place: Place,
        which: (u64, u64),
        sha256: &str,
        says_the_same: impl FnOnce(Arc<ReadBefore>) -> bool,
        lines: impl Iterator<Item = (Key, u32, usize)>,
        counts: impl Fn(&Import) -> bool,
    ) -> Result<(), MayNotGo> {
        let _going = self.going.lock().unwrap_or_else(|e| e.into_inner());
        let others = |one: &Import| (one.proposal, one.asked_at) != which && counts(one);
        let now = self.known(place, sha256, others);
        if !says_the_same(now.map_err(MayNotGo::NotWritten)?) {
            return Err(MayNotGo::More);
        }
        self.goes(place, which, sha256, lines)
            .map_err(MayNotGo::NotWritten)
    }

    /// Writes down that these are about to go there. An error is that it does not stand there, and then nothing may go.
    pub fn goes(
        &self,
        place: Place,
        (proposal, asked_at): (u64, u64),
        sha256: &str,
        lines: impl Iterator<Item = (Key, u32, usize)>,
    ) -> Result<(), String> {
        let one = Import {
            proposal,
            asked_at,
            sha256: sha256.to_owned(),
            lines: lines
                .map(|(key, nth, number)| (format!("{key:016x}"), nth, number))
                .collect(),
        };
        self.change(place, |imports| {
            imports.retain(|other| (other.proposal, other.asked_at) != (proposal, asked_at));
            imports.push(one);
        })
    }

    /// It surely did not go. Without this it would count as gone once the history does not have it any more.
    pub fn did_not_go(&self, place: Place, which: (u64, u64)) -> Result<(), String> {
        self.change(place, |imports| {
            imports.retain(|one| (one.proposal, one.asked_at) != which);
        })
    }

    /// The lock is held over reading and writing: two go one after the other, and another program has the folder locked.
    fn change(&self, place: Place, change: impl FnOnce(&mut Vec<Import>)) -> Result<(), String> {
        let mut memory = self.memory();
        let Some(folder) = self.folder.get() else {
            change(memory.entry(place).or_default());
            return Ok(());
        };
        let mut imports = self.read(place)?;
        change(&mut imports);
        let all = OnDisk {
            format: FORMAT,
            imports,
        };
        let text = serde_json::to_vec(&all).map_err(|why| why.to_string())?;
        let path = Self::file(place, folder);
        crate::logstore::write_private(&path, &text)
            .map_err(|why| format!("{}: {why}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACE: Place = 1100;

    fn lines(known: &ReadBefore) -> Vec<(Key, Vec<u32>)> {
        let all = known.lines.iter();
        all.map(|(key, which)| (*key, which.iter().copied().collect()))
            .collect()
    }

    fn numbers(known: &ReadBefore) -> Vec<usize> {
        known.of_this_file.iter().copied().collect()
    }

    #[test]
    fn what_went_is_known_again_also_by_the_next_start_and_only_there() {
        let data = std::env::temp_dir().join(format!("eb-imported-{}", uuid::Uuid::new_v4()));
        let first = Imported::default();
        first.open_in(&data);
        assert_eq!(
            *first.known(PLACE, "a", |_| true).unwrap(),
            ReadBefore::default()
        );
        first
            .goes(
                PLACE,
                (7, 100),
                "a",
                [(1, 1, 2), (u64::MAX, 1, 3)].into_iter(),
            )
            .unwrap();
        first
            .goes(
                PLACE,
                (8, 200),
                "b",
                [(3, 1, 2), (3, 2, 3), (1, 1, 4)].into_iter(),
            )
            .unwrap();
        // The same one tried once more stands there once.
        first
            .goes(PLACE, (7, 100), "a", [(1, 1, 2), (2, 1, 5)].into_iter())
            .unwrap();
        let next = Imported::default();
        next.open_in(&data);
        let known = next.known(PLACE, "a", |_| true).unwrap();
        // One that stands in both was read in once, and two in one file are two.
        assert_eq!(
            (lines(&known), numbers(&known)),
            (
                vec![(1, vec![1]), (2, vec![1]), (3, vec![1, 2])],
                vec![2, 5]
            )
        );
        assert!(numbers(&next.known(PLACE, "c", |_| true).unwrap()).is_empty());
        let elsewhere = next.known(1120, "a", |_| true).unwrap();
        assert_eq!(*elsewhere, ReadBefore::default());
        // One that surely did not go counts for nothing. Another proposal with its number is not that one.
        let known = next.known(PLACE, "a", |one| (one.proposal, one.asked_at) != (7, 100));
        let known = known.unwrap();
        assert_eq!(
            (lines(&known), numbers(&known)),
            (vec![(1, vec![1]), (3, vec![1, 2])], vec![])
        );
        // Of two that looked at the same moment only the first goes.
        let none = |now: Arc<ReadBefore>| *now == ReadBefore::default();
        let line = || [(9, 1, 2)].into_iter();
        let goes = |which| next.goes_as_seen(1130, which, "z", none, line(), |_| true);
        assert_eq!(
            (goes((9, 300)), goes((10, 300))),
            (Ok(()), Err(MayNotGo::More))
        );
        // What surely did not go is struck off, and the rest stays.
        next.did_not_go(PLACE, (7, 100)).unwrap();
        let known = next.known(PLACE, "a", |_| true).unwrap();
        assert_eq!(lines(&known), vec![(1, vec![1]), (3, vec![1, 2])]);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_cannot_be_read_is_not_nothing_and_is_not_written_over() {
        let data = std::env::temp_dir().join(format!("eb-imported-{}", uuid::Uuid::new_v4()));
        let imported = Imported::default();
        imported.open_in(&data);
        imported
            .goes(PLACE, (7, 100), "a", [(1, 1, 2)].into_iter())
            .unwrap();
        let path = Imported::file(PLACE, &data.join(FOLDER));
        for text in [
            "",
            "{}",
            r#"{"format": 2, "imports": []}"#,
            r#"{"format": 1, "imports": [7]}"#,
        ] {
            std::fs::write(&path, text).unwrap();
            assert!(imported.known(PLACE, "a", |_| true).is_err(), "{text}");
            assert!(
                imported
                    .goes(PLACE, (8, 1), "b", [(2, 1, 2)].into_iter())
                    .is_err()
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        std::fs::remove_dir_all(data).unwrap();
    }
}
