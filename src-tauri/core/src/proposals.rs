//! What waits for the user, on the disk: files for each proposal, so it outlives the program.
//!
//! A folder of its own in the data folder (`proposals`, for its user only, 0700), and in it per proposal (each 0600)
//!
//! - `<id>.json`: a line with the format and the SHA-256 of what follows, and then one JSON object (`Saved`): the record, and,
//!   while it waits, everything it takes to run its tool again. The arguments are whole there, since a masked one cannot be
//!   run. So nothing of these files goes into a log, the history or an answer to an AI client;
//! - `<id>.file`: the bytes of the file the change takes along;
//! - `<id>.sent`: the record once more, without arguments, from the moment the change may have left.
//!
//! A file is written whole next to its place, synced, renamed over it, and the folder is synced, so there is always
//! one whole version of it. `State` says how far the change is. The one that matters is `Sending`: it is on the disk
//! before the first request of a change leaves (approvals.rs, `sending`), so a program that stops anywhere after that knows at
//! its next start that it does not know. That stands there twice, in two files: when one of them is damaged, the same
//! change is still known by the other. A change whose outcome nobody knows keeps its `.sent` as long as that counts
//! (approvals.rs, `RECENT`): EB MCP 0.9 rewrites the history without what such a change is known by.
//!
//! One program at a time: the folder holds a lock while it is open. Two that share it would each take the other's
//! running change for one that broke off.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::approvals::{Detail, Shown, Source};
use crate::lock::Lock;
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
    pub statement: Option<SavedStatement>,
    /// Which others the user was told of that wait for the same. Here and below not in which words: those would be words of the
    /// file.
    #[serde(default)]
    pub waits: Vec<(u64, bool)>,
    /// Which others did the same, and whether each was done or still ran when this was written.
    #[serde(default)]
    pub done: Vec<(u64, bool)>,
    /// Which others have to be booked before it, since they are the invoices it pays.
    #[serde(default)]
    pub unbooked: Vec<(u64, bool)>,
    /// The user was told that a look could not be made.
    pub tried: bool,
    pub blocked: bool,
    pub by_question: bool,
    /// Its question follows a separate card (`Approvals::leave_for_press`).
    #[serde(default)]
    pub for_press: bool,
    /// Whose sign-in it was asked for (`identity`), without naming it.
    pub identity: String,
    /// Older servers saved the list username even if a different username was used to sign in.
    #[serde(default)]
    pub effective_login: bool,
    /// Which others went out before without a clear answer, and are the same or do a part of it.
    #[serde(default)]
    pub tried_before: Vec<(u64, bool)>,
    /// What the user last said yes to, and whether there was such a yes: a difference is told against it.
    pub seen: Shown,
    pub answered: bool,
    /// How often its question was put to the user.
    pub asked: u32,
    /// How its words tell apart who wrote them (`approvals::WORDS`). One from before 0.14.1 does not have it.
    #[serde(default)]
    pub words: u32,
}

/// A file that goes along, without its bytes: those are in `<id>.file`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSource {
    pub name: String,
    pub path: Option<PathBuf>,
    pub upload: Option<String>,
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
    /// This and the two below came with 0.19.0.
    #[serde(default)]
    pub giver: crate::statement::Giver,
    #[serde(default = "first")]
    pub edition: u32,
    #[serde(default)]
    pub given_out: bool,
}

fn first() -> u32 {
    1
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
            giver: statement.giver,
            edition: statement.edition,
            given_out: statement.given_out,
        }
    }

    pub fn whole(self, bytes: &[u8]) -> Result<Statement, String> {
        let mapping = self.mapping;
        let mut statement = Statement::with(&self.file_name, bytes, |_| Ok(mapping))?;
        statement.check(&statement.mapping)?;
        statement.rules = self.rules;
        statement.overrides = self.overrides.into_iter().collect();
        statement.dedupe = self.dedupe;
        statement.ledgers = self.ledgers;
        statement.ledger = self.ledger;
        (statement.giver, statement.edition) = (self.giver, self.edition);
        statement.given_out = self.given_out;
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

/// A proposal found in its `.json`.
pub struct Found {
    pub saved: Saved,
    pub bytes: Option<Arc<[u8]>>,
}

/// The highest number a proposal can have: far more than there will ever be, and far from where counting on goes wrong, here and
/// in a window, that has no whole numbers above 2^53.
pub const HIGHEST: u64 = 1 << 48;

/// What the folder has under one number.
pub struct Kept {
    pub id: u64,
    /// `None` when there is no `.json`, `Err` when it cannot be read.
    pub waiting: Option<Result<Found, String>>,
    /// The same for `.sent`: it is there from just before the first request.
    pub sent: Option<Result<Detail, String>>,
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
    let username = crate::creds::server_username(account).unwrap_or(&account.username);
    login_identity(account, username)
}

/// A server always signs in by username. In the desktop app a 1Password reference
/// identifies the account even before the username can be read from it.
pub(crate) fn login_identity(account: &crate::accounts::Account, username: &str) -> String {
    if account.store == crate::accounts::Store::OnePassword
        && crate::creds::server_username(account).is_none()
        && let Some(reference) = &account.op_ref
    {
        return sha256(reference.as_bytes());
    }
    sha256(username.as_bytes())
}

const LOCK: &str = "lock";

/// The end of the name of a file that was set aside.
const ASIDE: &str = "damaged";

/// How the name of each file of a proposal begins. A number alone can be anybody's: `2024.json`.
const OWN: &str = "proposal-";

/// The files of a proposal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Json,
    File,
    Sent,
}

impl Part {
    const ALL: [Part; 3] = [Part::Json, Part::File, Part::Sent];

    fn name(self) -> &'static str {
        match self {
            Part::Json => "json",
            Part::File => "file",
            Part::Sent => "sent",
        }
    }
}

/// The names this program gives a file, and no other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Name {
    Of(u64, Part),
    /// Half written: `.proposal-12.json.<uuid>.tmp` (`logstore::write_private`).
    Half,
    Aside,
}

impl Name {
    fn of(name: &str) -> Option<Self> {
        let of = |name: &str| -> Option<(u64, Part)> {
            let (id, part) = name.strip_prefix(OWN)?.split_once('.')?;
            let number: u64 = id.parse().ok()?;
            // Not "+7" or "007": those are nobody's here.
            (number.to_string() == id).then_some(())?;
            let part = Part::ALL.into_iter().find(|p| p.name() == part)?;
            Some((number, part))
        };
        if let Some(rest) = name.strip_suffix(".tmp") {
            let (whole, unique) = rest.strip_prefix('.')?.rsplit_once('.')?;
            of(whole)?;
            return uuid::Uuid::try_parse(unique).ok().map(|_| Name::Half);
        }
        if let Some(rest) = name
            .strip_suffix(ASIDE)
            .and_then(|rest| rest.strip_suffix('.'))
        {
            return of(rest).map(|_| Name::Aside);
        }
        of(name).map(|(id, part)| Name::Of(id, part))
    }
}

/// A file as it is written: the header line, and then the content.
fn whole<T: Serialize>(content: &T) -> Result<Vec<u8>, String> {
    let content = serde_json::to_vec(content).map_err(|e| e.to_string())?;
    let header = Header {
        format: FORMAT,
        sha256: sha256(&content),
    };
    let mut text = serde_json::to_vec(&header).map_err(|e| e.to_string())?;
    text.push(b'\n');
    text.extend(content);
    Ok(text)
}

/// Whether it is the proposal its name says, with a version to count on from.
fn sound(detail: &Detail, id: u64) -> Result<(), String> {
    let proposal = &detail.record.proposal;
    if proposal.id != id {
        return Err("another proposal than its name says".into());
    }
    if !(1..=HIGHEST).contains(&proposal.revision) {
        return Err("no version it can have".into());
    }
    Ok(())
}

/// The folder, open and locked.
pub struct Folder {
    dir: PathBuf,
    _lock: Lock,
    /// Every write fails, as on a full disk.
    #[cfg(test)]
    pub full: std::sync::atomic::AtomicBool,
    /// What was written and removed, in order.
    #[cfg(test)]
    pub done: std::sync::Mutex<Vec<String>>,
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

    /// Opens and locks it. A link is refused: it can lead to a folder of somebody else, and this one is cleaned up.
    pub fn open(data: &Path) -> Result<Self, NotOpen> {
        let dir = Self::path(data);
        let failed = |e: io::Error| NotOpen::Failed(format!("{}: {e}", dir.display()));
        let is_link = |path: &Path| {
            fs::symlink_metadata(path).is_ok_and(|found| found.file_type().is_symlink())
        };
        for path in [dir.clone(), dir.join(LOCK)] {
            if is_link(&path) {
                return Err(NotOpen::Failed(format!(
                    "{} is een koppeling naar een andere plek. EB MCP bewaart hier wat wacht en ruimt er op, en doet dat alleen in een eigen map. Haal de koppeling weg",
                    path.display()
                )));
            }
        }
        fs::create_dir_all(&dir).map_err(failed)?;
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(failed)?;
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(LOCK))
            .map_err(failed)?;
        match Lock::of(lock) {
            Ok(lock) => {
                let folder = Self {
                    dir,
                    _lock: lock,
                    #[cfg(test)]
                    full: Default::default(),
                    #[cfg(test)]
                    done: Default::default(),
                };
                folder.close_to_others();
                Ok(folder)
            }
            Err(fs::TryLockError::WouldBlock) => Err(NotOpen::InUse),
            Err(fs::TryLockError::Error(e)) => Err(failed(e)),
        }
    }

    fn place(&self, id: u64, part: Part) -> PathBuf {
        self.dir.join(format!("{OWN}{id}.{}", part.name()))
    }

    /// Writes one proposal over what is there. `bytes`: its file, only when it is new. On the disk when this returns.
    pub fn put(&self, id: u64, saved: &Saved, bytes: Option<&[u8]>) -> Result<(), String> {
        // First, so a proposal on the disk always has its file.
        if let Some(bytes) = bytes {
            self.write(id, Part::File, bytes)?;
        }
        self.write(id, Part::Json, &whole(saved)?)
    }

    /// Writes that a change may have left, with what it is known by.
    pub fn put_sent(&self, id: u64, detail: &Detail) -> Result<(), String> {
        self.write(id, Part::Sent, &whole(detail)?)
    }

    fn write(&self, id: u64, part: Part, bytes: &[u8]) -> Result<(), String> {
        let path = self.place(id, part);
        #[cfg(test)]
        if self.full.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("the disk is full".into());
        }
        logstore::write_private(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        #[cfg(test)]
        self.note(format!("write {id}.{}", part.name()));
        Ok(())
    }

    #[cfg(test)]
    fn note(&self, what: String) {
        self.done.lock().unwrap().push(what);
    }

    fn drop_part(&self, id: u64, part: Part) {
        if fs::remove_file(self.place(id, part)).is_ok() {
            #[cfg(test)]
            self.note(format!("remove {id}.{}", part.name()));
        }
    }

    pub fn remove(&self, id: u64) {
        self.remove_waiting(id);
        self.drop_part(id, Part::Sent);
    }

    /// All but that it was sent.
    pub fn remove_waiting(&self, id: u64) {
        self.drop_part(id, Part::File);
        self.drop_part(id, Part::Json);
    }

    /// The bytes alone: nothing sends them any more.
    pub fn remove_file(&self, id: u64) {
        self.drop_part(id, Part::File);
    }

    pub fn remove_sent(&self, id: u64) {
        self.drop_part(id, Part::Sent);
    }

    /// The files in the folder that this program made, by their names. Whatever else is there is not looked at: the folder can
    /// have been there before.
    fn own(&self) -> Vec<(PathBuf, Name)> {
        fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| Some((entry.path(), Name::of(entry.file_name().to_str()?)?)))
            .collect()
    }

    /// Its own files are for their user only, also when they were put there another way (a copy, a backup).
    fn close_to_others(&self) {
        for path in self
            .own()
            .into_iter()
            .map(|(path, _)| path)
            .chain([self.dir.join(LOCK)])
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) = fs::set_permissions(&path, fs::Permissions::from_mode(0o600)) {
                log::warn!("a file in the folder of proposals keeps its rights: {e}");
            }
        }
    }

    /// Removes what no proposal has any more: a file that was half written when the program was killed (the whole one is
    /// still beside it or was never there), and the bytes of a proposal that did not come to be. They hold as much as any
    /// other file here. Only at the start, when nothing writes yet.
    fn sweep(&self) {
        for (path, name) in self.own() {
            let gone = match name {
                Name::Half => true,
                Name::Of(id, Part::File) => !self.place(id, Part::Json).exists(),
                _ => false,
            };
            if gone && let Err(e) = fs::remove_file(&path) {
                log::warn!("a file nothing needs any more stays in the folder of proposals: {e}");
            }
        }
        self.sweep_old(&|_| true);
    }

    /// Removes what was set aside longer than `SET_ASIDE` ago, and each `.sent` that `counts` says nothing for any more. Also
    /// while the program goes on running.
    pub fn sweep_old(&self, counts: &dyn Fn(u64) -> bool) {
        for (path, name) in self.own() {
            let gone = match name {
                Name::Aside => fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > SET_ASIDE)),
                Name::Of(id, Part::Sent) => !counts(id),
                _ => false,
            };
            if gone && let Err(e) = fs::remove_file(&path) {
                log::warn!("an old file stays in the folder of proposals: {e}");
            }
        }
    }

    /// Everything in the folder, by number. What cannot be read is set aside. Called once, when the folder was just
    /// opened: nothing writes in it yet.
    pub fn all(&self) -> Vec<Kept> {
        self.sweep();
        let mut parts: BTreeMap<u64, Vec<Part>> = BTreeMap::new();
        for (_, name) in self.own() {
            if let Name::Of(id, part) = name {
                parts.entry(id).or_default().push(part);
            }
        }
        parts
            .into_iter()
            .map(|(id, parts)| {
                let waiting = parts.contains(&Part::Json).then(|| self.read(id));
                if let Some(Err(_)) = waiting {
                    self.set_aside(id, Part::Json);
                    self.set_aside(id, Part::File);
                }
                let sent = parts.contains(&Part::Sent).then(|| self.read_sent(id));
                if let Some(Err(_)) = sent {
                    self.set_aside(id, Part::Sent);
                }
                Kept { id, waiting, sent }
            })
            .collect()
    }

    /// Keeps a file that is not used to look at. Each part under a name of its own, so the one does not take the place of the
    /// other.
    pub fn set_aside(&self, id: u64, part: Part) {
        let aside = self.dir.join(format!("{OWN}{id}.{}.{ASIDE}", part.name()));
        // From now on it counts how long it is set aside.
        if fs::rename(self.place(id, part), &aside).is_ok() {
            let _ = File::options()
                .append(true)
                .open(&aside)
                .and_then(|f| f.set_modified(std::time::SystemTime::now()));
        }
    }

    fn read_sent(&self, id: u64) -> Result<Detail, String> {
        let detail: Detail = self.content(id, Part::Sent)?;
        sound(&detail, id)?;
        Ok(detail)
    }

    /// What stands in one of the files, when it is what was written.
    fn content<T: DeserializeOwned>(&self, id: u64, part: Part) -> Result<T, String> {
        let text = fs::read(self.place(id, part)).map_err(|e| e.to_string())?;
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
        serde_json::from_slice(content)
            .map_err(|e| format!("not a proposal of this version (column {})", e.column()))
    }

    fn read(&self, id: u64) -> Result<Found, String> {
        let saved: Saved = self.content(id, Part::Json)?;
        sound(&saved.detail, id)?;
        if saved.state == State::Ended && saved.detail.record.status.open() {
            return Err("it ended, and it says that it did not".into());
        }
        let source = saved.waiting.as_ref().and_then(|w| w.source.as_ref());
        let bytes = match source {
            Some(source) => {
                let bytes =
                    fs::read(self.place(id, Part::File)).map_err(|e| format!("its file: {e}"))?;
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
