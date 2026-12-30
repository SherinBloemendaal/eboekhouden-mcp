//! One yes, for everything the owner says yes to in an app of their own: the statement this
//! server makes, the ticket it is kept with, the check of the signature, and the stop.
//!
//! The form is agreed between every server and the app (`contract/yes` in gideon-app). This is the part that is the same for every action
//! of this server, and knows nothing of bookkeeping. An action brings what it says ([`Says`]) and what it does. It is `src/yes.rs` of
//! mail-mcp, held to the same text and the same tests; a fault found in one is one in the other.
//!
//! 1. [`Yeses::keep`] makes the statement once, as a text, and keeps those bytes with a ticket.
//! 2. The app shows the statement and signs its bytes.
//! 3. [`Yeses::take`] has the signature checked against the bytes that were kept, by a program
//!    of root ([`Checker`]), and uses the ticket up. The action then makes what it says anew,
//!    and does it when that is the same ([`Taken::holds`]).
//!
//! Whoever carries the two is believed in nothing: the secret of the service lets a program
//! call, and every program that runs as the owner can read it.
//!
//! The stop is a file ([`stopped`]). While it says so nothing goes out of this server and no
//! yes is taken, but for the one that ends it. It counts for every EB MCP of this data folder, and
//! one that cannot be read counts as a stop.
//!
//! No yes outlives a stop, of whatever kind it is. The file has a mark that is another one after
//! each stop, and stays when the stop is over. A yes keeps the mark that was there when it was
//! asked for, and is worth nothing once there is another ([`Yeses::mark`]).

use crate::until::{Now, Until};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::Semaphore;

/// A moment in seconds since 1970, as the contract writes it.
pub fn stamp(at: u64) -> String {
    i64::try_from(at)
        .ok()
        .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
        .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

/// Now, in seconds since 1970.
fn now_s() -> u64 {
    crate::state::now_ms() / 1000
}

/// The version of the frame of a statement.
const FORMAT: u32 = 1;

/// Who does what a statement of this program says.
pub const SERVER: &str = "books";

/// The most bytes a statement has.
pub const MOST: usize = 512 * 1024;

/// How long a yes to a statement can be used at the most.
pub const LIFE: Duration = Duration::from_secs(5 * 60);

/// How many tickets are kept at once.
pub const KEPT: usize = 64;

/// The program that checks a yes for every server. It belongs to root, and so does its place.
/// Fixed here: a setting that moves it would let whoever can write one say yes.
const CHECKER: &str = "/usr/local/libexec/gideon-yes/gideon-yes";

/// How long that program may take.
const CHECK_WAIT: Duration = Duration::from_secs(5);

/// How many of it run at once. Who asks for more waits, and that counts for the time it may
/// take.
const CHECKS: usize = 4;

/// The most bytes its answer has: one short line.
const ANSWER: usize = 4 * 1024;

/// The word of an outcome for what is not the same any more.
pub const CHANGED: &str = "changed";
/// The word for a yes whose time was over before what it was for began.
pub const EXPIRED: &str = "expired";
/// The word for a yes that was asked for before a stop.
pub const STOPPED: &str = "stopped";

/// An action, with the number of the form of what it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Form {
    pub action: &'static str,
    pub form: u32,
}

/// It does nothing, and says that the yes was good.
pub const TEST: Form = Form {
    action: "test",
    form: 1,
};

/// It takes yeses again after a stop.
pub const RESUME: Form = Form {
    action: "resume",
    form: 1,
};

/// What the management of this server is asked for: taking a company away, and nothing else (`contract/manage`). It has a check and a
/// switch of its own ([`Apart`]).
pub const MANAGE: Form = Form {
    action: "manage_books",
    form: 1,
};

impl Form {
    /// As an app names what it can draw: `books/booking/1`.
    fn name(self) -> String {
        format!("{SERVER}/{}/{}", self.action, self.form)
    }

    /// The newest of these forms of an action that the app can draw. There is none for an app
    /// that did not say what it can: a server never gives a form that would leave something
    /// out.
    pub fn newest(all: &[Form], draws: &Draws) -> Result<Form, No> {
        let drawn = |form: &&Form| draws.draws.iter().flatten().any(|one| *one == form.name());
        all.iter()
            .filter(drawn)
            .max_by_key(|form| form.form)
            .copied()
            .ok_or(No::AppTooOld)
    }

    /// Whether it is prepared and taken while there is a stop.
    fn through_a_stop(action: &str) -> bool {
        [TEST.action, RESUME.action].contains(&action)
    }
}

/// What a `prepare` has to say: what the app can draw.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draws {
    #[serde(default)]
    pub draws: Option<Vec<String>>,
}

/// What a `confirm` has to say.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Given {
    ticket: String,
    device: String,
    signature: String,
}

/// What the owner is asked to say yes to: all a statement says but its ticket and its end. Two
/// that are equal are the same, whatever the order of the fields: every field counts, and text
/// is held against text character for character.
#[derive(Clone, Debug, PartialEq)]
pub struct Says {
    pub form: Form,
    /// All that has to be seen before it is done.
    pub about: Value,
    /// A fingerprint of what goes along and nobody can read, in hex.
    pub mark: Option<String>,
}

impl Says {
    /// The statement itself. This is the one place it is written, and it is written once.
    fn statement(&self, ticket: &str, until: Until) -> String {
        json!({
            "format": FORMAT,
            "action": self.form.action,
            "server": SERVER,
            "form": self.form.form,
            "ticket": ticket,
            "expires": stamp(until.stamp()),
            "about": self.about,
            "mark": self.mark,
        })
        .to_string()
    }
}

/// Why no yes is prepared or taken, before anything began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// This server takes no yes at all.
    Off,
    /// It was told to stop, or cannot tell whether it was.
    Stopped,
    /// The ticket is not one of its own, is over, or was used.
    NoApproval,
    /// The ticket was there and its time was over. It is thrown away in the same step, so nothing was done with it and nothing will be.
    Over,
    /// The check is not good, with the word of the checker when it gave one.
    Refused(Option<&'static str>),
    /// So many other yeses were being checked that this one was not looked at.
    Busy,
    /// The app can draw no form of this action this server has.
    AppTooOld,
    /// What has to be seen does not fit in a statement.
    TooLarge,
}

impl No {
    /// The status of HTTP and the word a program acts on.
    pub fn code(self) -> (u16, &'static str) {
        match self {
            No::Off => (403, "confirm_off"),
            No::Stopped => (403, "stopped"),
            No::NoApproval | No::Over => (409, "no_approval"),
            No::Refused(_) => (403, "proof_refused"),
            No::Busy => (503, "busy"),
            No::AppTooOld => (409, "app_too_old"),
            No::TooLarge => (409, "too_large"),
        }
    }

    /// More than the code says, as a word a program acts on.
    pub fn reason(self) -> Option<&'static str> {
        match self {
            No::Over => Some(OVER),
            No::Refused(why) => why,
            _ => None,
        }
    }

    pub fn says(self) -> &'static str {
        match self {
            No::Off => "Akkoord geven vanuit Gideon staat uit.",
            No::Stopped => {
                "Er is niets gebeurd: EB MCP is gestopt, of kan niet zien of dat zo is. Tot dat is opgeheven telt er geen akkoord."
            }
            No::NoApproval => {
                "Er is niets gebeurd: dit akkoord is niet voorbereid, te oud of al gebruikt. Vraag het opnieuw."
            }
            No::Over => {
                "Er is niets gebeurd: de tijd van dit akkoord is voorbij. Vraag het opnieuw."
            }
            No::Refused(_) => {
                "Er is niets gebeurd: niet is gebleken dat dit akkoord van de eigenaar is."
            }
            No::Busy => {
                "Er is niets gebeurd: EB MCP kijkt al zoveel akkoorden tegelijk na als het kan. Dit akkoord is niet gebruikt: geef het zo nog een keer."
            }
            No::AppTooOld => {
                "Er is niets voorbereid: deze app kan niet alles laten zien wat hiervoor te zien moet zijn. Werk de app bij."
            }
            No::TooLarge => {
                "Er is niets voorbereid: dit is te veel om in zijn geheel te laten zien, en er wordt niets weggelaten."
            }
        }
    }
}

/// What came of something that was begun on a yes, as one of three words. With why, as an answer
/// has it, it is [`Ended`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Came {
    Done,
    /// Surely nothing happened.
    NotDone,
    /// It is not known, and it is never tried again by itself.
    NotKnown,
}

impl Came {
    pub fn word(self) -> &'static str {
        match self {
            Came::Done => "done",
            Came::NotDone => "not_done",
            Came::NotKnown => "not_known",
        }
    }
}

/// The same with why, as a word of this server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub outcome: Came,
    pub why: Option<&'static str>,
}

impl Ended {
    pub const DONE: Ended = Ended {
        outcome: Came::Done,
        why: None,
    };
    pub const NOT_KNOWN: Ended = Ended {
        outcome: Came::NotKnown,
        why: None,
    };

    pub fn not_done(why: &'static str) -> Ended {
        Ended {
            outcome: Came::NotDone,
            why: Some(why),
        }
    }

    /// As every `confirm` answers it. No action of this server is for several things of which
    /// each can end in its own way, so there are no parts.
    pub fn body(self) -> Value {
        json!({"outcome": self.outcome.word(), "why": self.why, "parts": null})
    }
}

/// The program that tells whether a yes is the owner's. EB MCP checks no signature itself.
#[derive(Clone, Debug)]
pub struct Checker {
    /// Where it is. A test points it at a made-up one.
    pub program: PathBuf,
    /// How long it may take.
    pub wait: Duration,
}

/// What a yes to a few actions is checked with, that has a switch of its own. Each is apart from the others and from `--owner-approval`, so that the one
/// being on lets nothing through of the other.
pub struct Apart {
    /// What it is for, and nothing else.
    pub actions: &'static [&'static str],
    pub checker: Checker,
    /// Whether it is on. Looked at for each call, so who switches it off is heard at once.
    pub on: Box<dyn Fn() -> bool + Send + Sync>,
}

/// The words it has for a no.
const WHYS: [&str; 6] = ["list", "device", "may", "statement", "signature", OVER];

/// The one of them that is about the time, and comes after the signature: nobody gets this far who cannot sign.
const OVER: &str = "over";

impl Checker {
    /// The one of root.
    pub fn of_root() -> Checker {
        Checker {
            program: CHECKER.into(),
            wait: CHECK_WAIT,
        }
    }

    /// Whether the owner said yes to this statement: the name of the device they said it on,
    /// or why not.
    async fn check(
        &self,
        running: &Semaphore,
        action: &str,
        given: &Given,
        statement: &str,
    ) -> Result<String, No> {
        let question = json!({
            "action": action,
            "device": given.device,
            "signature": given.signature,
            "statement": statement,
        })
        .to_string();
        // Waiting for a place counts for the time it may take.
        let until = tokio::time::Instant::now() + self.wait;
        let Ok(Ok(_place)) = tokio::time::timeout_at(until, running.acquire()).await else {
            return Err(No::Busy);
        };
        // The others gave up at this very moment: a place that comes too late is none.
        if tokio::time::Instant::now() >= until {
            return Err(No::Busy);
        }
        match tokio::time::timeout_at(until, self.ask(question.as_bytes())).await {
            Ok(Some(line)) => heard(&line).map_err(|why| match why {
                Some(OVER) => No::Over,
                why => No::Refused(why),
            }),
            _ => Err(No::Refused(None)),
        }
    }

    /// Start it, give it the question, and hear it out. Nothing for whatever goes wrong. It is
    /// killed when nobody waits for it any more.
    async fn ask(&self, question: &[u8]) -> Option<Vec<u8>> {
        use std::process::Stdio;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut child = tokio::process::Command::new(&self.program)
            .arg("check")
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let (mut to, from) = (child.stdin.take()?, child.stdout.take()?);
        let telling = async move {
            to.write_all(question).await?;
            to.shutdown().await
        };
        let mut line = Vec::new();
        let mut from = from.take(ANSWER as u64 + 1);
        let (told, read) = tokio::join!(telling, from.read_to_end(&mut line));
        told.ok()?;
        read.ok()?;
        if line.len() > ANSWER {
            return None;
        }
        let ended = child.wait().await.ok()?;
        ended.success().then_some(line)
    }
}

/// Read the answer of the checker: one line, with these fields and no others. Anything else is
/// no.
fn heard(line: &[u8]) -> Result<String, Option<&'static str>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Good {
        good: bool,
        device: String,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Not {
        good: bool,
        why: String,
    }
    let text = std::str::from_utf8(line).map_err(|_| None)?;
    let text = text.strip_suffix('\n').unwrap_or(text);
    // A plain list of the values would be read as well, and is not of the form.
    if text.contains(['\n', '\r']) || !text.starts_with('{') {
        return Err(None);
    }
    match serde_json::from_str(text) {
        Ok(Good { good: true, device }) => return Ok(device),
        Ok(_) => return Err(None),
        Err(_) => {}
    }
    match serde_json::from_str(text) {
        Ok(Not { good: false, why }) => Err(WHYS.into_iter().find(|one| *one == why)),
        _ => Err(None),
    }
}

/// A statement that was made, as it is kept.
#[derive(Clone, Debug)]
struct Kept {
    /// What it is about, as the path of the call names it.
    thing: String,
    /// The mark of the last stop when it was made.
    mark: String,
    says: Says,
    /// The very bytes the app was given.
    statement: String,
    until: Until,
}

/// A yes that was good. Its ticket is gone.
#[derive(Clone, Debug)]
pub struct Taken {
    pub ticket: String,
    /// What the owner calls the device they said it on.
    pub device: String,
    /// A fingerprint of the signature.
    pub proof: String,
    /// When its time is over, by both clocks.
    pub until: Until,
    /// The mark of the last stop when it was asked for: what an action holds against the one of
    /// the moment, as late as it can.
    pub mark: String,
    says: Says,
    /// How many stops there had been when it was taken.
    stops: u64,
}

/// Why a yes that was good is worth nothing by the time it is to be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// Its time is over.
    Expired,
    /// What it is about is not the same any more.
    Changed,
    /// There is a stop, or there was one since it was asked for.
    Stopped,
}

impl Lost {
    pub fn word(self) -> &'static str {
        match self {
            Lost::Expired => EXPIRED,
            Lost::Changed => CHANGED,
            Lost::Stopped => STOPPED,
        }
    }
}

impl Taken {
    /// The action it was given for, and the form its statement had: what is said anew to hold
    /// against it is said in that form, also when there is a newer one by now.
    pub fn form(&self) -> Form {
        self.says.form
    }

    /// What the owner said yes to.
    pub fn about(&self) -> &Value {
        &self.says.about
    }

    /// Whether what is said now, made anew with everything as it is at this moment, is what
    /// the owner said yes to.
    pub fn holds(&self, now: &Says) -> bool {
        self.says == *now
    }

    /// Whether its time is over. An action looks at this in the same step in which it writes
    /// down that it begins.
    pub fn over(&self, now: Now) -> bool {
        self.until.is_over(now)
    }
}

/// What this server holds of yeses.
#[derive(Default)]
struct Held {
    tickets: HashMap<String, Kept>,
    /// How often it was told to stop. A yes that was taken before the last time ends no stop.
    stops: u64,
    /// The moment of a stop that could not be written down. It holds in this program for as
    /// long as that runs.
    unwritten: Option<u64>,
}

/// The yeses of one server: the statements that wait for one, in memory only, and the stop.
///
/// What looks at the disk here blocks, so it is not called on a thread that serves calls.
pub struct Yeses {
    home: PathBuf,
    /// For every action but [`MANAGE`], and then only such a yes counts.
    checker: Option<Checker>,
    /// For the actions each of them names.
    apart: Vec<Apart>,
    /// The checks that run.
    running: Semaphore,
    life: Duration,
    /// Held over the look at the stop and what is done on it, so that nothing is kept after a
    /// stop threw everything away.
    held: Mutex<Held>,
}

impl Yeses {
    /// `life` is how long a statement is good for: [`LIFE`], or less in a test.
    pub fn new(home: PathBuf, checker: Option<Checker>, life: Duration) -> Yeses {
        Yeses {
            home,
            checker,
            apart: Vec::new(),
            running: Semaphore::new(CHECKS),
            life: life.min(LIFE),
            held: Mutex::default(),
        }
    }

    /// The same, that takes a yes to what these are for as well, each when it is on.
    pub fn with_apart(self, apart: Vec<Apart>) -> Yeses {
        Yeses { apart, ..self }
    }

    /// What a yes to this action is checked with, when it is taken at all. The one place that chooses.
    fn checker_of(&self, action: &str) -> Option<&Checker> {
        let of_all = self.checker.as_ref().filter(|_| action != MANAGE.action);
        let apart = || {
            let mut on = self
                .apart
                .iter()
                .filter(|apart| apart.actions.contains(&action) && (apart.on)());
            on.next().map(|apart| &apart.checker)
        };
        of_all
            .or_else(apart)
            .filter(|checker| checker.program.is_file())
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether only such a yes counts, also while the program that checks it is not there.
    pub fn alone(&self) -> bool {
        self.checker.is_some()
    }

    /// What it was given a check of its own for.
    #[cfg(test)]
    pub fn has_apart(&self) -> Vec<&'static str> {
        self.apart
            .iter()
            .flat_map(|apart| apart.actions.iter().copied())
            .collect()
    }

    /// The same for [`MANAGE`] alone: whether its switch is on and it can be checked.
    pub fn manages(&self) -> bool {
        self.checker_of(MANAGE.action).is_some()
    }

    /// Whether a yes to a change is taken now: by either of the two switches there are for it, and never by the one of the management.
    pub fn on(&self) -> bool {
        self.checker_of(TEST.action).is_some()
    }

    fn stopped_as(&self, held: &Held) -> Stopped {
        // What is on the disk goes first. A stop this program alone knows of is one for as long as
        // the disk says that there is none.
        match (stopped(&self.home), held.unwritten) {
            (Stopped::No, Some(at)) => Stopped::At(at),
            (on_the_disk, _) => on_the_disk,
        }
    }

    /// Whether it was told to stop, as it is now.
    pub fn stopped(&self) -> Stopped {
        self.stopped_as(&self.held())
    }

    /// Whether there is a stop that could not be written down: only this program knows of it, so no command sees it, and it ends with the program.
    pub fn stopped_here_alone(&self) -> bool {
        let held = self.held();
        held.unwritten.is_some() && stopped(&self.home) == Stopped::No
    }

    /// The mark of the last stop there was, `""` when there never was one. Nothing while there
    /// is a stop, or when that cannot be told: then no yes counts at all.
    pub fn mark(&self) -> Option<String> {
        self.mark_as(&self.held())
    }

    fn mark_as(&self, held: &Held) -> Option<String> {
        match read(&self.home) {
            (Stopped::No, mark) if held.unwritten.is_none() => Some(mark),
            _ => None,
        }
    }

    /// Whether a yes that was taken still is one, to what is said now, made anew: its time is
    /// not over, it is the same, and no stop came. Everything an action has to look at before it
    /// begins is here, so that none is forgotten.
    ///
    /// It is asked in the same step in which is written down that it begins, under whatever lock
    /// that takes. It waits for nobody but the disk, so that lock may be one that blocks.
    pub fn still(&self, taken: &Taken, now: &Says) -> Result<(), Lost> {
        let held = self.held();
        if taken.over(Now::here()) {
            return Err(Lost::Expired);
        }
        if !taken.holds(now) {
            return Err(Lost::Changed);
        }
        // What goes through a stop was asked for whether there was one or not.
        if !Form::through_a_stop(taken.form().action)
            && self.mark_as(&held).as_ref() != Some(&taken.mark)
        {
            return Err(Lost::Stopped);
        }
        Ok(())
    }

    /// Whether a yes to this action is taken at all now. This comes before a look at anything
    /// that was given. Without the program there is nothing to check one with, as the status
    /// says as well.
    pub fn takes(&self, form: Form) -> Result<(), No> {
        if self.checker_of(form.action).is_none() {
            return Err(No::Off);
        }
        self.goes(form)
    }

    /// Whether a stop is in the way of this action.
    pub fn goes(&self, form: Form) -> Result<(), No> {
        if !Form::through_a_stop(form.action) && self.stopped().holds() {
            return Err(No::Stopped);
        }
        Ok(())
    }

    /// Make a statement of what is said about `thing`, and keep it with its ticket. Earlier
    /// ones about the same thing stay: the computer would else end the yes that is being given
    /// on the phone.
    pub fn keep(&self, thing: &str, says: Says) -> Result<String, No> {
        self.keep_at(thing, says, Now::here())
    }

    fn keep_at(&self, thing: &str, says: Says, now: Now) -> Result<String, No> {
        let (ticket, until) = (crate::secrets::new_token(), now.until(self.life));
        let statement = says.statement(&ticket, until);
        if statement.len() > MOST {
            return Err(No::TooLarge);
        }
        let mut held = self.held();
        let mark = match self.mark_as(&held) {
            Some(mark) => mark,
            // What goes through a stop is held against none.
            None if Form::through_a_stop(says.form.action) => String::new(),
            None => return Err(No::Stopped),
        };
        held.tickets.retain(|_, one| !one.until.is_over(now));
        // The one that ends first makes room.
        while held.tickets.len() >= KEPT {
            let first = held
                .tickets
                .iter()
                .min_by_key(|(_, one)| one.until.order())
                .map(|(ticket, _)| ticket.clone());
            first.and_then(|ticket| held.tickets.remove(&ticket));
        }
        held.tickets.insert(
            ticket,
            Kept {
                thing: thing.to_string(),
                mark,
                says,
                statement: statement.clone(),
                until,
            },
        );
        Ok(statement)
    }

    /// The statement of a ticket, when it is one of this action and this thing. One whose time is
    /// over is thrown away here, and that is said.
    fn kept(&self, action: &str, thing: &str, ticket: &str, now: Now) -> Result<String, No> {
        let mut held = self.held();
        let kept = held.tickets.get(ticket);
        let kept = kept.filter(|one| one.says.form.action == action && one.thing == thing);
        let kept = kept.ok_or(No::NoApproval)?;
        if kept.until.is_over(now) {
            held.tickets.remove(ticket);
            return Err(No::Over);
        }
        Ok(kept.statement.clone())
    }

    /// Take the yes to an action on `thing`: have it checked and use its ticket up. The ticket
    /// stays when the check is not good, or anybody could use it up. Of two calls with one
    /// ticket one gets it, and a stop in the meantime leaves none.
    ///
    /// The caller asked [`Yeses::takes`] first.
    pub async fn take(&self, action: &str, thing: &str, given: Given) -> Result<Taken, No> {
        let checker = self.checker_of(action).ok_or(No::Off)?;
        let statement = self.kept(action, thing, &given.ticket, Now::here())?;
        let checked = checker
            .check(&self.running, action, &given, &statement)
            .await;
        // Good or over, the ticket is gone. When another call took it while the program ran, or a stop, this one says nothing of what became
        // of it.
        if !matches!(checked, Ok(_) | Err(No::Over)) {
            return Err(checked.err().unwrap_or(No::NoApproval));
        }
        let mut held = self.held();
        // It took some time, and may be switched off by now. The ticket stays, as when it was off before.
        if self.checker_of(action).is_none() {
            return Err(No::Off);
        }
        let kept = held.tickets.remove(&given.ticket).ok_or(No::NoApproval)?;
        let device = checked?;
        // The program knows the clock of the machine alone, and it took some time.
        if kept.until.is_over(Now::here()) {
            return Err(No::Over);
        }
        Ok(Taken {
            proof: crate::proposals::sha256(given.signature.as_bytes()),
            ticket: given.ticket,
            device,
            until: kept.until,
            mark: kept.mark,
            says: kept.says,
            stops: held.stops,
        })
    }

    /// Stop, only while a yes is taken ([`Yeses::on`]): where nobody gives one, nobody could end the stop in Gideon either. Else nothing is done, and
    /// no ticket goes. Whether it is on is looked at under the lock in which the stop is written, and a switch is turned under that one as well
    /// ([`locked`]). So of the two one is first, and it is never both.
    pub fn stop_while_on(&self) -> Result<Result<Option<u64>, String>, No> {
        let mut held = self.held();
        let lock = locked(&self.home);
        match self.on() {
            true => Ok(self.stop_held(&mut held, lock)),
            false => Err(No::Off),
        }
    }

    /// The same whether it is on or not.
    #[cfg(test)]
    pub fn stop(&self) -> Result<Option<u64>, String> {
        let mut held = self.held();
        self.stop_held(&mut held, locked(&self.home))
    }

    /// Stop: every ticket is thrown away, and it is on the disk before this ends. The moment is
    /// the one of the first stop. When it could not be written down this program keeps to it
    /// all the same.
    ///
    /// A stop that was read and is damaged stays as it is, and has no moment: written anew it
    /// would be one a yes on the phone ends, and that one is for the administrator alone. Where
    /// it cannot be read at all, as with too many files open, nothing was found out and nothing
    /// is said to be good.
    fn stop_held(
        &self,
        held: &mut Held,
        lock: Result<crate::lock::Lock, String>,
    ) -> Result<Option<u64>, String> {
        held.tickets.clear();
        held.stops += 1;
        let before = match stopped(&self.home) {
            Stopped::Damaged => return Ok(None),
            Stopped::At(at) => Some(at),
            Stopped::No | Stopped::NotKnown => held.unwritten,
        };
        // Kept to from here on, whatever the disk does.
        held.unwritten = Some(before.unwrap_or_else(now_s));
        let put = put(&self.home, held.unwritten, lock);
        // Only when it is there to be read. That it is not sure to be on the disk is said, and
        // what is there counts and can be undone.
        if matches!(stopped(&self.home), Stopped::At(_)) {
            held.unwritten = None;
        }
        put
    }

    /// What a yes to end the stop says: which stop it is.
    pub fn resumes(&self, form: Form) -> Result<Says, NotStopped> {
        match self.stopped() {
            Stopped::At(at) => Ok(resumes(form, at)),
            Stopped::No => Err(NotStopped::Goes),
            Stopped::Damaged | Stopped::NotKnown => Err(NotStopped::NotKnown),
        }
    }

    /// End the stop the owner said yes to end, and no later one. It is off the disk before this
    /// ends.
    pub fn resume(&self, taken: &Taken) -> Ended {
        let mut held = self.held();
        if taken.over(Now::here()) {
            return Ended::not_done(EXPIRED);
        }
        let Stopped::At(at) = self.stopped_as(&held) else {
            return Ended::not_done(CHANGED);
        };
        if taken.stops != held.stops || !taken.holds(&resumes(taken.form(), at)) {
            return Ended::not_done(CHANGED);
        }
        match lift(&self.home, stopped(&self.home)) {
            Ok(true) => {
                held.unwritten = None;
                Ended::DONE
            }
            Ok(false) => Ended::not_done(CHANGED),
            Err(_) => Ended::not_done("other"),
        }
    }
}

fn resumes(form: Form, at: u64) -> Says {
    Says {
        form,
        about: json!({"stopped_at": stamp(at)}),
        mark: None,
    }
}

/// Why there is no stop to say yes to the end of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotStopped {
    /// It was not told to stop.
    Goes,
    /// It cannot be told whether it was: only the administrator undoes that.
    NotKnown,
}

/// Whether EB MCP was told to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    No,
    /// At this moment, in seconds since 1970.
    At(u64),
    /// What was written is damaged, and counts as a stop. Only the administrator ends it.
    Damaged,
    /// It cannot be read at this moment, and counts as a stop for as long as that is so.
    NotKnown,
}

impl Stopped {
    pub fn holds(self) -> bool {
        self != Stopped::No
    }
}

const FILE: &str = "stopped.json";
const LOCK: &str = "stopped.lock";

/// The version of the file of a stop.
const FILE_FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Written {
    format: u32,
    /// `null` when the stop is over. A file without it says nothing, and is no file of a stop
    /// that is over.
    #[serde(deserialize_with = "there")]
    stopped_at: Option<u64>,
    /// Another one after each stop, and after the end of one.
    mark: String,
}

/// serde takes a field that is not there for `null` otherwise.
fn there<'a, D: serde::Deserializer<'a>>(from: D) -> Result<Option<u64>, D::Error> {
    Option::deserialize(from)
}

/// Whether the EB MCP of this data folder was told to stop.
pub fn stopped(home: &Path) -> Stopped {
    read(home).0
}

/// The same, with the mark of the last stop there was. It says nothing when the file cannot be
/// read.
fn read(home: &Path) -> (Stopped, String) {
    let bytes = match std::fs::read(home.join(FILE)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return (Stopped::No, String::new());
        }
        Err(_) => return (Stopped::NotKnown, String::new()),
    };
    match serde_json::from_slice::<Written>(&bytes) {
        Ok(written) if written.format == FILE_FORMAT => (
            written.stopped_at.map_or(Stopped::No, Stopped::At),
            written.mark,
        ),
        _ => (Stopped::Damaged, String::new()),
    }
}

/// Write the file anew, with a mark nobody has seen. It is on the disk when this ends well.
fn write(home: &Path, stopped_at: Option<u64>) -> Result<(), String> {
    let written = Written {
        format: FILE_FORMAT,
        stopped_at,
        mark: uuid::Uuid::new_v4().simple().to_string(),
    };
    serde_json::to_vec(&written)
        .map_err(std::io::Error::other)
        .and_then(|bytes| crate::logstore::write_private(&home.join(FILE), &bytes))
        .map_err(|err| err.kind().to_string())
}

/// Held while a stop is written down or ended, and while a switch of the yeses is turned.
pub(crate) fn locked(home: &Path) -> Result<crate::lock::Lock, String> {
    crate::lock::Lock::on(&home.join(LOCK), Duration::from_secs(5))
        .map_err(|err| err.kind().to_string())
}

/// Write a stop down, and give its moment: the one that is there, else `at`, else now. It is
/// written again also when it is there: what was put in place may not be on the disk yet. One
/// that cannot be read is left as it is.
fn put(
    home: &Path,
    at: Option<u64>,
    lock: Result<crate::lock::Lock, String>,
) -> Result<Option<u64>, String> {
    let _lock = lock?;
    let at = match (stopped(home), at) {
        (Stopped::Damaged, _) => return Ok(None),
        (Stopped::NotKnown, _) => return Err("whether there is a stop could not be read".into()),
        (Stopped::At(there), _) => there,
        (Stopped::No, at) => at.unwrap_or_else(now_s),
    };
    write(home, Some(at)).map(|()| Some(at))
}

/// End a stop, when it still is the one that was `seen`. Whether it was. The file stays, and
/// says that there was one: a yes of before it is worth nothing.
pub fn lift(home: &Path, seen: Stopped) -> Result<bool, String> {
    let _lock = locked(home)?;
    if stopped(home) != seen {
        return Ok(false);
    }
    write(home, None).map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder that goes with the test.
    struct Home(PathBuf);

    impl Home {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("ebmcp-yes-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const LEVEL: Form = Form {
        action: "level",
        form: 1,
    };

    fn says(what: &str) -> Says {
        Says {
            form: LEVEL,
            about: json!({"what": what}),
            mark: None,
        }
    }

    fn yeses(home: &Path) -> Yeses {
        Yeses::new(home.to_path_buf(), Some(Checker::of_root()), LIFE)
    }

    fn ticket(statement: &str) -> String {
        let all: Value = serde_json::from_str(statement).unwrap();
        all["ticket"].as_str().unwrap().to_string()
    }

    fn test_says() -> Says {
        Says {
            form: TEST,
            about: json!({}),
            mark: None,
        }
    }

    /// As a good check leaves it.
    fn taken(yeses: &Yeses, says: Says, until: Until) -> Taken {
        Taken {
            ticket: "t".into(),
            device: "d".into(),
            proof: "p".into(),
            until,
            mark: String::new(),
            says,
            stops: yeses.held().stops,
        }
    }

    #[test]
    fn a_ticket_is_good_for_its_action_its_thing_and_its_time() {
        let home = Home::new();
        let yeses = yeses(home.path());
        let began = Now::at(100, 7);
        let statement = yeses.keep_at("a", says("x"), began).unwrap();
        let ticket = ticket(&statement);
        let kept = |action, thing, now| yeses.kept(action, thing, &ticket, now);
        // The very bytes the app was given.
        assert_eq!(kept("level", "a", Now::at(399, 306)), Ok(statement.clone()));
        // Of another thing or action it says nothing, and leaves it.
        let late = Now::at(400, 307);
        assert_eq!(kept("level", "b", late), Err(No::NoApproval));
        assert_eq!(kept("send", "a", late), Err(No::NoApproval));
        assert_eq!(yeses.kept("level", "a", "x", late), Err(No::NoApproval));
        assert_eq!(kept("level", "a", began), Ok(statement.clone()));
        // Over: thrown away and said, and then there is nothing to say it of.
        assert_eq!(kept("level", "a", late), Err(No::Over));
        assert_eq!(kept("level", "a", began), Err(No::NoApproval));
        let all: Value = serde_json::from_str(&statement).unwrap();
        assert_eq!(all["expires"], stamp(100 + 5 * 60));
        assert_eq!(all["server"], "books");
        assert!(ticket.len() >= 32 && ticket.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(
            ticket,
            self::ticket(&yeses.keep_at("a", says("x"), began).unwrap())
        );
    }

    /// Somebody sets the clock of the machine back while the yes is on its way, or the machine sleeps: at none of the places that look at the time it
    /// is good for longer.
    #[test]
    fn a_clock_that_is_set_back_makes_no_yes_longer() {
        let home = Home::new();
        let yeses = yeses(home.path());
        let began = Now::at(10_000, 50);
        for (now, over) in [
            (Now::at(5_000, 349), false),
            (Now::at(5_000, 350), true),
            (Now::at(10_300, 60), true),
        ] {
            let ticket = ticket(&yeses.keep_at("a", says("x"), began).unwrap());
            let kept = yeses.kept("level", "a", &ticket, now);
            assert_eq!(kept.is_err(), over, "{now:?}");
            assert_eq!(taken(&yeses, says("x"), began.until(LIFE)).over(now), over);
        }
        // What is thrown away for room goes by both as well.
        yeses.keep_at("b", says("x"), Now::at(5_000, 350)).unwrap();
        assert_eq!(yeses.held().tickets.len(), 1);
        // The one that ends first by the clock nobody sets, also when the other one says it is the last.
        let ends = |wall, gone| Now::at(wall, gone).until(LIFE).order();
        assert!(ends(9_000, 60) < ends(5_000, 61));
        assert!(ends(5_000, 60) < ends(5_001, 60));
    }

    /// The word a server gives with it, and the code the app knows already.
    #[test]
    fn over_is_said_as_no_approval_with_a_reason() {
        assert_eq!(No::Over.code(), (409, "no_approval"));
        assert_eq!(No::Over.reason(), Some("over"));
        assert_eq!(No::NoApproval.code(), (409, "no_approval"));
        assert_eq!(No::NoApproval.reason(), None);
        assert_eq!(No::Refused(Some("may")).reason(), Some("may"));
        assert_eq!(No::Refused(None).reason(), None);
        assert_eq!(
            heard(b"{\"good\":false,\"why\":\"over\"}\n"),
            Err(Some(OVER))
        );
    }

    #[test]
    fn so_many_tickets_are_kept_and_the_one_that_ends_first_makes_room() {
        let home = Home::new();
        let yeses = yeses(home.path());
        // The second ends first, and is not the oldest one.
        let at = |n: u64| if n == 1 { 1_000 } else { 1_001 + n };
        let all: Vec<String> = (0..=KEPT as u64)
            .map(|n| {
                ticket(
                    &yeses
                        .keep_at("a", says("x"), Now::at(at(n), at(n)))
                        .unwrap(),
                )
            })
            .collect();
        assert_eq!(yeses.held().tickets.len(), KEPT);
        for (n, ticket) in all.iter().enumerate() {
            let there = yeses
                .kept("level", "a", ticket, Now::at(1_100, 1_100))
                .is_ok();
            assert_eq!(there, n != 1, "{n}");
        }
        // The ones whose time is over go by themselves.
        yeses
            .keep_at("a", says("x"), Now::at(5_000, 5_000))
            .unwrap();
        assert_eq!(yeses.held().tickets.len(), 1);
    }

    #[test]
    fn a_statement_that_does_not_fit_is_none() {
        let home = Home::new();
        let yeses = yeses(home.path());
        let bare = yeses.keep("a", says("")).unwrap().len();
        let fits = yeses.keep("a", says(&"x".repeat(MOST - bare))).unwrap();
        assert_eq!(fits.len(), MOST);
        let more = yeses.keep("a", says(&"x".repeat(MOST - bare + 1)));
        assert_eq!(more, Err(No::TooLarge));
    }

    #[test]
    fn the_newest_form_the_app_can_draw_is_given() {
        let of = |form| Form {
            action: "level",
            form,
        };
        let all = [of(3), of(4)];
        let newest = |draws: Value| Form::newest(&all, &serde_json::from_value(draws).unwrap());
        assert_eq!(
            newest(json!({"draws": ["books/level/3", "books/level/4", "books/level/5"]})),
            Ok(of(4))
        );
        assert_eq!(newest(json!({"draws": ["books/level/3"]})), Ok(of(3)));
        for draws in [
            json!({}),
            json!({"draws": null}),
            json!({"draws": []}),
            json!({"draws": ["books/level/2", "mail/level/4", "books/send/4", "level/4", "books/level/4 "]}),
        ] {
            assert_eq!(newest(draws.clone()), Err(No::AppTooOld), "{draws}");
        }
    }

    #[test]
    fn whatever_is_no_line_of_the_form_is_no() {
        assert_eq!(heard(b"{\"good\":true,\"device\":\"x\"}\n"), Ok("x".into()));
        // As contract/yes of gideon-app names them.
        for why in ["list", "device", "may", "statement", "signature", "over"] {
            let line = format!("{{\"good\": false, \"why\": \"{why}\"}}");
            assert_eq!(heard(line.as_bytes()), Err(Some(why)));
        }
        for line in [
            "",
            "\n",
            "true",
            "{}",
            "{\"good\":true}",
            "{\"good\":\"true\",\"device\":\"x\"}",
            "{\"good\":1,\"device\":\"x\"}",
            "{\"good\":true,\"device\":null}",
            "{\"good\":false,\"device\":\"x\"}",
            "{\"good\":true,\"why\":\"list\"}",
            "{\"good\":false,\"why\":\"later\"}",
            "{\"good\":true,\"why\":\"over\"}",
            "{\"good\":true,\"device\":\"x\",\"why\":\"list\"}",
            "{\"good\":true,\"device\":\"x\",\"also\":1}",
            "{\"good\":false,\"good\":true,\"device\":\"x\"}",
            "{\"Good\":true,\"device\":\"x\"}",
            "[true,\"x\"]",
            " {\"good\":true,\"device\":\"x\"}",
            "{\"good\":true,\"device\":\"x\"}\n\n",
            "{\"good\":true,\"device\":\"x\"}\r\n",
            "{\"good\":true,\n\"device\":\"x\"}\n",
            "{\"good\":true,\"device\":\"x\"}{\"good\":true,\"device\":\"x\"}\n",
            "{\"good\":true,\"device\":\"x\"}\n{\"good\":true,\"device\":\"x\"}\n",
            "{\"good\":true,\"device\":\"x\"} yes\n",
        ] {
            assert_eq!(heard(line.as_bytes()), Err(None), "{line:?}");
        }
        assert_eq!(heard(b"{\"good\":true,\"device\":\"\xff\"}"), Err(None));
    }

    /// So many are being checked that this one gets no place in time. It is not said to be no yes of the owner, and its ticket stays.
    #[tokio::test]
    async fn one_that_gets_no_place_is_not_refused() {
        let home = Home::new();
        let checker = Checker {
            program: "/bin/cat".into(),
            wait: Duration::from_millis(50),
        };
        let yeses = Yeses::new(home.path().into(), Some(checker), LIFE);
        let statement = yeses.keep("x", test_says()).unwrap();
        let ticket = serde_json::from_str::<Value>(&statement).unwrap()["ticket"].clone();
        let given: Given =
            serde_json::from_value(json!({"ticket": ticket, "device": "d", "signature": "s"}))
                .unwrap();
        let all = yeses.running.acquire_many(CHECKS as u32).await.unwrap();
        let taken = yeses.take(TEST.action, "x", given.clone()).await;
        assert_eq!(taken.map(|_| ()), Err(No::Busy));
        drop(all);
        let taken = yeses.take(TEST.action, "x", given).await;
        assert_eq!(taken.map(|_| ()), Err(No::Refused(None)), "looked at now");
    }

    /// Each switch is for its own actions: with the one nothing is taken that is of the other, whichever of the three are on.
    #[tokio::test]
    async fn each_switch_is_apart_from_the_others() {
        let home = Home::new();
        // `cat` gives no word of a checker: what gets that far was looked at, and is refused.
        let checker = || Checker {
            program: "/bin/cat".into(),
            wait: Duration::from_secs(5),
        };
        let on = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let given = |statement: &str| -> Given {
            let ticket = serde_json::from_str::<Value>(statement).unwrap()["ticket"].clone();
            serde_json::from_value(json!({"ticket": ticket, "device": "d", "signature": "s"}))
                .unwrap()
        };
        let others = [
            TEST,
            RESUME,
            crate::owner::right::RIGHT,
            crate::owner::booking::BOOKING,
        ];
        const BESIDE: &[&str] = &["booking", "test", "resume"];
        for which in 0..8 {
            let [all, management, beside] = [1, 2, 4].map(|bit| which & bit != 0);
            let apart = |actions| {
                let switch = on.clone();
                Apart {
                    actions,
                    checker: checker(),
                    on: Box::new(move || switch.load(std::sync::atomic::Ordering::SeqCst)),
                }
            };
            let mut switches = Vec::new();
            switches.extend(beside.then(|| apart(BESIDE)));
            switches.extend(management.then(|| apart(&[MANAGE.action])));
            let yeses =
                Yeses::new(home.path().into(), all.then(checker), LIFE).with_apart(switches);
            assert_eq!((yeses.on(), yeses.alone()), (all || beside, all));
            for (form, taken) in others
                .map(|form| (form, all || beside && BESIDE.contains(&form.action)))
                .into_iter()
                .chain([(MANAGE, management)])
            {
                let expect = if taken { Ok(()) } else { Err(No::Off) };
                assert_eq!(yeses.takes(form), expect, "{form:?} {which}");
                let says = Says {
                    form,
                    ..test_says()
                };
                let statement = yeses.keep("x", says).unwrap();
                let came = yeses.take(form.action, "x", given(&statement)).await;
                let looked_at = if taken { No::Refused(None) } else { No::Off };
                assert_eq!(came.map(|_| ()), Err(looked_at), "{form:?} {which}");
                // Nor is a ticket of the one good for the other.
                for other in others
                    .into_iter()
                    .chain([MANAGE])
                    .filter(|other| *other != form)
                {
                    let came = yeses.take(other.action, "x", given(&statement)).await;
                    assert!(
                        matches!(came, Err(No::Off | No::NoApproval)),
                        "{form:?} as {other:?}"
                    );
                }
            }
            if management {
                on.store(false, std::sync::atomic::Ordering::SeqCst);
                assert_eq!(
                    yeses.takes(MANAGE),
                    Err(No::Off),
                    "switched off while it runs"
                );
                on.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    /// A stop and the switch that goes off at the same moment: one of them is first. The stop holds the lock from its look at the switch until it is written,
    /// so the switch cannot go off in between; and one that went off first leaves no stop, and every ticket.
    #[test]
    fn a_stop_and_a_switch_that_goes_off_do_not_cross() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        let home = Home::new();
        let on = Arc::new(AtomicBool::new(true));
        // At the look somebody turns it off, as the command does: under the lock.
        let turned = Arc::new(Mutex::new(None));
        let (is_on, turns, at) = (on.clone(), turned.clone(), home.path().to_owned());
        let look = move || {
            let was = is_on.load(SeqCst);
            let mut turns = turns.lock().unwrap();
            if was && turns.is_none() {
                let (switch, at) = (is_on.clone(), at.clone());
                *turns = Some(std::thread::spawn(move || {
                    let _turning = locked(&at).unwrap();
                    // What the command finds: a stop that is written, whole.
                    let there = stopped(&at);
                    switch.store(false, SeqCst);
                    there
                }));
                // Long enough for it to go off, if nothing held it.
                std::thread::sleep(Duration::from_millis(200));
                assert!(is_on.load(SeqCst), "it went off in the middle of a stop");
            }
            was
        };
        let checker = Checker {
            program: "/bin/cat".into(),
            wait: Duration::from_secs(5),
        };
        let apart = Apart {
            actions: &["booking", "test", "resume"],
            checker,
            on: Box::new(look),
        };
        let yeses = Yeses::new(home.path().into(), None, LIFE).with_apart(vec![apart]);
        let kept = |yeses: &Yeses| yeses.held().tickets.len();
        yeses.keep("x", test_says()).unwrap();
        // The stop is first: it stands, and the switch goes off after it.
        let at = yeses.stop_while_on().unwrap().unwrap().unwrap();
        let found = turned.lock().unwrap().take().unwrap().join().unwrap();
        assert_eq!(found, Stopped::At(at));
        assert_eq!(
            (yeses.on(), yeses.stopped(), kept(&yeses)),
            (false, Stopped::At(at), 0)
        );
        // It went off first: nothing is stopped.
        assert_eq!(lift(home.path(), Stopped::At(at)), Ok(true));
        yeses.keep("x", test_says()).unwrap();
        let before = std::fs::read(home.path().join(FILE)).unwrap();
        assert_eq!(yeses.stop_while_on().map(|_| ()), Err(No::Off));
        assert_eq!(std::fs::read(home.path().join(FILE)).unwrap(), before);
        assert_eq!((yeses.stopped(), kept(&yeses)), (Stopped::No, 1));
    }

    /// The program and its time are fixed.
    #[test]
    fn the_checker_is_the_one_of_root() {
        let checker = Checker::of_root();
        assert_eq!(
            checker.program,
            Path::new("/usr/local/libexec/gideon-yes/gideon-yes")
        );
        assert_eq!(checker.wait, Duration::from_secs(5));
    }

    #[test]
    fn a_stop_is_there_until_it_is_ended_and_keeps_its_first_moment() {
        let home = Home::new();
        let yeses = yeses(home.path());
        assert_eq!(stopped(home.path()), Stopped::No);
        let at = yeses.stop().unwrap().unwrap();
        assert_eq!(stopped(home.path()), Stopped::At(at));
        // A moment of before, as a second stop finds it.
        std::fs::write(
            home.path().join(FILE),
            br#"{"format": 1, "stopped_at": 100, "mark": "x"}"#,
        )
        .unwrap();
        assert_eq!(yeses.stop(), Ok(Some(100)));
        assert_eq!(yeses.keep("a", says("x")), Err(No::Stopped));
        assert_eq!(yeses.goes(LEVEL), Err(No::Stopped));
        assert_eq!((yeses.goes(TEST), yeses.goes(RESUME)), (Ok(()), Ok(())));
        // Another server of this home hears it as well, and one that starts later.
        assert_eq!(self::yeses(home.path()).stopped(), Stopped::At(100));
        assert_eq!(lift(home.path(), Stopped::At(99)), Ok(false));
        assert_eq!(lift(home.path(), Stopped::At(100)), Ok(true));
        assert_eq!(yeses.stopped(), Stopped::No);
        yeses.keep("a", says("x")).unwrap();
    }

    #[test]
    fn a_stop_that_cannot_be_read_counts_and_the_administrator_ends_it() {
        for damaged in [
            "",
            "{",
            "{}",
            r#"{"format": 2, "stopped_at": null, "mark": "x"}"#,
            // It does not say that the stop is over.
            r#"{"format": 1, "mark": "x"}"#,
            r#"{"format": 1, "stopped_at": null}"#,
        ] {
            let home = Home::new();
            let yeses = yeses(home.path());
            std::fs::write(home.path().join(FILE), damaged).unwrap();
            assert_eq!(yeses.stopped(), Stopped::Damaged, "{damaged}");
            assert_eq!(yeses.keep("a", says("x")), Err(No::Stopped));
            assert_eq!(yeses.resumes(RESUME), Err(NotStopped::NotKnown));
            // Told once more it stays what it is, or a yes on the phone would end it.
            yeses.keep("", test_says()).unwrap();
            assert_eq!(yeses.stop(), Ok(None));
            assert!(yeses.held().tickets.is_empty());
            let left = std::fs::read_to_string(home.path().join(FILE)).unwrap();
            assert_eq!(left, damaged);
            assert_eq!(yeses.resumes(RESUME), Err(NotStopped::NotKnown));
            assert_eq!(lift(home.path(), Stopped::Damaged), Ok(true));
            assert_eq!(yeses.stopped(), Stopped::No);
        }
    }

    /// A yes keeps the mark of when it was asked for. No stop leaves it as it was, also not in
    /// the same second, after a restart, or when the stop could not be read.
    #[test]
    fn the_mark_is_another_one_after_every_stop() {
        let home = Home::new();
        let first = yeses(home.path());
        assert_eq!(first.mark().as_deref(), Some(""));
        let mut seen = vec![String::new()];
        for unreadable in [false, false, true] {
            let yeses = yeses(home.path());
            let at = Stopped::At(yeses.stop().unwrap().unwrap());
            if unreadable {
                std::fs::write(home.path().join(FILE), b"{").unwrap();
            }
            assert_eq!(yeses.mark(), None);
            let there = if unreadable { Stopped::Damaged } else { at };
            assert_eq!(lift(home.path(), there), Ok(true));
            let mark = self::yeses(home.path()).mark().unwrap();
            assert!(!seen.contains(&mark), "{seen:?} {mark}");
            assert_eq!(first.mark(), Some(mark.clone()));
            seen.push(mark);
        }
        // One this program alone knows of is a stop as well.
        first.held().unwritten = Some(100);
        assert_eq!(first.mark(), None);
    }

    /// The disk cannot be written: that is said, and nothing goes on all the same.
    #[test]
    fn a_stop_that_could_not_be_written_down_holds_for_as_long_as_it_runs() {
        let home = Home::new();
        let yeses = yeses(home.path());
        yeses.keep("a", says("x")).unwrap();
        // A folder in the place of the lock: it cannot be opened, whoever asks.
        std::fs::create_dir(home.path().join(LOCK)).unwrap();
        yeses.stop().unwrap_err();
        assert_eq!(stopped(home.path()), Stopped::No);
        let Stopped::At(at) = yeses.stopped() else {
            panic!("it goes on");
        };
        assert!(yeses.held().tickets.is_empty());
        assert_eq!(yeses.keep("a", says("x")), Err(No::Stopped));
        // Asked again, it is written with its first moment.
        std::fs::remove_dir(home.path().join(LOCK)).unwrap();
        assert_eq!(yeses.stop(), Ok(Some(at)));
        assert_eq!(stopped(home.path()), Stopped::At(at));
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(home.path().join(FILE)).unwrap();
            assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(lift(home.path(), Stopped::At(at)), Ok(true));
        assert_eq!(yeses.stopped(), Stopped::No);
    }

    /// The file cannot even be opened, as with too many open files. That is no damaged stop: it is
    /// not answered as good, and this program keeps to it also when the file can be read again
    /// and says that there was none.
    #[test]
    fn a_stop_while_nothing_can_be_read_is_not_said_to_be_good() {
        let home = Home::new();
        let yeses = yeses(home.path());
        yeses.keep("a", says("x")).unwrap();
        // A folder there can be found, and not read as a file, whoever asks.
        std::fs::create_dir(home.path().join(FILE)).unwrap();
        assert_eq!(stopped(home.path()), Stopped::NotKnown);
        yeses.stop().unwrap_err();
        assert!(yeses.held().tickets.is_empty());
        std::fs::remove_dir(home.path().join(FILE)).unwrap();
        assert_eq!(stopped(home.path()), Stopped::No);
        assert!(yeses.stopped().holds());
        assert_eq!((yeses.mark(), yeses.goes(LEVEL)), (None, Err(No::Stopped)));
        // Asked once more it is written, and is one like any other.
        let at = yeses.stop().unwrap().unwrap();
        assert_eq!(stopped(home.path()), Stopped::At(at));
        assert_eq!(lift(home.path(), Stopped::At(at)), Ok(true));
        assert_eq!(yeses.stopped(), Stopped::No);
    }

    #[test]
    fn a_yes_ends_the_stop_it_was_given_for_and_no_other() {
        let home = Home::new();
        let yeses = yeses(home.path());
        assert_eq!(yeses.resumes(RESUME), Err(NotStopped::Goes));
        yeses.stop().unwrap();
        let far = Now::here().until(LIFE);
        let given = taken(&yeses, yeses.resumes(RESUME).unwrap(), far);
        // Its time is over.
        let late = taken(
            &yeses,
            yeses.resumes(RESUME).unwrap(),
            Now::here().until(Duration::ZERO),
        );
        assert_eq!(yeses.resume(&late), Ended::not_done(EXPIRED));
        // Of another moment.
        let other = taken(&yeses, resumes(RESUME, 5), far);
        assert_eq!(yeses.resume(&other), Ended::not_done(CHANGED));
        // Told to stop once more since, which has the same moment.
        yeses.stop().unwrap();
        assert_eq!(yeses.resume(&given), Ended::not_done(CHANGED));
        assert!(yeses.stopped().holds());
        let given = taken(&yeses, yeses.resumes(RESUME).unwrap(), far);
        assert_eq!(yeses.resume(&given), Ended::DONE);
        assert_eq!(stopped(home.path()), Stopped::No);
        // There is none any more.
        assert_eq!(yeses.resume(&given), Ended::not_done(CHANGED));
    }

    /// The three things every action has to look at before it begins.
    #[test]
    fn a_yes_that_was_taken_is_lost_by_its_time_a_change_and_a_stop() {
        let home = Home::new();
        let yeses = yeses(home.path());
        let of = |says: &Says, until| taken(&yeses, says.clone(), until);
        let (now, far) = (Now::here().until(Duration::ZERO), Now::here().until(LIFE));
        assert_eq!(yeses.still(&of(&says("x"), far), &says("x")), Ok(()));
        assert_eq!(
            yeses.still(&of(&says("x"), now), &says("x")),
            Err(Lost::Expired)
        );
        assert_eq!(
            yeses.still(&of(&says("x"), far), &says("y")),
            Err(Lost::Changed)
        );
        // During a stop and after it. A test goes on through both.
        let before = of(&says("x"), far);
        let test = of(&test_says(), far);
        yeses.stop().unwrap();
        assert_eq!(yeses.still(&before, &says("x")), Err(Lost::Stopped));
        assert_eq!(yeses.still(&test, &test_says()), Ok(()));
        lift(home.path(), stopped(home.path())).unwrap();
        assert_eq!(yeses.still(&before, &says("x")), Err(Lost::Stopped));
        assert_eq!(yeses.still(&test, &test_says()), Ok(()));
    }

    #[test]
    fn how_it_ended_reads_as_the_app_reads_it() {
        assert_eq!(
            Ended::not_done(CHANGED).body(),
            json!({"outcome": "not_done", "why": "changed", "parts": null})
        );
        assert_eq!(stamp(0), "1970-01-01T00:00:00Z");
    }
}
