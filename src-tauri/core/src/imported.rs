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
use uuid::Uuid;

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
    /// In hexadecimal.
    lines: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OnDisk {
    format: u32,
    imports: Vec<Import>,
}

/// An account of a company, as a statement is read in on it.
type Place = (Uuid, u64);

#[derive(Default)]
pub struct Imported {
    /// Without one it is in memory alone, as in a test.
    folder: std::sync::OnceLock<PathBuf>,
    memory: Mutex<Vec<(Place, Import)>>,
}

impl Imported {
    pub fn open_in(&self, data: &Path) {
        let _ = self.folder.set(data.join(FOLDER));
    }

    fn memory(&self) -> MutexGuard<'_, Vec<(Place, Import)>> {
        self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn file((account, ledger): Place, folder: &Path) -> PathBuf {
        folder.join(format!("{account}-{ledger}.json"))
    }

    fn read(&self, place: Place) -> Result<Vec<Import>, String> {
        let Some(folder) = self.folder.get() else {
            let all = self.memory();
            let here = all.iter().filter(|(at, _)| *at == place);
            return Ok(here.map(|(_, one)| one.clone()).collect());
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

    /// What was read in there before, held against a file. `counts`: whether that one went, or can have gone. A line that stands in two of
    /// those was read in as often as it stands in the one that has it most: the other time it was the same one.
    pub fn known(
        &self,
        place: Place,
        sha256: &str,
        counts: impl Fn(&Import) -> bool,
    ) -> Result<Arc<ReadBefore>, String> {
        let mut known = ReadBefore::default();
        for one in self.read(place)?.iter().filter(|one| counts(one)) {
            known.same_file |= one.sha256 == sha256;
            let mut here: BTreeMap<Key, u32> = BTreeMap::new();
            for line in &one.lines {
                let key = Key::from_str_radix(line, 16).map_err(|why| why.to_string())?;
                *here.entry(key).or_default() += 1;
            }
            for (key, times) in here {
                let most = known.lines.entry(key).or_default();
                *most = (*most).max(times);
            }
        }
        Ok(Arc::new(known))
    }

    /// Writes down that these are about to go there. An error is that it does not stand there, and then nothing may go.
    pub fn goes(
        &self,
        place: Place,
        (proposal, asked_at): (u64, u64),
        sha256: &str,
        lines: impl Iterator<Item = Key>,
    ) -> Result<(), String> {
        let one = Import {
            proposal,
            asked_at,
            sha256: sha256.to_owned(),
            lines: lines.map(|key| format!("{key:016x}")).collect(),
        };
        // Held over reading and writing: two of one company go one after the other, and another program has the folder locked.
        let mut memory = self.memory();
        let Some(folder) = self.folder.get() else {
            memory.push((place, one));
            return Ok(());
        };
        let mut imports = self.read(place)?;
        imports.retain(|other| (other.proposal, other.asked_at) != (proposal, asked_at));
        imports.push(one);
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

    const PLACE: Place = (Uuid::nil(), 1100);

    fn lines(known: &ReadBefore) -> Vec<(Key, u32)> {
        known
            .lines
            .iter()
            .map(|(key, times)| (*key, *times))
            .collect()
    }

    #[test]
    fn what_went_is_known_again_also_by_the_next_start_and_only_there() {
        let data = std::env::temp_dir().join(format!("eb-imported-{}", Uuid::new_v4()));
        let first = Imported::default();
        first.open_in(&data);
        assert_eq!(
            *first.known(PLACE, "a", |_| true).unwrap(),
            ReadBefore::default()
        );
        first
            .goes(PLACE, (7, 100), "a", [1, u64::MAX].into_iter())
            .unwrap();
        first
            .goes(PLACE, (8, 200), "b", [3, 3, 1].into_iter())
            .unwrap();
        // The same one tried once more stands there once.
        first
            .goes(PLACE, (7, 100), "a", [1, 2].into_iter())
            .unwrap();
        let next = Imported::default();
        next.open_in(&data);
        let known = next.known(PLACE, "a", |_| true).unwrap();
        // One that stands in both was read in once, and two in one file are two.
        assert_eq!(
            (lines(&known), known.same_file),
            (vec![(1, 1), (2, 1), (3, 2)], true)
        );
        assert!(!next.known(PLACE, "c", |_| true).unwrap().same_file);
        let elsewhere = next.known((PLACE.0, 1120), "a", |_| true).unwrap();
        assert_eq!(*elsewhere, ReadBefore::default());
        // One that surely did not go counts for nothing. Another proposal with its number is not that one.
        let known = next.known(PLACE, "a", |one| (one.proposal, one.asked_at) != (7, 100));
        let known = known.unwrap();
        assert_eq!(
            (lines(&known), known.same_file),
            (vec![(1, 1), (3, 2)], false)
        );
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_cannot_be_read_is_not_nothing_and_is_not_written_over() {
        let data = std::env::temp_dir().join(format!("eb-imported-{}", Uuid::new_v4()));
        let imported = Imported::default();
        imported.open_in(&data);
        imported
            .goes(PLACE, (7, 100), "a", [1].into_iter())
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
            assert!(imported.goes(PLACE, (8, 1), "b", [2].into_iter()).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        std::fs::remove_dir_all(data).unwrap();
    }
}
