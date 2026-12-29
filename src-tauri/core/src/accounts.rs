//! The account list on disk: label, username or 1Password reference,
//! administration and which store holds the password. Never a password.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::lock::Lock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Store {
    /// Username and password come from a 1Password item through the `op` CLI.
    OnePassword,
    /// The password sits in the system store (the Keychain), read after Touch ID.
    System,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: Uuid,
    pub label: String,
    /// The e-Boekhouden username. For 1Password the one read at the last check, for display only.
    pub username: String,
    pub store: Store,
    /// `op://vault/item`, for `Store::OnePassword`.
    pub op_ref: Option<String>,
    /// The 1Password item's title and vault when it was picked from the list, for display only.
    #[serde(default)]
    pub op_title: Option<String>,
    #[serde(default)]
    pub op_vault: Option<String>,
    /// Filled in from e-Boekhouden after a sign-in.
    pub administration: Option<String>,
    /// What AI clients may do in this account's books besides reading. Nothing unless the user turns it on.
    /// Before 0.6.0 the file held one setting, `write`; `Rights` reads that too.
    #[serde(default, alias = "write")]
    pub rights: Rights,
    /// Another word each time agents were given less here (`AccountStore::change`), whoever did that. What the owner is asked for a yes
    /// to more is held against it, so taking something back ends every such yes that is on its way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub less: Option<String>,
    /// A change that asks is first shown as a card in the chat, and its question comes after a press on that. It says only when the user is
    /// asked, so it is no right.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub card_first: bool,
}

/// How far AI clients may go with one kind of change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Refused.
    #[default]
    Off,
    /// Each change waits for the user's approval in EB MCP.
    Ask,
    /// Goes through at once.
    Auto,
}

/// The kinds of change the user sets a level for, from what can be put right to what cannot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Adding and changing: booking a mutatie, making an invoice, editing a relatie. Can be put right afterwards.
    Change,
    /// Deleting. What is gone stays gone.
    Delete,
    /// Mail, Peppol, the incassobestand, a message to the accountant: it leaves e-Boekhouden.
    Send,
    /// Reaches further than one record: crediting, invoicing or booking in bulk, writing off, the beginbalans,
    /// company details, processing a btw-aangifte, and a change that moves where money or mail goes.
    Heavy,
}

/// The tools that send something out of e-Boekhouden.
pub const SENDS: [&str; 9] = [
    "betaalbestand_maken",
    "factuur_mailen",
    "facturen_mailen",
    "offerte_mailen",
    "aanmaning_versturen",
    "peppol_versturen",
    "incassobestand_maken",
    "bericht_versturen",
    "controleopdracht_aanvragen",
];

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Change, Kind::Delete, Kind::Send, Kind::Heavy];

    /// The kind of a tool's change. Deleting and sending follow from the tool; of the others a call is
    /// `heavier` when the tool says this change reaches further than one record that can be put right.
    pub fn of(tool: &str, heavier: bool) -> Self {
        if tool.ends_with("_verwijderen") {
            Kind::Delete
        } else if SENDS.contains(&tool) {
            Kind::Send
        } else if heavier {
            Kind::Heavy
        } else {
            Kind::Change
        }
    }

    /// The most a kind can be set to: what leaves e-Boekhouden or reaches far never goes without approval.
    pub fn most(self) -> Level {
        match self {
            Kind::Change | Kind::Delete => Level::Auto,
            Kind::Send | Kind::Heavy => Level::Ask,
        }
    }

    /// The name in the app, as the object of "staat ... niet toe".
    pub fn name(self) -> &'static str {
        match self {
            Kind::Change => "boeken en wijzigen",
            Kind::Delete => "verwijderen",
            Kind::Send => "versturen",
            Kind::Heavy => "ingrijpende wijzigingen",
        }
    }
}

/// What AI clients may do in an account's books besides reading: a level per kind of change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rights {
    pub change: Level,
    pub delete: Level,
    pub send: Level,
    pub heavy: Level,
}

impl Rights {
    /// Read only.
    pub const OFF: Rights = Rights::all(Level::Off);
    /// Everything waits for approval.
    pub const ASK: Rights = Rights::all(Level::Ask);
    /// Adding and changing go through at once; the rest waits for approval.
    pub const AUTO: Rights = Rights {
        change: Level::Auto,
        ..Rights::ASK
    };

    const fn all(level: Level) -> Self {
        Rights {
            change: level,
            delete: level,
            send: level,
            heavy: level,
        }
    }

    /// The level of a kind, to set it.
    pub fn of(&mut self, kind: Kind) -> &mut Level {
        match kind {
            Kind::Change => &mut self.change,
            Kind::Delete => &mut self.delete,
            Kind::Send => &mut self.send,
            Kind::Heavy => &mut self.heavy,
        }
    }

    pub fn level(&self, kind: Kind) -> Level {
        match kind {
            Kind::Change => self.change,
            Kind::Delete => self.delete,
            Kind::Send => self.send,
            Kind::Heavy => self.heavy,
        }
    }

    /// Whether every kind of change is refused.
    pub fn read_only(&self) -> bool {
        Kind::ALL.iter().all(|&k| self.level(k) == Level::Off)
    }

    /// The same rights with no kind set above its most.
    fn capped(self) -> Self {
        let cap = |kind: Kind| match (self.level(kind), kind.most()) {
            (Level::Auto, Level::Ask) => Level::Ask,
            (level, _) => level,
        };
        Rights {
            change: cap(Kind::Change),
            delete: cap(Kind::Delete),
            send: cap(Kind::Send),
            heavy: cap(Kind::Heavy),
        }
    }
}

impl<'de> Deserialize<'de> for Rights {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// The one setting from before 0.6.0.
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        enum Before {
            Off,
            Ask,
            Auto,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Now {
            #[serde(default)]
            change: Level,
            #[serde(default)]
            delete: Level,
            #[serde(default)]
            send: Level,
            #[serde(default)]
            heavy: Level,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Stored {
            Before(Before),
            Now(Now),
        }
        Ok(match Stored::deserialize(deserializer)? {
            Stored::Before(Before::Off) => Rights::OFF,
            Stored::Before(Before::Ask) => Rights::ASK,
            // "Boeken zonder akkoord" always asked for deleting, sending and what reaches far.
            Stored::Before(Before::Auto) => Rights::AUTO,
            Stored::Now(now) => Rights {
                change: now.change,
                delete: now.delete,
                send: now.send,
                heavy: now.heavy,
            }
            .capped(),
        })
    }
}

impl Account {
    /// Gives it these levels. See `AccountStore::name_levels`.
    fn named(&mut self, levels: &[(Kind, Level)]) {
        for (kind, to) in levels {
            if *to <= self.rights.level(*kind) {
                self.less = Some(another());
            }
            *self.rights.of(*kind) = *to;
        }
    }

    /// Whether both sign in with the same: the user name, and where the password is.
    pub fn signs_in_as(&self, other: &Account) -> bool {
        self.username == other.username && self.store == other.store && self.op_ref == other.op_ref
    }
}

/// What the UI sends to add or change an account.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInput {
    pub label: String,
    pub username: String,
    pub store: Store,
    pub op_ref: Option<String>,
    #[serde(default)]
    pub op_title: Option<String>,
    #[serde(default)]
    pub op_vault: Option<String>,
    #[serde(default)]
    pub rights: Rights,
}

#[cfg(test)]
impl Account {
    /// As a window that opens has it.
    pub fn shown(self) -> AccountInput {
        AccountInput {
            label: self.label,
            username: self.username,
            store: self.store,
            op_ref: self.op_ref,
            op_title: self.op_title,
            op_vault: self.op_vault,
            rights: self.rights,
        }
    }
}

pub struct AccountStore {
    path: PathBuf,
    accounts: Mutex<Vec<Account>>,
}

/// What `AccountStore::load` found on disk.
enum Loaded {
    Accounts(Vec<Account>),
    /// The file is there but is not an account list; the parse error.
    Damaged(String),
}

impl AccountStore {
    /// Opens the list, and refuses a damaged file. The app opens with `open_or_recover`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn open(dir: &Path) -> Result<Self, String> {
        let path = dir.join("accounts.json");
        match Self::load(dir, &path)? {
            Loaded::Accounts(accounts) => Ok(Self::with(path, accounts)),
            Loaded::Damaged(e) => Err(format!("accounts.json is beschadigd: {e}")),
        }
    }

    /// Opens the list. A file that cannot be read as an account list is kept aside as
    /// `accounts.broken-<unix ms>.json` and the app starts with no accounts, so it still opens.
    /// The second value is the notice for the user that says so.
    pub fn open_or_recover(dir: &Path) -> Result<(Self, Option<String>), String> {
        let path = dir.join("accounts.json");
        match Self::load(dir, &path)? {
            Loaded::Accounts(accounts) => Ok((Self::with(path, accounts), None)),
            Loaded::Damaged(e) => {
                let millis = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let name = format!("accounts.broken-{millis}.json");
                let kept = dir.join(&name);
                // Without the rename the next save would overwrite the damaged file, so stop instead.
                fs::rename(&path, &kept).map_err(|r| {
                    format!("accounts.json is beschadigd ({e}) en kon niet opzij worden gezet: {r}")
                })?;
                log::warn!(
                    "accounts.json is beschadigd ({e}), bewaard als {}",
                    kept.display()
                );
                let notice = format!(
                    "Je lijst met accounts (accounts.json) was beschadigd. EB MCP heeft hem bewaard als {name} in {} en begint met een lege lijst. Voeg je accounts opnieuw toe.",
                    dir.display()
                );
                Ok((Self::with(path, Vec::new()), Some(notice)))
            }
        }
    }

    fn load(dir: &Path, path: &Path) -> Result<Loaded, String> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        match fs::read_to_string(path) {
            Ok(text) => Ok(match serde_json::from_str(&text) {
                Ok(accounts) => Loaded::Accounts(accounts),
                Err(e) => Loaded::Damaged(e.to_string()),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Loaded::Accounts(Vec::new())),
            Err(e) => Err(e.to_string()),
        }
    }

    fn with(path: PathBuf, accounts: Vec<Account>) -> Self {
        Self {
            path,
            accounts: Mutex::new(accounts),
        }
    }

    /// Whether there is a file with the list: one without is empty as well.
    pub fn is_on_disk(&self) -> bool {
        self.path.is_file()
    }

    pub fn list(&self) -> Vec<Account> {
        self.accounts.lock().unwrap().clone()
    }

    pub fn get(&self, id: Uuid) -> Option<Account> {
        self.accounts
            .lock()
            .unwrap()
            .iter()
            .find(|a| a.id == id)
            .cloned()
    }

    pub fn add(&self, input: AccountInput) -> Result<Account, String> {
        let input = validate(input)?;
        let account = Account {
            id: Uuid::new_v4(),
            label: input.label,
            username: input.username,
            store: input.store,
            op_ref: input.op_ref,
            op_title: input.op_title,
            op_vault: input.op_vault,
            administration: None,
            rights: input.rights,
            less: None,
            card_first: false,
        };
        self.change(|accounts| {
            accounts.push(account.clone());
            Ok(account)
        })
    }

    /// What the user set of an account in a window that shows all of it. Only what is another than `before`, what that window had when it
    /// opened: the rest can be something else by now, and saving a new name puts no right back.
    pub fn update(
        &self,
        id: Uuid,
        before: &AccountInput,
        input: AccountInput,
    ) -> Result<Account, String> {
        // As the window gave both: `validate` leaves out what does not go with a choice.
        let label = input.label != before.label;
        let ways = |of: &AccountInput| {
            let AccountInput {
                username,
                store,
                op_ref,
                op_title,
                op_vault,
                ..
            } = of.clone();
            (store, username, op_ref, op_title, op_vault)
        };
        // How it signs in is one thing.
        let way = ways(&input) != ways(before);
        let input = validate(input)?;
        self.change_one(id, |account| {
            if label {
                account.label = input.label;
            }
            if way {
                account.username = input.username;
                account.store = input.store;
                account.op_ref = input.op_ref;
                account.op_title = input.op_title;
                account.op_vault = input.op_vault;
            }
            let set = |kind: &Kind| input.rights.level(*kind) != before.rights.level(*kind);
            let named: Vec<(Kind, Level)> = Kind::ALL
                .into_iter()
                .filter(set)
                .map(|kind| (kind, input.rights.level(kind)))
                .collect();
            account.named(&named);
            Ok(())
        })
    }

    /// `update` from a window that was opened this moment.
    #[cfg(test)]
    pub fn update_as_it_is(&self, id: Uuid, input: AccountInput) -> Result<Account, String> {
        let before = self.get(id).ok_or(GONE)?.shown();
        self.update(id, &before, input)
    }

    /// Only the levels, by what they are in the list at that moment.
    pub fn set_rights(
        &self,
        id: Uuid,
        set: impl FnOnce(Rights) -> Result<Rights, String>,
    ) -> Result<Account, String> {
        self.set_account_rights(id, |account| set(account.rights))
    }

    pub fn set_card_first(&self, id: Uuid, on: bool) -> Result<Account, String> {
        self.change_one(id, |account| {
            account.card_first = on;
            Ok(())
        })
    }

    /// The levels somebody named. One that does not go up says that agents get no more than that, also when it was so already, and ends
    /// every yes to more.
    pub fn name_levels(&self, id: Uuid, levels: &[(Kind, Level)]) -> Result<Account, String> {
        self.change_one(id, |account| {
            account.named(levels);
            Ok(())
        })
    }

    /// The same by all of the account.
    pub fn set_account_rights(
        &self,
        id: Uuid,
        set: impl FnOnce(&Account) -> Result<Rights, String>,
    ) -> Result<Account, String> {
        self.change_one(id, |account| {
            account.rights = set(account)?;
            Ok(())
        })
    }

    /// Gives agents less, or says once more that they have no more than this: `set` may not give more, and is refused with that word.
    pub fn give_less(
        &self,
        id: Uuid,
        set: impl FnOnce(Rights) -> Rights,
    ) -> Result<Account, NotLess> {
        let mut more = false;
        let done = self.change_one(id, |account| {
            let to = set(account.rights);
            more = Kind::ALL
                .iter()
                .any(|kind| to.level(*kind) > account.rights.level(*kind));
            if more {
                return Err(String::new());
            }
            account.rights = to;
            account.less = Some(another());
            Ok(())
        });
        done.map_err(|why| match more {
            true => NotLess::More,
            false => NotLess::Failed(why),
        })
    }

    /// The account signs in with a password from the system's store from now on, and with this user name when one is given.
    pub fn use_password(&self, id: Uuid, username: Option<&str>) -> Result<Account, String> {
        self.change_one(id, |account| {
            if let Some(username) = username {
                account.username = username.trim().to_owned();
            }
            if account.username.trim().is_empty() {
                return Err("Vul de gebruikersnaam of het e-mailadres in".into());
            }
            account.store = Store::System;
            account.op_ref = None;
            account.op_title = None;
            account.op_vault = None;
            Ok(())
        })
    }

    /// Remembers the administration's name as last read from a session.
    pub fn set_administration(&self, id: Uuid, administration: &str) -> Result<(), String> {
        if self
            .get(id)
            .is_some_and(|a| a.administration.as_deref() == Some(administration))
        {
            return Ok(());
        }
        self.change_one(id, |account| {
            account.administration = Some(administration.to_owned());
            Ok(())
        })
        .map(|_| ())
    }

    pub fn remove(&self, id: Uuid) -> Result<Account, String> {
        self.change(|accounts| {
            let index = accounts.iter().position(|a| a.id == id).ok_or(GONE)?;
            Ok(accounts.remove(index))
        })
    }

    /// The same when `when` has nothing against it. What that gives stays until the list is on the disk, so a lock in it holds that long.
    pub fn remove_when<T>(
        &self,
        id: Uuid,
        when: impl FnOnce(&Account) -> Result<T, String>,
    ) -> Result<(Account, T), String> {
        self.change(|accounts| {
            let index = accounts.iter().position(|a| a.id == id).ok_or(GONE)?;
            let holds = when(&accounts[index])?;
            Ok((accounts.remove(index), holds))
        })
    }

    /// Does this when the account is in the list as it is on the disk, and lets nobody change that meanwhile. `None`: it is not.
    pub fn if_there<T>(&self, id: Uuid, then: impl FnOnce() -> T) -> Result<Option<T>, String> {
        let _alone = self.alone()?;
        self.read_again()?;
        Ok(self.get(id).is_some().then(then))
    }

    fn change_one(
        &self,
        id: Uuid,
        change: impl FnOnce(&mut Account) -> Result<(), String>,
    ) -> Result<Account, String> {
        self.change(|accounts| {
            let account = accounts.iter_mut().find(|a| a.id == id).ok_or(GONE)?;
            change(account)?;
            Ok(account.clone())
        })
    }

    /// The one way the list changes. The server, its command line and the app can have the same file, each with a copy of it in memory.
    /// So under a lock of the system it is read again, changed, and written, and only then this copy follows: who writes last does not
    /// put back what another one took away. When anything fails, nothing changed on the disk.
    ///
    /// What was read counts here from then on, also when nothing comes of the change. It can wait for another program, so async code calls
    /// it through `spawn_blocking`; whoever only reads the list waits for nobody meanwhile.
    fn change<T>(
        &self,
        change: impl FnOnce(&mut Vec<Account>) -> Result<T, String>,
    ) -> Result<T, String> {
        let _alone = self.alone()?;
        // What another program wrote counts here from now on, also when nothing comes of this change.
        self.read_again()?;
        let mut now = self.list();
        let before: Vec<(Uuid, Rights)> = now.iter().map(|a| (a.id, a.rights)).collect();
        let done = change(&mut now)?;
        for account in &mut now {
            let was = before.iter().find(|(id, _)| *id == account.id);
            let less = |(_, was): &(Uuid, Rights)| {
                let down = |kind: &Kind| account.rights.level(*kind) < was.level(*kind);
                Kind::ALL.iter().any(down)
            };
            if was.is_some_and(less) {
                account.less = Some(another());
            }
        }
        let text = serde_json::to_string_pretty(&now).map_err(|e| e.to_string())?;
        crate::logstore::write_private(&self.path, text.as_bytes()).map_err(|e| e.to_string())?;
        *self.accounts.lock().unwrap() = now;
        Ok(done)
    }

    /// Takes over what another program wrote. Whether it was something else.
    pub fn read_again(&self) -> Result<bool, String> {
        // Held while it reads: else what was read before a change could come in its place after it.
        let mut ours = self.accounts.lock().unwrap();
        let now: Vec<Account> = match fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|e| format!("accounts.json is beschadigd: {e}. Er is niets gewijzigd."))?,
            // Not written yet, or somebody took it away: then this copy is what there is.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.to_string()),
        };
        let another = *ours != now;
        *ours = now;
        Ok(another)
    }

    /// The lock on the list, as long as what this gives is there. It goes with the program that has it, also when that is killed.
    pub(crate) fn alone(&self) -> Result<Lock, String> {
        Lock::on(&self.path.with_extension("lock"), LOCK_WAIT).map_err(|e| {
            match e.kind() {
                std::io::ErrorKind::WouldBlock => "Een andere EB MCP wijzigt de lijst met accounts op dit moment. Er is niets gewijzigd. Probeer het zo opnieuw.".to_owned(),
                _ => format!("De lijst met accounts is niet te wijzigen: {e}"),
            }
        })
    }
}

/// Why `give_less` did nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotLess {
    /// It would give more.
    More,
    Failed(String),
}

/// A word nobody has seen.
fn another() -> String {
    Uuid::new_v4().simple().to_string()
}

const GONE: &str = "Dit account bestaat niet meer";

/// How long a change waits for another program that changes the list. That takes as long as writing a small file.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

fn validate(mut input: AccountInput) -> Result<AccountInput, String> {
    input.label = input.label.trim().to_owned();
    input.username = input.username.trim().to_owned();
    if input.label.is_empty() {
        return Err("Geef het account een naam".into());
    }
    if input.label.chars().count() > 60 {
        return Err("De naam is te lang (hoogstens 60 tekens)".into());
    }
    match input.store {
        Store::OnePassword => {
            let reference = input
                .op_ref
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .to_owned();
            if !is_item_reference(&reference) {
                return Err("Geef een 1Password-item als op://kluis/item".into());
            }
            input.op_ref = Some(reference);
            let clean =
                |v: Option<String>| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            input.op_title = clean(input.op_title);
            input.op_vault = clean(input.op_vault);
        }
        Store::System => {
            if input.username.is_empty() {
                return Err("Vul de gebruikersnaam of het e-mailadres in".into());
            }
            input.op_ref = None;
            input.op_title = None;
            input.op_vault = None;
        }
    }
    Ok(input)
}

/// `op://vault/item`: exactly two non-empty parts, the fields are added when reading.
pub fn is_item_reference(reference: &str) -> bool {
    let Some(rest) = reference.strip_prefix("op://") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    parts.len() == 2 && parts.iter().all(|p| !p.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ebmcp-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn system(label: &str) -> AccountInput {
        AccountInput {
            label: label.into(),
            username: "lisa@atelierzuid.example".into(),
            store: Store::System,
            op_ref: None,
            op_title: None,
            op_vault: None,
            rights: Rights::OFF,
        }
    }

    /// What `when` gave comes back only when the list is on the disk: a lock in it holds that long.
    #[test]
    fn what_holds_it_holds_until_it_is_written() {
        struct Holds(PathBuf, String);
        impl Drop for Holds {
            fn drop(&mut self) {
                let list = fs::read_to_string(&self.0).unwrap();
                assert!(!list.contains(&self.1), "it was let go of too soon");
            }
        }
        let dir = dir();
        let store = AccountStore::open(&dir).unwrap();
        let id = store.add(system("Atelier Zuid")).unwrap().id;
        let holds = |_: &Account| Ok(Holds(dir.join("accounts.json"), id.to_string()));
        let (gone, _holds) = store.remove_when(id, holds).unwrap();
        assert_eq!(gone.id, id);
        assert!(store.remove_when(id, |_| Ok(())).is_err());
    }

    #[test]
    fn keeps_accounts_across_restarts_and_never_a_password() {
        let dir = dir();
        let store = AccountStore::open(&dir).unwrap();
        let added = store.add(system("Atelier Zuid")).unwrap();
        let again = AccountStore::open(&dir).unwrap();
        assert_eq!(again.list(), vec![added]);
        let text = fs::read_to_string(dir.join("accounts.json")).unwrap();
        assert!(!text.to_lowercase().contains("password"), "{text}");
    }

    #[test]
    fn checks_the_input() {
        let store = AccountStore::open(&dir()).unwrap();
        assert!(store.add(system("  ")).is_err());
        let mut no_user = system("A");
        no_user.username = " ".into();
        assert!(store.add(no_user).is_err());
        let bad_ref = AccountInput {
            label: "B".into(),
            username: String::new(),
            store: Store::OnePassword,
            op_ref: Some("op://Werk".into()),
            op_title: None,
            op_vault: None,
            rights: Rights::OFF,
        };
        assert!(store.add(bad_ref).is_err());
        let good_ref = AccountInput {
            label: "B".into(),
            username: String::new(),
            store: Store::OnePassword,
            op_ref: Some(" op://Werk/e-Boekhouden Studio Noord ".into()),
            op_title: Some(" e-Boekhouden Studio Noord ".into()),
            op_vault: Some("  ".into()),
            rights: Rights::OFF,
        };
        let added = store.add(good_ref).unwrap();
        assert_eq!(
            added.op_ref.as_deref(),
            Some("op://Werk/e-Boekhouden Studio Noord")
        );
        assert_eq!(added.op_title.as_deref(), Some("e-Boekhouden Studio Noord"));
        assert_eq!(added.op_vault, None);
        // A picked item is stored by its ids, which survive a rename in 1Password.
        let by_id = AccountInput {
            label: "C".into(),
            username: String::new(),
            store: Store::OnePassword,
            op_ref: Some("op://abcvault123/xyzitem456".into()),
            op_title: Some("e-Boekhouden".into()),
            op_vault: Some("Werk".into()),
            rights: Rights::OFF,
        };
        assert!(store.add(by_id).is_ok());
        // Accounts written before these fields existed, and with the default mark of 0.1.12 and older, still load.
        let old: Account = serde_json::from_str(
            r#"{"id":"00000000-0000-0000-0000-000000000001","label":"Oud","username":"","store":"onePassword","opRef":"op://Werk/EB","administration":null,"isDefault":false}"#,
        )
        .unwrap();
        assert_eq!(old.op_title, None);
    }

    #[test]
    fn a_damaged_file_is_kept_aside_and_the_app_starts_empty() {
        let dir = dir();
        fs::write(dir.join("accounts.json"), "[{\"label\": kapot").unwrap();
        assert!(
            AccountStore::open(&dir).is_err(),
            "plain open still refuses it"
        );

        let (store, notice) = AccountStore::open_or_recover(&dir).unwrap();
        assert!(store.list().is_empty());
        let kept: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with("accounts.broken-") && n.ends_with(".json"))
            .collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(
            fs::read_to_string(dir.join(&kept[0])).unwrap(),
            "[{\"label\": kapot",
            "the damaged file is kept as it was"
        );
        let notice = notice.expect("the user hears about it");
        assert!(notice.contains(&kept[0]), "{notice}");
        assert!(!dir.join("accounts.json").exists());

        // The new list saves and opens again without a notice.
        let added = store.add(system("Atelier Zuid")).unwrap();
        let (again, notice) = AccountStore::open_or_recover(&dir).unwrap();
        assert_eq!(again.list(), vec![added]);
        assert_eq!(notice, None);
    }

    #[test]
    fn a_missing_file_is_an_empty_list_without_a_notice() {
        let (store, notice) = AccountStore::open_or_recover(&dir()).unwrap();
        assert!(store.list().is_empty());
        assert_eq!(notice, None);
    }

    #[test]
    fn the_one_setting_from_before_becomes_a_level_per_kind() {
        let read = |text: &str| serde_json::from_str::<Rights>(text).unwrap();
        assert_eq!(read("\"off\""), Rights::OFF);
        assert_eq!(read("\"ask\""), Rights::ASK);
        // Boeken zonder akkoord never let deleting, sending or a far-reaching change through unasked.
        assert_eq!(read("\"auto\""), Rights::AUTO);
        assert_eq!(Rights::AUTO.delete, Level::Ask);

        // An account file from before: the key was `write`.
        let dir = dir();
        fs::write(
            dir.join("accounts.json"),
            r#"[{"id":"6d2f0a50-0f0b-4a57-9d0b-0a1f6a2b3c4d","label":"Atelier Zuid","username":"lisa@atelierzuid.example",
                "store":"system","opRef":null,"administration":null,"write":"auto"}]"#,
        )
        .unwrap();
        let store = AccountStore::open(&dir).unwrap();
        assert_eq!(store.list()[0].rights, Rights::AUTO);
        // And one from before there was any setting reads nothing but.
        assert_eq!(read("{}"), Rights::OFF);
    }

    #[test]
    fn what_leaves_or_reaches_far_never_goes_without_approval() {
        let rights: Rights = serde_json::from_str(
            r#"{"change":"auto","delete":"auto","send":"auto","heavy":"auto"}"#,
        )
        .unwrap();
        assert_eq!(
            rights,
            Rights {
                change: Level::Auto,
                delete: Level::Auto,
                send: Level::Ask,
                heavy: Level::Ask
            }
        );
        // Saved and read again, the levels are the same.
        let text = serde_json::to_string(&rights).unwrap();
        assert_eq!(serde_json::from_str::<Rights>(&text).unwrap(), rights);
        assert!(Rights::OFF.read_only());
        assert!(
            !Rights {
                delete: Level::Ask,
                ..Rights::OFF
            }
            .read_only()
        );
    }

    #[test]
    fn a_tool_falls_under_one_kind() {
        assert_eq!(Kind::of("mutatie_toevoegen", false), Kind::Change);
        assert_eq!(Kind::of("relatie_wijzigen", true), Kind::Heavy);
        // Deleting and sending follow from the tool, whatever the call says.
        assert_eq!(Kind::of("archief_verwijderen", false), Kind::Delete);
        assert_eq!(Kind::of("mutatie_verwijderen", true), Kind::Delete);
        assert_eq!(Kind::of("factuur_mailen", true), Kind::Send);
        assert_eq!(Kind::of("factuur_crediteren", true), Kind::Heavy);
    }

    #[test]
    fn item_references() {
        assert!(is_item_reference("op://Werk/e-Boekhouden"));
        assert!(!is_item_reference("op://Werk/item/password"));
        assert!(!is_item_reference("Werk/item"));
        assert!(!is_item_reference("op:///item"));
    }

    /// The server has read the list. The command line takes a right away in the same file, and then a sign-in of the server writes the
    /// name of the administration: the right stays away.
    #[test]
    fn who_writes_last_puts_nothing_back() {
        let dir = dir();
        let server = AccountStore::open(&dir).unwrap();
        let mut input = system("Atelier Zuid");
        input.rights = Rights::ASK;
        let id = server.add(input).unwrap().id;
        let other = server.add(system("Studio Noord")).unwrap().id;
        let command = AccountStore::open(&dir).unwrap();
        command.set_rights(id, |_| Ok(Rights::OFF)).unwrap();
        command.remove(other).unwrap();
        server.set_administration(id, "Atelier Zuid B.V.").unwrap();
        let on_disk = AccountStore::open(&dir).unwrap().list();
        assert_eq!(on_disk.len(), 1);
        assert_eq!(on_disk[0].rights, Rights::OFF);
        assert_eq!(
            on_disk[0].administration.as_deref(),
            Some("Atelier Zuid B.V.")
        );
        assert_eq!(
            server.list(),
            on_disk,
            "and the server knows it from then on"
        );
        // A new user name says nothing of the rights either.
        server.set_rights(id, |_| Ok(Rights::ASK)).unwrap();
        let changed = command
            .use_password(id, Some("nieuw@atelierzuid.example"))
            .unwrap();
        assert_eq!(changed.rights, Rights::ASK);
        // What is set follows from what is there, and not from what this copy had.
        let seen = std::cell::Cell::new(Rights::OFF);
        command
            .set_rights(id, |now| {
                seen.set(now);
                Ok(now)
            })
            .unwrap();
        assert_eq!(seen.get(), Rights::ASK);
    }

    /// Many at once, from two copies of the list: each change is there after it.
    #[test]
    fn changes_at_one_moment_are_all_there() {
        let dir = dir();
        let stores = [
            AccountStore::open(&dir).unwrap(),
            AccountStore::open(&dir).unwrap(),
        ];
        std::thread::scope(|scope| {
            for (nth, store) in stores.iter().enumerate() {
                scope.spawn(move || {
                    for one in 0..15 {
                        store.add(system(&format!("Bedrijf {nth} {one}"))).unwrap();
                    }
                });
            }
        });
        assert_eq!(AccountStore::open(&dir).unwrap().list().len(), 30);
    }

    /// When it cannot be written, or cannot be read again, nothing changed: not in memory either.
    #[test]
    fn a_change_that_cannot_be_written_did_not_happen() {
        let dir = dir();
        let store = AccountStore::open(&dir).unwrap();
        let id = store.add(system("Atelier Zuid")).unwrap().id;
        let before = store.list();
        let path = dir.join("accounts.json");
        let good = fs::read(&path).unwrap();
        fs::write(&path, "[{").unwrap();
        assert!(
            store
                .set_rights(id, |_| Ok(Rights::ASK))
                .unwrap_err()
                .contains("beschadigd")
        );
        assert_eq!(fs::read(&path).unwrap(), b"[{", "it is left as it was");
        assert_eq!(store.list(), before);
        fs::remove_file(&path).unwrap();
        fs::create_dir_all(path.join("in")).unwrap();
        assert!(store.set_rights(id, |_| Ok(Rights::ASK)).is_err());
        assert_eq!(store.list(), before);
        fs::remove_dir_all(&path).unwrap();
        fs::write(&path, good).unwrap();
        assert!(store.set_rights(id, |_| Err("nee".into())).is_err());
        assert_eq!(store.list(), before);
        // The disk takes nothing.
        {
            use std::os::unix::fs::PermissionsExt;
            let closed =
                |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
            closed(0o500);
            // Root writes all the same.
            if fs::write(dir.join("try"), "").is_err() {
                assert!(store.set_rights(id, |_| Ok(Rights::ASK)).is_err());
                assert_eq!(store.list(), before);
            }
            closed(0o700);
        }
        // Another program holds the list: this one waits for it, and does not go on without it.
        let held = store.alone().unwrap();
        let other = AccountStore::open(&dir).unwrap();
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| other.set_rights(id, |_| Ok(Rights::ASK)));
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert!(!waits.is_finished());
            // Who only reads does not wait for it.
            assert_eq!(other.list(), before);
            drop(held);
            assert_eq!(waits.join().unwrap().unwrap().rights, Rights::ASK);
        });
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "for its user alone");
        }
    }

    /// The window was opened before the command line took the rights away. A new name saves the name.
    #[test]
    fn a_window_puts_back_only_what_was_changed_in_it() {
        let dir = dir();
        let app = AccountStore::open(&dir).unwrap();
        let mut input = system("Atelier Zuid");
        input.rights = Rights::ASK;
        let id = app.add(input.clone()).unwrap().id;
        let before = input.clone();
        let command = AccountStore::open(&dir).unwrap();
        command.set_rights(id, |_| Ok(Rights::OFF)).unwrap();
        command
            .use_password(id, Some("nieuw@atelierzuid.example"))
            .unwrap();
        let mut named = input.clone();
        named.label = "Atelier Noord".into();
        // Also when this program knows it by now.
        app.read_again().unwrap();
        let saved = app.update(id, &before, named).unwrap();
        assert_eq!(
            (saved.label.as_str(), saved.rights),
            ("Atelier Noord", Rights::OFF)
        );
        assert_eq!(saved.username, "nieuw@atelierzuid.example");
        // One right is one right.
        let mut one = input;
        one.rights.send = Level::Off;
        command.set_rights(id, |_| Ok(Rights::ASK)).unwrap();
        command
            .set_rights(id, |mut now| {
                now.heavy = Level::Off;
                Ok(now)
            })
            .unwrap();
        let saved = app.update(id, &before, one).unwrap();
        assert_eq!(
            (saved.rights.send, saved.rights.heavy, saved.rights.change),
            (Level::Off, Level::Off, Level::Ask)
        );
    }

    /// What was read is known, also when nothing came of the change.
    #[test]
    fn a_change_that_is_refused_still_learns() {
        let dir = dir();
        let server = AccountStore::open(&dir).unwrap();
        let id = server.add(system("Atelier Zuid")).unwrap().id;
        let command = AccountStore::open(&dir).unwrap();
        command.set_rights(id, |_| Ok(Rights::ASK)).unwrap();
        assert!(server.set_rights(id, |_| Err("nee".into())).is_err());
        assert_eq!(server.get(id).unwrap().rights, Rights::ASK);
        assert_eq!(server.read_again(), Ok(false));
        command.remove(id).unwrap();
        assert_eq!((server.read_again(), server.list().len()), (Ok(true), 0));
    }
}
