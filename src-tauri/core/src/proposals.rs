//! What waits for the user, on the disk: one file for each proposal, so it outlives the program.
//!
//! A folder of its own in the data folder (`proposals`, for its user only, 0700), and in it per proposal
//!
//! - `<id>.json` (0600): a line with the format and the SHA-256 of what follows, and then one JSON object (`Saved`):
//!   the record as the history keeps it, and, while it waits, everything it takes to run its tool again. The arguments are
//!   whole there, since a masked one cannot be run. So nothing of these files goes into a log, the history or an
//!   answer to an AI client;
//! - `<id>.file` (0600): the bytes of the file the change takes along.
//!
//! A file is written whole next to its place, synced, renamed over it, and the folder is synced, so there is always
//! one whole version of it. `State` says how far the change is. The one that matters is `Sending`: it is on the disk
//! before the first request of a change leaves (approvals.rs, `sending`), so a program that stops anywhere after that knows at
//! its next start that it does not know. A change that needs no approval has a file for the same reason, from its
//! request until its outcome is in the history.
//!
//! One program at a time: the folder holds a lock while it is open. Two that share it would each take the other's
//! running change for one that broke off.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::approvals::{Detail, Line, Shown, Source};
use crate::logstore;
use crate::statement::Statement;

/// The format of a file. One with another number is not read.
const FORMAT: u32 = 1;

/// How long a file that could not be read is kept to look at.
const SET_ASIDE: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// How far a change is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// It waits for the user, or there was a yes and nothing left yet: nothing went out.
    Waiting,
    /// Its request was let go.
    Sending,
    /// It is over; the record says how. The file goes once the history on the disk has it.
    Ended,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub state: State,
    pub detail: Detail,
    /// Only while it waits.
    pub waiting: Option<Again>,
}

/// What it takes to run the tool of a waiting proposal again, and what the queue knows of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Again {
    pub raw: Value,
    pub shown: Shown,
    pub source: Option<SavedSource>,
    /// The file is shown on the proposal, so its bytes are its preview.
    pub previewed: bool,
    pub statement: Option<SavedStatement>,
    pub beside: Option<Line>,
    pub tried: Option<String>,
    pub differed: bool,
    pub blocked: bool,
    pub by_question: bool,
    /// Whose sign-in it was asked for (`identity`), without naming it.
    pub identity: String,
    /// The same, or a part of it, went out before without a clear answer.
    pub tried_before: Option<Line>,
    /// What the user last said yes to, and whether there was such a yes: a difference is told against it.
    pub seen: Shown,
    pub answered: bool,
}

/// A file that goes along, without its bytes: those are in `<id>.file`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSource {
    pub name: String,
    pub path: Option<PathBuf>,
    pub upload: Option<(String, String)>,
    pub sha256: String,
}

/// A statement as the user has it on the sheet, without the lines of its file: those are read from the bytes again.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedStatement {
    pub file_name: String,
    pub mapping: crate::statement::Mapping,
    pub rules: Vec<crate::statement::Rule>,
    pub overrides: Vec<(usize, bool)>,
    pub dedupe: bool,
    pub ledgers: Vec<crate::statement::Ledger>,
    pub ledger: usize,
}

impl SavedStatement {
    pub fn of(statement: &Statement) -> Self {
        Self {
            file_name: statement.file_name.clone(),
            mapping: statement.mapping.clone(),
            rules: statement.rules.clone(),
            overrides: statement
                .overrides
                .iter()
                .map(|(l, on)| (*l, *on))
                .collect(),
            dedupe: statement.dedupe,
            ledgers: statement.ledgers.clone(),
            ledger: statement.ledger,
        }
    }

    pub fn whole(self, bytes: &[u8]) -> Result<Statement, String> {
        let mut statement = Statement::new(&self.file_name, bytes)?;
        statement.check(&self.mapping)?;
        statement.mapping = self.mapping;
        statement.rules = self.rules;
        statement.overrides = self.overrides.into_iter().collect();
        statement.dedupe = self.dedupe;
        statement.ledgers = self.ledgers;
        statement.ledger = self.ledger;
        Ok(statement)
    }
}

impl SavedSource {
    pub fn of(source: &Source) -> Self {
        Self {
            name: source.name.clone(),
            path: source.path.clone(),
            upload: source.upload.clone(),
            sha256: sha256(&source.bytes),
        }
    }

    pub fn whole(self, bytes: Arc<[u8]>) -> Source {
        Source {
            name: self.name,
            path: self.path,
            bytes,
            upload: self.upload,
        }
    }
}

/// A proposal found in the folder.
pub struct Found {
    pub saved: Saved,
    pub bytes: Option<Arc<[u8]>>,
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Which sign-in a proposal was asked for: other sign-in details are another person's yes. Not the details
/// themselves, which have no place in these files.
pub fn identity(account: &crate::accounts::Account) -> String {
    let who = match (&account.store, &account.op_ref) {
        // The username beside a 1Password reference is only what was read there last.
        (crate::accounts::Store::OnePassword, Some(op_ref)) => op_ref,
        _ => &account.username,
    };
    sha256(who.as_bytes())
}

/// The folder, open and locked.
pub struct Folder {
    dir: PathBuf,
    /// The lock goes with the file, also when the program is killed.
    _lock: File,
    #[cfg(test)]
    pub full: std::sync::atomic::AtomicBool,
}

/// Why the folder did not open.
#[derive(Debug)]
pub enum NotOpen {
    /// Another program has it.
    InUse,
    Failed(String),
}

#[derive(Serialize, Deserialize)]
struct Header {
    format: u32,
    sha256: String,
}

impl Folder {
    /// The folder in `data`. Development builds have their own, as they have their own history.
    pub fn path(data: &Path) -> PathBuf {
        data.join(if cfg!(debug_assertions) {
            "dev-proposals"
        } else {
            "proposals"
        })
    }

    pub fn open(data: &Path) -> Result<Self, NotOpen> {
        let dir = Self::path(data);
        let failed = |e: io::Error| NotOpen::Failed(format!("{}: {e}", dir.display()));
        fs::create_dir_all(&dir).map_err(failed)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(failed)?;
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("lock"))
            .map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => Ok(Self {
                dir,
                _lock: lock,
                #[cfg(test)]
                full: Default::default(),
            }),
            Err(fs::TryLockError::WouldBlock) => Err(NotOpen::InUse),
            Err(fs::TryLockError::Error(e)) => Err(failed(e)),
        }
    }

    fn json(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn file(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.file"))
    }

    /// Writes one proposal over what is there. `bytes`: its file, only when it is new. On the disk when this returns.
    pub fn put(&self, id: u64, saved: &Saved, bytes: Option<&[u8]>) -> Result<(), String> {
        let content = serde_json::to_vec(saved).map_err(|e| e.to_string())?;
        let header = Header {
            format: FORMAT,
            sha256: sha256(&content),
        };
        let mut text = serde_json::to_vec(&header).map_err(|e| e.to_string())?;
        text.push(b'\n');
        text.extend(content);
        let write = || {
            #[cfg(test)]
            if self.full.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(io::Error::from(io::ErrorKind::StorageFull));
            }
            // First, so a proposal on the disk always has its file.
            if let Some(bytes) = bytes {
                logstore::write_private(&self.file(id), bytes)?;
            }
            logstore::write_private(&self.json(id), &text)
        };
        write().map_err(|e| format!("{}: {e}", self.json(id).display()))
    }

    pub fn remove(&self, id: u64) {
        self.remove_file(id);
        let _ = fs::remove_file(self.json(id));
    }

    /// The bytes alone: nothing sends them any more.
    pub fn remove_file(&self, id: u64) {
        let _ = fs::remove_file(self.file(id));
    }

    /// Removes what no proposal has any more: a file that was half written when the program was killed (its name ends in
    /// `.tmp`, the whole one is still beside it or was never there), the bytes of a proposal that did not come to be, and what
    /// was set aside longer than `SET_ASIDE` ago. They hold as much as any other file here.
    fn sweep(&self) {
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let gone = match path.extension().and_then(|e| e.to_str()) {
                Some("tmp") => true,
                Some("file") => !path.with_extension("json").exists(),
                Some("damaged") => entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > SET_ASIDE)),
                _ => false,
            };
            if gone && let Err(e) = fs::remove_file(&path) {
                log::warn!("a file nothing needs any more stays in the folder of proposals: {e}");
            }
        }
    }

    /// Everything in the folder, oldest first. What cannot be read is set aside and named by its id. Called once, when
    /// the folder was just opened: nothing writes in it yet.
    pub fn all(&self) -> Vec<(u64, Result<Found, String>)> {
        self.sweep();
        let mut ids: Vec<u64> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                name.to_str()?.strip_suffix(".json")?.parse().ok()
            })
            .collect();
        ids.sort_unstable();
        ids.into_iter()
            .map(|id| {
                let found = self.read(id);
                if found.is_err() {
                    // Each under a name of its own, so the one does not take the place of the other.
                    for (path, aside) in [
                        (self.json(id), format!("{id}.json.damaged")),
                        (self.file(id), format!("{id}.file.damaged")),
                    ] {
                        let aside = self.dir.join(aside);
                        // From now on it counts how long it is set aside.
                        if fs::rename(&path, &aside).is_ok() {
                            let _ = File::options()
                                .append(true)
                                .open(&aside)
                                .and_then(|f| f.set_modified(std::time::SystemTime::now()));
                        }
                    }
                }
                (id, found)
            })
            .collect()
    }

    fn read(&self, id: u64) -> Result<Found, String> {
        let text = fs::read(self.json(id)).map_err(|e| e.to_string())?;
        let split = text
            .iter()
            .position(|b| *b == b'\n')
            .ok_or("no header line")?;
        let header: Header =
            serde_json::from_slice(&text[..split]).map_err(|_| "damaged header")?;
        if header.format != FORMAT {
            return Err(format!(
                "format {}, this version reads {FORMAT}",
                header.format
            ));
        }
        let content = &text[split + 1..];
        if sha256(content) != header.sha256 {
            return Err("the content is not what was written".into());
        }
        // The position alone: the words of the error could hold what is in the file.
        let saved: Saved = serde_json::from_slice(content)
            .map_err(|e| format!("not a proposal of this version (column {})", e.column()))?;
        if saved.detail.record.proposal.id != id {
            return Err("another proposal than its name says".into());
        }
        let source = saved.waiting.as_ref().and_then(|w| w.source.as_ref());
        let bytes = match source {
            Some(source) => {
                let bytes = fs::read(self.file(id)).map_err(|e| format!("its file: {e}"))?;
                if sha256(&bytes) != source.sha256 {
                    return Err("its file is not what was shown".into());
                }
                Some(Arc::from(bytes))
            }
            None => None,
        };
        Ok(Found { saved, bytes })
    }
}
