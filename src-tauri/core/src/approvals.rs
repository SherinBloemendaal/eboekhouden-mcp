//! Changes AI clients asked for: the ones that wait for the user's word, and the history of all of them.
//!
//! A tool that would change an account's books puts its proposal here (`ask`) and its MCP call answers that
//! the change waits (tools.rs, `write_tool`): at once, or, with Wacht op akkoord in de aanroep on, only when the
//! user did not answer within the set time; an answer before that gives the call the outcome itself. No task
//! waits with it: what is kept is what it takes to run the tool again (`Kept`). A yes makes the tool run anew up
//! to the point where it was put up, and only when that builds the very same does its request go to
//! e-Boekhouden (again.rs). When it builds something else, nothing goes out: the proposal goes on waiting as its
//! next revision and says what differs (`Stopped`). A yes is for one revision, the one that was shown.
//!
//! A proposal waits until the user answers, the account is removed or set to read-only (refused), the
//! account's sign-in details change, or `WAITS` has passed (lapsed). It outlives the program: each has a file
//! of its own (proposals.rs), and a change that ran when EB MCP stopped comes back as `Unknown`.
//!
//! Every proposal stays in the history once it is answered, with what was asked, the request body, the tool
//! and its arguments, the client, the account, the times, the decision (and whether the user gave it to all
//! waiting proposals at once), the app version and the outcome. A
//! change an "auto" account made without asking is recorded too (decision `auto`), so the history is the
//! full record of what AI clients changed. The history is kept in a gzip file in the app's config folder
//! (`history_file`, written through logstore.rs as the request log is), at most `CAPACITY` records. Values
//! under keys that look like a password, token, cookie or session key are masked before they are kept.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::clock::{self, DAY};
use crate::ebapi::Unread;
use crate::facts::Facts;
use crate::hidden;
use crate::logstore;
use crate::proposals::{self, Folder, NotOpen, Saved, State};
use crate::readable;
use crate::reqlog::{APP_VERSION, MASK, Outcome, RequestLog, shorten, without_pay_links};
use crate::state::now_ms;
use crate::statement::{Giver, ReadBefore, Sheet, Statement};
use crate::tools::CHAT_APPROVAL_MAX;
use crate::until::{Now, Until};
use crate::words::{Said, Words, figures, message, theirs};
use crate::write::Soort;

/// How long a change that ended `onbekend` counts as one that may have come through: the same change asks again.
pub const RECENT: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);
/// How long a proposal waits for the user.
pub const WAITS: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);
/// How long the question of a proposal rests after the first time it was put to the user.
const REST_MS: u64 = 5_000;

/// How long it rests at most, however often it was put.
const LONGEST_REST: std::time::Duration = std::time::Duration::from_secs(60);

/// How long after the last change of a group another one still belongs to it.
const GROUPED: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// After this long nobody counts any more how often a question was put.
const FORGOTTEN: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// How far the number of a file can be past what the history knows: a history that was lost starts at 1 again. A number
/// further on is not of this program, and to count on from it could come to an end.
const FAR: u64 = 1_000_000;
/// How many records the history keeps. Older answered ones go first; waiting and running ones stay.
pub const CAPACITY: usize = 2000;
/// How many proposals can wait for one company: far more than anybody answers, and a stop for a client that goes on asking.
pub const MOST_WAITING: usize = 500;
/// The shortest time the history is kept whole, whatever the settings say, in days. What prevents that a thing is done twice needs
/// two weeks: a proposal waits a week, and is held against what went out in the week before it was asked. And a clock can be
/// a week ahead before it has to prove itself (clock.rs).
pub const LEAST_DAYS: u32 = 30;
/// How the user said yes other than in EB MCP's own windows; behind it stands in which client, and in the chat his words.
pub const BY_QUESTION: &str = "Akkoord via de vraag in";
pub const IN_THE_CHAT: &str = "Akkoord in de chat via";
/// The format of the history file. A file with another number is not read.
pub const FORMAT: u32 = 1;
/// The format of the lines of an export.
const EXPORT_FORMAT: u32 = 1;

/// What the sheet of a statement says when a change was made on it as it was before.
const SHEET_CHANGED: &str = "Dit voorstel is intussen veranderd; je wijziging is niet gedaan. Kijk wat er nu staat en doe haar dan opnieuw.";

/// Why nothing was changed, in the words the AI client and the user read.
pub const REFUSED_BY_USER: &str =
    "De gebruiker heeft dit geweigerd in EB MCP. Er is niets gewijzigd.";
/// The same through Gideon, the app of the owner.
pub const REFUSED_IN_GIDEON: &str =
    "De gebruiker heeft dit geweigerd in Gideon. Er is niets gewijzigd.";
/// The user said no to the question his AI client showed him.
pub const CLIENT_DECLINED: &str = "De gebruiker heeft dit geweigerd in de vraag om akkoord. Er is niets gewijzigd. Probeer het niet opnieuw of op een andere manier.";
pub const REFUSED_ACCOUNT_GONE: &str =
    "Het account is uit EB MCP verwijderd voordat de gebruiker antwoordde. Er is niets gewijzigd.";
pub const REFUSED_READ_ONLY: &str = "Schrijven is voor dit account uitgezet voordat de gebruiker antwoordde. Er is niets gewijzigd.";
/// The refusal for what waited when the user turned one kind of change off ("verwijderen", "versturen").
pub fn refused_turned_off(kind: &str) -> String {
    let mut name = kind.to_owned();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    format!(
        "{name} is voor dit account uitgezet voordat de gebruiker antwoordde. Er is niets gewijzigd."
    )
}
/// The refusal for what waited when its kind of change was turned off: all writing, or that kind alone.
pub fn turned_off(rights: crate::accounts::Rights, kind: crate::accounts::Kind) -> String {
    if rights.read_only() {
        REFUSED_READ_ONLY.into()
    } else {
        refused_turned_off(kind.name())
    }
}
pub const LAPSED_ACCOUNT_CHANGED: &str = "De inloggegevens van het account zijn gewijzigd voordat de gebruiker antwoordde; het voorstel is vervallen. Er is niets gewijzigd.";
const LAPSED_OLD_LOGIN: &str = "Bij dit oudere voorstel kan EB MCP niet meer nagaan met welke gebruikersnaam de server was ingelogd. Het voorstel is vervallen. Er is niets gewijzigd. Vraag de wijziging opnieuw aan als die nog nodig is.";
/// The same of a change that had its yes, or needed none, before it left.
pub const REFUSED_ACCOUNT_CHANGED: &str = "De inloggegevens van dit account zijn intussen gewijzigd, dus dit kan nu een andere administratie zijn. Er is niets gewijzigd. Is de wijziging nog nodig, vraag haar dan opnieuw aan.";
pub const LAPSED_RESTART: &str = "EB MCP is opnieuw gestart voordat de gebruiker antwoordde; het voorstel is vervallen. Er is niets gewijzigd.";
pub const LAPSED_EXPIRED: &str = "Dit voorstel wachtte een week zonder antwoord en is vervallen. Er is niets gewijzigd. Is de wijziging nog nodig, vraag haar dan opnieuw aan.";
pub const LAPSED_COPY: &str = "Precies deze wijziging wacht al in een ander voorstel; dit bestand was er een kopie van en telt niet. Er is niets gewijzigd.";
pub const LAPSED_OLD_WORDS: &str = "Dit voorstel is van een oudere EB MCP, die niet liet zien welke woorden erin van een ander zijn; het is vervallen. Er is niets gewijzigd. Is de wijziging nog nodig, vraag haar dan opnieuw aan.";
/// The wording of the proposals of this version: what somebody else wrote is fenced (words.rs). One of another wording is not asked any
/// more: nobody can tell afterwards which of its words are whose.
const WORDS: u32 = 1;
pub const LAPSED_DAMAGED: &str = "EB MCP kon dit voorstel na een herstart niet meer lezen; het is vervallen. Er is niets gewijzigd.";
/// Why the outcome of a change is not known: EB MCP stopped between its request and the answer.
pub const STOPPED_WHILE_RUNNING: &str = "EB MCP stopte terwijl deze wijziging liep";

/// One line of a proposal: what will be set and to what, in words the user knows from e-Boekhouden.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub label: Words,
    pub value: Words,
}

/// A line of a proposal. What somebody else wrote stands in it only through `words::theirs`.
pub fn line(label: impl Said, value: impl Said) -> Line {
    Line {
        label: label.words(),
        value: value.words(),
    }
}

/// What a tool wants to do, as the user sees it before deciding.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub id: u64,
    pub account_id: Uuid,
    pub account: String,
    /// The AI client that asked ("Claude", "Cursor").
    pub client: String,
    pub tool: String,
    /// "Mutatie toevoegen: Geld uitgegeven", "Factuur F00012 verwijderen".
    pub title: Words,
    pub lines: Vec<Line>,
    /// Anything but adding and changing (deleting, sending, what reaches far): shown as such. With the tool it
    /// says which kind of change this is (`accounts::Kind::of`).
    pub danger: bool,
    pub asked_at: u64,
    /// The file the change sends along (an upload to the digitaal archief), for its preview on Akkoord.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<Attachment>,
    /// The statement the change reads in (`afschrift_inlezen`): its name and how many lines go along. The
    /// lines themselves the sheet asks for (`Approvals::statement`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statement: Option<crate::statement::Info>,
    /// Which version of the proposal this is. It goes up with everything that changes in it: what the user sets
    /// on the sheet of a statement, and what turns out to be different in e-Boekhouden. A yes names it.
    #[serde(default = "first_revision")]
    pub revision: u64,
    /// Why it cannot go through as it was shown before: what the last look found (again.rs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Stopped>,
    /// What the AI client calls the work this belongs to. Nothing checks it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// The same for the changes a client asked together, of one company. It groups, and proves nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    /// Until when it waits for the user. `None` for a change that asked nothing, and from before 0.10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
}

impl Proposal {
    /// A statement the owner gave in Gideon, and no AI client.
    pub fn is_of_the_owner(&self) -> bool {
        let of = |statement: &crate::statement::Info| statement.giver == Giver::Owner;
        self.statement.as_ref().is_some_and(of)
    }
}

fn first_revision() -> u64 {
    1
}

/// What a look at a waiting proposal found: it is not any more what was shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stopped {
    pub why: Why,
    pub at: u64,
    /// The mutation that is there already, when exactly one fits the bank line (`Why::AlreadyBooked`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation: Option<Booked>,
    /// What was shown and what it is now, only what differs.
    pub differs: Vec<Differs>,
    /// The user saw the version it differs from, since there was a yes to it.
    #[serde(default)]
    pub seen: bool,
    /// It could not be made anew, so the proposal is still what it was before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub before: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// The bank line is not among the unprocessed ones any more.
    AlreadyBooked,
    Changed,
}

/// A mutation that seems to be the booking of a bank line: the only one of its day with its amount.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Booked {
    pub number: u64,
    /// `YYYY-MM-DD`.
    pub day: String,
    /// Whole cents, as text.
    pub total: String,
}

/// One thing that is not what was shown: was and now, or a sentence when it cannot be said that way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Differs {
    pub label: Words,
    pub was: Option<Words>,
    pub now: Option<Words>,
    pub text: Option<Words>,
    /// `was` and `now` are amounts as this program writes them ("1.284,29"), and not words that look like one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub amounts: bool,
}

/// How many things that differ the one sentence names.
const NAMED: usize = 3;

/// How long a value in it is at most, in characters.
const IN_A_SENTENCE: usize = 80;

impl Differs {
    /// "totaal van de factuur (was 121,00, is nu 108,90)": the label is the way to it, from the outside in.
    fn words(&self) -> Words {
        if let Some(text) = &self.text {
            return text.clone();
        }
        let way = self.label.from_the_inside_out();
        // A whole message or a whole line of an invoice is no part of a sentence, and is not cut either: it stands in the
        // lines of the proposal.
        let long = |value: &Option<Words>| {
            value
                .as_ref()
                .is_some_and(|v| v.chars().count() > IN_A_SENTENCE)
        };
        if long(&self.was) || long(&self.now) {
            return ours!("{} (te lang voor hier; het staat in het voorstel)", way);
        }
        let was = self.was.as_ref();
        let now = self.now.as_ref();
        ours!(
            "{} ({}, {})",
            way,
            was.map_or("stond er niet".words(), |was| ours!("was {}", was)),
            now.map_or("staat er niet meer".words(), |now| ours!("is nu {}", now)),
        )
    }
}

impl Proposal {
    /// Why a proposal that had a yes still waits, in one sentence an AI client can pass on to its owner.
    /// `None` for one that just waits.
    pub fn why_it_waits(&self) -> Option<Words> {
        let not_sent =
            |why: Words| ours!("Niet uitgevoerd: {}. Het gaat om: {}", why, self.title).one_line();
        let Some(stopped) = &self.stopped else {
            let said = |label: &str| self.lines.iter().find(|l| l.label == label);
            if let Some(tried) = said(NOT_LOOKED) {
                return Some(not_sent(tried.value.clone()));
            }
            let there = said(DONE_ALREADY).or_else(|| said(TRIED_BEFORE))?;
            let there = there.value.with('\n', ". ");
            let said = ours!(
                "Nog niet uitgevoerd: {}. Het gaat om: {}",
                there,
                self.title
            );
            return Some(said.one_line());
        };
        Some(not_sent(match (stopped.why, &stopped.mutation) {
            (Why::AlreadyBooked, Some(m)) => ours!(
                "de bankregel is intussen al geboekt, waarschijnlijk als mutatie {}",
                m.number
            ),
            (Why::AlreadyBooked, None) => {
                "de bankregel is intussen al geboekt of verwijderd".words()
            }
            (Why::Changed, _) => {
                // The total of an invoice is a line of the proposal and a field of the invoice: in one sentence it is one thing.
                let mut one: Vec<&Differs> = Vec::new();
                for differs in &stopped.differs {
                    let told = |d: &&Differs| d.words().eq_ignore_ascii_case(&differs.words());
                    if differs.text.is_some() || !one.iter().any(told) {
                        one.push(differs);
                    }
                }
                let more = one.len().saturating_sub(NAMED);
                let named = one.into_iter().take(NAMED).map(Differs::words);
                ours!(
                    "in e-Boekhouden is intussen veranderd: {}{}",
                    Words::join(named, "; "),
                    if more > 0 { "; en nog meer" } else { "" }
                )
            }
        }))
    }
}

/// The label of the line that says that the look after a yes could not be made.
const NOT_LOOKED: &str = "Nog niet verstuurd";

/// The same when there was no yes, and somebody only asked to look.
const NOT_CHECKED: &str = "Let op, niet nagekeken";

/// How many lines that were added it names.
const NAMES: usize = 5;

impl Stopped {
    /// In one line, for the proposal's own lines.
    fn words(&self) -> Words {
        let start = match (&self.why, &self.mutation) {
            (Why::AlreadyBooked, Some(m)) => ours!(
                "de bankregel is al verwerkt, waarschijnlijk als mutatie {} van {}. Er is niets verstuurd.",
                m.number,
                figures(m.day.clone())
            ),
            (Why::AlreadyBooked, None) => {
                "de bankregel staat niet meer bij de onverwerkte regels: hij is al geboekt of verwijderd. Er is niets verstuurd.".words()
            }
            (Why::Changed, _) if self.seen => {
                "in e-Boekhouden is dit nu anders dan wat je eerder zag. Er is niets verstuurd.".words()
            }
            (Why::Changed, _) => {
                "in e-Boekhouden is dit nu anders dan toen het werd gevraagd. Er is niets verstuurd.".words()
            }
        };
        // A line that was not there before stands whole among those of the proposal, so its name is enough.
        let added = |d: &&Differs| d.text.is_none() && d.was.is_none() && d.now.is_some();
        let (added, other): (Vec<&Differs>, Vec<&Differs>) = self.differs.iter().partition(added);
        let mut said = vec![start];
        said.extend(other.into_iter().map(|differs| {
            match (&differs.text, &differs.was, &differs.now) {
                (Some(text), _, _) => text.clone(),
                (None, was, now) => ours!(
                    "{}: was {}, is nu {}",
                    differs.label,
                    was.clone().unwrap_or("er niet".words()),
                    now.clone().unwrap_or("er niet meer".words())
                ),
            }
        }));
        if !added.is_empty() {
            let mut names: Vec<Words> = added.iter().take(NAMES).map(|d| d.label.clone()).collect();
            if added.len() > NAMES {
                names.push(ours!("en nog {}", added.len() - NAMES));
            }
            said.push(ours!(
                "nieuw in het voorstel, en hieronder te lezen: {}",
                Words::join(names, "; ")
            ));
        }
        // Each on a line of its own, so a long list can go on in the next part of a question.
        Words::join(said, "\n")
    }
}

/// Everything a change is, as it was put to the user: what a look compares (again.rs).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    pub title: Words,
    /// The lines the tool made, without what the queue adds to them (`Waiting::lines`).
    pub lines: Vec<Line>,
    pub danger: bool,
    pub body: Value,
    /// What decides what happens and is in neither the words nor the request: the invoice a mail takes along,
    /// the lines of a quote that go in requests of their own (`Run::also`).
    pub also: Vec<(String, Value)>,
    /// The same as facts, for an app that draws them. `None` in a file from before they were there, and for most tools.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Facts>,
}

/// A file a tool took along, with the bytes it read: the same bytes go out after the yes, wherever they came
/// from and whether that is still there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    pub path: Option<PathBuf>,
    pub bytes: Arc<[u8]>,
    /// For a file from the upload service: the name it gave.
    pub upload: Option<String>,
}

/// By what a change is known again, whoever asks it and however its call is written: a hash of what was asked and one of what
/// the tool built from it. One of the two the same is the same change: the arguments, when what is built takes the
/// next free number; what is built, when a call only says a default out loud.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Known {
    asked: Option<String>,
    built: Option<String>,
    /// What it does something with, each on its own: against a change that may have come through (`onbekend`), and for what is
    /// done once, such as booking an invoice, against everything that was done.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    concerns: Vec<Concern>,
    /// A hash of the mutation it made or changed, once the history was cleared of everything else that says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mutation: Option<String>,
}

/// One thing a change does something with, an invoice it mails: a hash of what is done with which one, and its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Concern {
    key: String,
    name: String,
    /// It is done once: an invoice can be mailed again on purpose, and is booked one time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    once: bool,
    /// An edited mutation had it already: for another booking it is there, and for the edit itself it is nothing new.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    had: bool,
    /// It is the bank line itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_bank_line: bool,
    /// For an invoice, booked or paid: hashes of its relatie with its number, each way it can be written (`write::loose`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    numbers: Vec<String>,
    /// It is a reminder to a relatie, who does not want another one so soon: it is told for a week, however well it went.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lately: bool,
    /// The key of the wider thing it is a part of: the relatie of an invoice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    part_of: Option<String>,
    /// Of a relatie that is reminded: who it is, by the account and the number there. By that an invoice is known as one of this relatie, whatever name it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relatie: Option<(Uuid, u64)>,
    /// It is only an amount on a day: the least there is to know a booking by.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_amount: bool,
    /// A hash of the bank line that tells it from another one with the same key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bankregel: Option<String>,
}

impl Concern {
    pub fn of(account_id: Uuid, what: &str, which: &str, name: &str) -> Self {
        Self {
            key: hash(&json!([account_id, what, which])),
            name: name.to_owned(),
            once: false,
            had: false,
            is_bank_line: false,
            numbers: Vec::new(),
            lately: false,
            part_of: None,
            relatie: None,
            is_amount: false,
            bankregel: None,
        }
    }

    /// A reminder of this invoice to this relatie: the invoice, and the relatie for whom another invoice would be a second reminder as well.
    pub fn of_reminder(account_id: Uuid, relatie: u64, name: &str, factuur: &str) -> [Self; 2] {
        let of = |which: String, name: String| Self {
            lately: true,
            ..Self::of(account_id, "herinneren", &which, &name)
        };
        let whole = Self {
            relatie: Some((account_id, relatie)),
            ..of(relatie.to_string(), name.to_owned())
        };
        let part = of(format!("{relatie} {factuur}"), factuur.to_owned());
        let part = Self {
            part_of: Some(whole.key.clone()),
            ..part
        };
        [part, whole]
    }

    /// A reminder of 0.17.0 that its request says nothing of any more: only its invoice is known, by its key and, until the history is cleared, by its name.
    fn by_invoice_alone(&self) -> bool {
        self.lately && self.part_of.is_none() && self.relatie.is_none()
    }

    /// "F001" of "factuur F001 van Klant 1", as 0.17.0 called a reminder, when it is one to this relatie. That is known by its key, that has the number of the
    /// relatie in it, and never by the name: that can be another by now, or that of somebody else.
    fn invoice_to(&self, relatie: &Self) -> Option<&str> {
        let (account, id) = relatie.relatie?;
        let named = self.by_invoice_alone().then_some(self.name.as_str())?;
        let rest = named.strip_prefix("factuur ")?;
        let mut ways = rest.match_indices(" van ").map(|(at, _)| &rest[..at]);
        ways.find(|invoice| Self::of_reminder(account, id, "", invoice)[0].key == self.key)
    }

    /// The same from the request, for one of an older version, that knew each by its invoice alone. `said`: what it is known by, for the names.
    fn of_reminders(account_id: Uuid, body: &Value, said: &[Self]) -> Vec<Self> {
        let posten = body["OpenPosten"].as_array().into_iter().flatten();
        let of = |post: &Value| {
            let (relatie, factuur) = (post["relatieId"].as_u64()?, post["factuur"].as_str()?);
            let [part, _] = Self::of_reminder(account_id, relatie, "", factuur);
            let name = said.iter().find(|one| one.key == part.key).and_then(|one| {
                let before = format!("factuur {factuur} van ");
                one.name.strip_prefix(&before)
            });
            let name = name.map_or_else(|| format!("relatie {relatie}"), str::to_owned);
            Some(Self::of_reminder(account_id, relatie, &name, factuur))
        };
        posten.filter_map(of).flatten().collect()
    }

    pub fn open_post_key(creditor: bool, customer: u64, invoice: &str) -> String {
        let side = if creditor { "Crediteur" } else { "Debiteur" };
        format!("{side} {customer} {invoice}")
    }

    /// Older versions kept the request but no keys for the individual invoices.
    fn open_posts(account: Uuid, tool: &str, body: &Value, args: &Value) -> Vec<Self> {
        let requested = args["posten"].as_array().map_or(&[][..], Vec::as_slice);
        let rows = body.as_array().map_or(&[][..], Vec::as_slice);
        let count = match tool {
            "openpost_afboeken" => rows.len().max(requested.len()),
            "openposten_verrekenen" => 2,
            _ => return Vec::new(),
        };
        // Prefer the spelling in the books. A damaged or shortened row only falls back to its own argument.
        let sent = |at: usize| {
            let (creditor, customer, invoice) = if tool == "openpost_afboeken" {
                let row = rows.get(at)?;
                (
                    row["crediteuren"].as_bool()?,
                    &row["relatieId"],
                    &row["factuurNummer"],
                )
            } else {
                let creditor = match body["CredDeb"].as_str()? {
                    "D" => false,
                    "C" => true,
                    _ => return None,
                };
                match at {
                    0 => (creditor, &body["RelatieId1"], &body["FactuurNummer1"]),
                    _ => (creditor, &body["RelatieId2"], &body["FactuurNummer2"]),
                }
            };
            let number = invoice.as_str().filter(|n| !n.trim().is_empty())?;
            Some(Self::open_post_key(creditor, customer.as_u64()?, number))
        };
        let asked = |at: usize| {
            let row = requested.get(at)?;
            let creditor = match &args["soort"] {
                Value::Null => false,
                side if side == "debiteuren" => false,
                side if side == "crediteuren" => true,
                _ => return None,
            };
            let number = row["factuur"].as_str()?.trim();
            let id = row["relatie_id"].as_u64()?;
            (!number.is_empty()).then(|| Self::open_post_key(creditor, id, number))
        };
        (0..count)
            .filter_map(|at| sent(at).or_else(|| asked(at)))
            .map(|key| Self::of(account, "open post", &key, ""))
            .collect()
    }

    pub fn once(account_id: Uuid, one: &crate::write::Once) -> Self {
        Self {
            once: true,
            is_bank_line: one.what == crate::write::BANK_LINE,
            numbers: one
                .numbers
                .iter()
                .map(|number| hash(&json!([account_id, "nummer", number])))
                .collect(),
            is_amount: one.what == crate::write::AMOUNT,
            bankregel: one
                .bankregel
                .map(|id| hash(&json!([account_id, "bankregel", id]))),
            ..Self::of(account_id, one.what, &one.which, &one.name)
        }
    }

    /// What a booking, or an edit of one, puts in the books once: from its request, and for an edit from the mutation as it was.
    /// `None` for any other tool.
    pub fn of_booking(
        account_id: Uuid,
        tool: &str,
        body: &Value,
        was: Option<&Value>,
    ) -> Option<Vec<Self>> {
        let after = crate::write::once_only(body);
        let of = |one: &crate::write::Once| Self::once(account_id, one);
        match (tool, was) {
            ("mutatie_toevoegen", _) => Some(after.iter().map(of).collect()),
            // What it had before is not in the history of an older version: then all of it counts as there.
            ("mutatie_wijzigen", None) => Some(
                after
                    .iter()
                    .map(|one| Self {
                        had: true,
                        ..of(one)
                    })
                    .collect(),
            ),
            ("mutatie_wijzigen", Some(was)) => {
                let before = crate::write::once_of_model(was);
                let had = |one: &crate::write::Once| {
                    before
                        .iter()
                        .any(|b| (b.what, &b.which) == (one.what, &one.which))
                };
                if after.iter().all(had) && after.len() == before.len() {
                    // Another description: the booking itself still says what it is.
                    return Some(Vec::new());
                }
                let mut concerns: Vec<Self> = after
                    .iter()
                    .map(|one| Self {
                        had: had(one),
                        ..of(one)
                    })
                    .collect();
                // That it is another one now, also when nothing is left that it can be known by. No other change does this.
                concerns.push(Self {
                    had: true,
                    ..Self::of(account_id, "gewijzigd", &Uuid::new_v4().to_string(), "")
                });
                Some(concerns)
            }
            _ => None,
        }
    }

    /// The same thing. Two bank lines are two things.
    fn is(&self, other: &Concern) -> bool {
        self.key == other.key
            && !matches!((&self.bankregel, &other.bankregel), (Some(a), Some(b)) if a != b)
    }
}

impl Known {
    /// The arguments alone, before anything is built. What says nothing (null, an empty text or list) is as if it
    /// were not there.
    pub fn asked(account_id: Uuid, tool: &str, raw: &Value) -> Self {
        fn said(value: &Value) -> Option<Value> {
            match value {
                Value::Null => None,
                Value::String(text) if text.trim().is_empty() => None,
                Value::String(text) => Some(Value::String(text.trim().to_owned())),
                Value::Array(items) if items.is_empty() => None,
                Value::Array(items) => Some(Value::Array(
                    items
                        .iter()
                        .map(|i| said(i).unwrap_or(Value::Null))
                        .collect(),
                )),
                Value::Object(map) => {
                    let map: serde_json::Map<String, Value> = map
                        .iter()
                        .filter_map(|(k, v)| Some((k.clone(), said(v)?)))
                        .collect();
                    (!map.is_empty()).then_some(Value::Object(map))
                }
                other => Some(other.clone()),
            }
        }
        Self {
            // Without arguments kept there is nothing to know it by. An empty call is a call.
            asked: (!raw.is_null()).then(|| hash(&json!([account_id, tool, said(raw)]))),
            built: None,
            concerns: Vec::new(),
            mutation: None,
        }
    }

    /// Takes over the bank line of the mutation this edits, when it makes something else of it.
    fn on_bank_line(&mut self, line: Option<Concern>) {
        let Some(line) = line
            .filter(|_| !self.concerns.is_empty() && !self.concerns.iter().any(|c| c.is_bank_line))
        else {
            return;
        };
        for concern in &mut self.concerns {
            concern.bankregel.clone_from(&line.bankregel);
        }
        self.concerns.push(Concern { had: true, ..line });
    }

    /// Whether two bookings look alike and no more: an amount and a day, for invoices that each have a number of their own. Those can
    /// well be two real ones. A number that is only written in another way is the same number, and so is one an edit had already.
    fn only_alike(&self, other: &Known) -> bool {
        let numbers = |known: &Known| -> Vec<String> {
            let all = known.concerns.iter().flat_map(|c| &c.numbers);
            all.cloned().collect()
        };
        let (ours, theirs) = (numbers(self), numbers(other));
        let own =
            !ours.is_empty() && !theirs.is_empty() && !ours.iter().any(|n| theirs.contains(n));
        let mut shared = self
            .concerns
            .iter()
            .filter(|c| c.once && !c.had && other.concerns.iter().any(|o| o.is(c)));
        own && !self.is(other) && shared.all(|c| c.is_amount)
    }

    /// Whether it was written by a version that says what a change is known by.
    fn is_known(&self) -> bool {
        self.asked.is_some() || self.built.is_some()
    }

    /// Without the names of what it was about: another one of the same is still known.
    fn without_names(&self) -> Self {
        let mut known = self.clone();
        for concern in &mut known.concerns {
            concern.name.clear();
            // That it is a relatie, and no more which one: its key is held against that of the next one.
            if let Some((_, number)) = &mut concern.relatie {
                *number = 0;
            }
        }
        known
    }

    pub fn concerning(mut self, concerns: Vec<Concern>) -> Self {
        self.concerns = concerns;
        self
    }

    /// The names of what both do something with.
    fn shared(&self, other: &Known) -> Vec<&str> {
        self.concerns
            .iter()
            .filter(|c| !c.had && other.concerns.iter().any(|o| o.is(c)))
            .map(|c| c.name.as_str())
            .collect()
    }

    /// The relaties that both remind, each once, with the invoices for which `other` did, as far as those are still known.
    fn both_remind<'a>(&'a self, other: &'a Known) -> Vec<(&'a str, Vec<&'a str>)> {
        let relaties = |known: &'a Known| {
            let all = known.concerns.iter();
            all.filter(|one| one.lately && one.relatie.is_some())
        };
        // Whether that is a reminder of an invoice of this relatie, by what it says itself or by what is known of that invoice here.
        let is_of = |theirs: &Concern, relatie: &Concern| {
            let here = || self.concerns.iter().find(|one| one.key == theirs.key);
            let part_of = theirs.part_of.as_deref();
            match part_of.or_else(|| here()?.part_of.as_deref()) {
                Some(whole) => whole == relatie.key,
                None => theirs.invoice_to(relatie).is_some(),
            }
        };
        let mut both: Vec<&Concern> = Vec::new();
        for one in relaties(self) {
            let there = both.iter().any(|other| other.key == one.key);
            // One of 0.17.0 that was cleared there is known by its invoices alone.
            let of_it = || relaties(other).any(|theirs| theirs.key == one.key);
            let by_invoice = || other.concerns.iter().any(|theirs| is_of(theirs, one));
            if !there && (of_it() || by_invoice()) {
                both.push(one);
            }
        }
        let named = |one: &'a Concern| {
            // Leegmaken took the names of that one, and the same invoice has it here.
            let here = self.concerns.iter().find(|c| c.key == one.key);
            let names = [Some(one), here].into_iter().flatten();
            names.map(|c| c.name.as_str()).find(|name| !name.is_empty())
        };
        let invoices = |relatie: &Concern| {
            let all = other.concerns.iter();
            all.filter(|one| is_of(one, relatie))
                .filter_map(|one| one.invoice_to(relatie).or_else(|| named(one)))
                .collect()
        };
        let with = |relatie: &'a Concern| (relatie.name.as_str(), invoices(relatie));
        both.into_iter().map(with).collect()
    }

    /// Whether `other` reminded somebody of whom nothing is left but the key of an invoice, in an account of which this reminds somebody too: it can be the same
    /// relatie, and nobody can tell. Not when it is an invoice of this one, for then that is told.
    fn may_remind_the_same(&self, other: &Known, account_id: Uuid) -> bool {
        let here = |one: &Concern| {
            one.relatie
                .is_some_and(|(account, _)| account == account_id)
        };
        let known = |one: &Concern| self.concerns.iter().any(|mine| mine.key == one.key);
        let lost = |one: &Concern| one.by_invoice_alone() && one.name.is_empty() && !known(one);
        self.concerns.iter().any(here) && other.concerns.iter().any(lost)
    }

    /// The invoices it is about, as the user knows them.
    fn invoices(&self) -> Words {
        let names = self
            .concerns
            .iter()
            .filter(|c| !c.numbers.is_empty() && !c.name.is_empty())
            .map(|c| theirs(&c.name));
        Words::join(names, " en ")
    }

    /// What both do that is done once, by the name that says most.
    fn shared_once(&self, other: &Known) -> Option<&str> {
        self.concerns
            .iter()
            .find(|c| c.once && !c.had && other.concerns.iter().any(|o| o.is(c)))
            .map(|c| c.name.as_str())
    }

    /// With what the tool built: its words, its request and its file. What it depends on beside those
    /// (`Shown::also`) only counts when there is no request to tell it by: the same mail is the same mail, also when the
    /// invoice behind it changed.
    pub fn built(
        mut self,
        account_id: Uuid,
        tool: &str,
        shown: &Shown,
        file: Option<&Source>,
    ) -> Self {
        let also = shown.body.is_null().then_some(&shown.also);
        let file = file.map(|f| hex(&f.bytes));
        self.built = Some(hash(&json!([
            account_id,
            tool,
            shown.title,
            shown.lines,
            shown.body,
            also,
            file
        ])));
        self
    }

    fn is(&self, other: &Known) -> bool {
        let same = |a: &Option<String>, b: &Option<String>| a.is_some() && a == b;
        same(&self.asked, &other.asked) || same(&self.built, &other.built)
    }
}

/// It stands in the history. A secret goes in as if it were any other: a hash of a code of four digits is as good as the code.
/// So two changes that differ in nothing but a secret are the same here, and the second one is asked.
fn hash(value: &Value) -> String {
    hex(hidden::plain(value).to_string().as_bytes())
}

fn hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What it takes to run the tool of a proposal again.
#[derive(Clone, Debug, Default)]
pub struct Kept {
    /// The arguments as the AI client sent them, whole. Never in a log, the history or an answer.
    pub raw: Value,
    pub shown: Shown,
    pub source: Option<Source>,
}

/// What a tool hands in; the registry adds the id and the time.
pub struct Ask {
    pub account_id: Uuid,
    pub account: String,
    pub client: String,
    pub tool: String,
    pub title: Words,
    pub lines: Vec<Line>,
    pub danger: bool,
    pub file: Option<Attachment>,
    /// A statement the user checks line by line before it goes out.
    pub statement: Option<Statement>,
    pub facts: Option<Facts>,
    /// What the client calls its work, and the word it gives to what belongs together (`Approvals::batch`).
    pub label: String,
    pub batch: Option<String>,
}

/// A file from this computer that a change sends to e-Boekhouden. The tool read it when the proposal came up, and
/// that read is what goes out after Goedkeuren. The preview shows those same bytes, so what the user approves
/// is what goes out; `fingerprint` lets it say when the file on disk changed since.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub path: String,
    /// The name it gets in the archive.
    pub name: String,
    pub size: u64,
    /// The media type when the preview can show it ("application/pdf", "image/png"), told from the bytes and
    /// not from the name: a file is shown as what it is.
    pub kind: Option<String>,
    pub fingerprint: String,
    /// Whether Openen may hand the file on disk to its own app: only a PDF or an image, by the extension the
    /// system goes by. Anything else may be a script or a program, which opening would run, so it can only
    /// be shown in its folder.
    #[serde(default)]
    pub openable: bool,
    /// The bytes the tool read. Kept in memory while the proposal waits (`Approvals::waiting_file`); never
    /// saved and never sent along with the proposal.
    #[serde(skip)]
    pub sent: Option<Arc<[u8]>>,
}

impl Attachment {
    pub fn new(path: &Path, name: &str, bytes: &[u8]) -> Self {
        Self {
            path: path.to_string_lossy().into_owned(),
            name: name.to_owned(),
            size: bytes.len() as u64,
            kind: sniff(bytes).map(str::to_owned),
            fingerprint: fingerprint(bytes),
            openable: path
                .file_name()
                .is_some_and(|n| media_type(&n.to_string_lossy()).is_some()),
            sent: Some(Arc::from(bytes)),
        }
    }

    /// The preview of `sent`, the bytes that go out after Goedkeuren. `changed`: the file on disk is no longer
    /// those bytes, or is gone.
    pub fn preview(&self, sent: &[u8]) -> FilePreview {
        use base64::Engine;
        FilePreview {
            name: self.name.clone(),
            kind: self.kind.clone(),
            size: sent.len() as u64,
            // A file sent along in the call has no path: there is nothing on disk to change.
            changed: !self.path.is_empty()
                && std::fs::read(&self.path)
                    .map_or(true, |now| fingerprint(&now) != self.fingerprint),
            data: base64::engine::general_purpose::STANDARD.encode(sent),
        }
    }
}

/// The contents of the file a proposal sends along, for the preview on Akkoord (`approval_file`): the bytes
/// that go out, not the file as it is on disk now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePreview {
    pub name: String,
    pub kind: Option<String>,
    pub size: u64,
    /// The file on disk differs from what is shown here, or is gone. What is shown is what will be uploaded.
    pub changed: bool,
    /// Base64.
    pub data: String,
}

/// What the bytes of a file are, of the kinds the preview shows.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"%PDF") {
        return Some("application/pdf");
    }
    if bytes.starts_with(b"\x89PNG") {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF8") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    // HEIC is an ISO media file: a `ftyp` box whose brand names the format.
    if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(&bytes[8..12], b"heic" | b"heix" | b"mif1" | b"msf1")
    {
        return Some("image/heic");
    }
    None
}

/// The media type a file name stands for, of the kinds the preview shows: what the system opens it as.
pub fn media_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        _ => return None,
    })
}

/// Tells two versions of a file apart (not a security check: the path is fixed by the proposal).
fn fingerprint(bytes: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{}-{:016x}", bytes.len(), hasher.finish())
}

/// The technical side of a proposal, kept in the history but left out of its list.
pub struct Technical {
    /// The tool's arguments as the AI client gave them.
    pub args: Value,
    /// The request body the change sends (`Built.body`); `Null` when it sends none.
    pub body: Value,
    /// The MCP call in the request log that asked for it.
    pub log_id: Option<u64>,
    /// By what the change is known when it is asked again.
    pub known: Known,
    /// The MCP session the call came in on.
    pub conversation: Option<String>,
    pub again: Again,
}

/// What `Technical` holds for a proposal that waits: how to run its tool again, and who asked it.
#[derive(Default)]
pub struct Again {
    pub raw: Value,
    pub also: Vec<(String, Value)>,
    pub source: Option<Source>,
    /// Whose sign-in it is asked for (`proposals::identity`).
    pub identity: String,
    /// The client puts it to the user in a question, at once or after its card: known from the start, so that no word in the chat is
    /// ever first (`Waiting::by_question`).
    pub by_question: bool,
    /// How many calls to e-Boekhouden it took to build it.
    pub calls: usize,
}

/// Why a change that needs no approval may not simply run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotAlone {
    /// The very same waits or runs at this moment, as this one.
    Same(u64),
    /// It may be there already: it has to be asked. What the user reads of that.
    Before(Words),
}

/// Why a proposal did not go up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotUp {
    /// The same statement is not over yet on the same account, as this one: it waits, runs, or nobody knows what became of it.
    SameFile(u64),
    /// The very same waits already, as this one.
    Same(u64),
    /// `MOST_WAITING` of this account wait already.
    TooMany,
    /// It could not be kept on the disk, so it would not outlive EB MCP.
    NotKept(String),
}

/// How a proposal was decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Approved,
    Refused,
    /// The account needs no approval for this change: it ran without asking.
    Auto,
    /// Nobody answered: the app stopped, or the account's sign-in details changed.
    Lapsed,
    /// The AI client took its own request back before the user answered (`akkoord_intrekken`).
    Withdrawn,
    /// The user sent it back to the AI client with a remark instead of approving or refusing.
    Returned,
}

/// Where the user gave his answer. Set by what hands it in, and never made up from its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// In EB MCP itself.
    Window,
    /// In the question his AI client showed him.
    Question,
    /// In a chat: an AI client says that he said so, and nothing checks it.
    Chat,
    /// In Gideon, over the socket for the owner.
    Gideon,
}

/// Where a proposal is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Waiting,
    Running,
    Done,
    Failed,
    /// It went to e-Boekhouden and nobody knows whether it happened: no answer came, or one that does not say.
    /// Neither done nor failed, so the user looks before anyone tries again. `Record::note` says what to look at.
    Unknown,
    Refused,
    Lapsed,
    /// Taken back by an AI client while it waited. Nothing went to e-Boekhouden.
    Withdrawn,
    /// Sent back to the AI client by the user, with a remark. Nothing went to e-Boekhouden.
    Returned,
}

impl Place {
    /// What the AI client hears of a no from there.
    pub fn no(self) -> &'static str {
        match self {
            // In a chat an AI client takes it back itself (`withdraw`).
            Place::Window | Place::Chat => REFUSED_BY_USER,
            Place::Question => CLIENT_DECLINED,
            Place::Gideon => REFUSED_IN_GIDEON,
        }
    }
}

impl Status {
    /// Waiting or running: not done with yet, so the history keeps it whatever its age.
    pub fn open(self) -> bool {
        matches!(self, Status::Waiting | Status::Running)
    }

    /// The Dutch word `akkoord_status` uses.
    pub fn dutch(self) -> &'static str {
        match self {
            Status::Waiting => "wacht",
            Status::Running => "bezig",
            Status::Done => "uitgevoerd",
            Status::Failed => "mislukt",
            Status::Unknown => "onbekend",
            Status::Refused => "geweigerd",
            Status::Lapsed => "vervallen",
            Status::Withdrawn => "ingetrokken",
            Status::Returned => "teruggestuurd",
        }
    }
}

impl Decision {
    /// The Dutch words `akkoord_status` uses.
    pub fn dutch(self) -> &'static str {
        match self {
            Decision::Approved => "goedgekeurd",
            Decision::Refused => "geweigerd",
            Decision::Auto => "zonder akkoord",
            Decision::Lapsed => "vervallen",
            Decision::Withdrawn => "ingetrokken",
            Decision::Returned => "teruggestuurd",
        }
    }
}

/// `Approvals::hold`.
pub struct Held<'a> {
    all: &'a Approvals,
    inner: std::sync::MutexGuard<'a, Inner>,
    account: Uuid,
}

impl Held<'_> {
    fn of_it(&self) -> impl Iterator<Item = &Record> {
        let all = self.inner.records.iter().map(|detail| &detail.record);
        all.filter(|record| record.proposal.account_id == self.account)
    }

    /// Whether a change of it is under way, also one that needed no yes.
    pub fn is_running(&self) -> bool {
        self.of_it().any(|record| record.status == Status::Running)
    }

    /// Whether of a change of it nobody knows whether it was done, and nobody looked yet.
    pub fn is_unsettled(&self) -> bool {
        self.of_it().any(Record::to_settle)
    }

    /// What waits, each with its version.
    pub fn waiting(&self) -> Vec<(u64, u64)> {
        let waits = self
            .of_it()
            .filter(|record| record.status == Status::Waiting);
        waits
            .map(|record| (record.proposal.id, record.proposal.revision))
            .collect()
    }

    /// Refuses all that waits, since the account is gone. How many.
    pub fn refuse_all(mut self, now: u64) -> usize {
        let ids: Vec<u64> = self.waiting().into_iter().map(|(id, _)| id).collect();
        for id in &ids {
            let gone = Answer::Refused(REFUSED_ACCOUNT_GONE.into());
            self.all.close(&mut self.inner, *id, gone, now, false);
        }
        ids.len()
    }
}

impl Record {
    /// Whether nobody looked yet what became of it, while nobody knows that.
    pub fn to_settle(&self) -> bool {
        self.status == Status::Unknown && self.settled_at.is_none()
    }
}

/// A proposal in the history, as `approvals_history` lists it: without the technical data.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    #[serde(flatten)]
    pub proposal: Proposal,
    pub decided_at: Option<u64>,
    pub decision: Option<Decision>,
    pub status: Status,
    pub error: Option<String>,
    /// What did not come of a change that is done: the main change stands, a part that goes with it does not
    /// (a booking whose attachment failed). The app shows it with the outcome, so the user hears it too and
    /// not only the AI client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// What the user wrote when sending the proposal back to the AI client (`Status::Returned`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
    /// The app version that asked.
    pub version: String,
    /// The user answered it with Alles goedkeuren or Alles weigeren (`decide_all`), not on its own.
    #[serde(default)]
    pub bulk: bool,
    /// Approved through the chat (`akkoord_geven`, `eb-mcp-server`): which AI client passed the user's yes on,
    /// and the user's words as it quoted them. `None` for an answer given in EB MCP itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_in_chat: Option<String>,
    /// Where the user gave the answer that ended it, or had it carried out. `None` when nobody
    /// answered, and when an older EB MCP wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    /// The user looked what became of a change that ended `onbekend` (`Approvals::settle`). It stays `onbekend`; from here on it
    /// counts how long its contents are kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<u64>,
    /// Its contents were removed because of their age, or by Leegmaken: what is left says that something happened, and not what.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forgotten: bool,
}

/// A proposal with its technical data, as the history keeps it and `approval_get` shows it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    #[serde(flatten)]
    pub record: Record,
    pub args: Value,
    pub body: Value,
    /// What the change gave back once it ran: the tool's answer to its client.
    pub result: Option<Value>,
    pub log_id: Option<u64>,
    /// When the change finished running.
    pub finished_at: Option<u64>,
    #[serde(default)]
    pub known: Known,
    /// What it was about as facts, as it was last shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Facts>,
    /// From when on it counts how long its contents are kept, when the moment it was decided was written by a clock that was wrong.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts_from: Option<u64>,
    /// Part of it was carried out, and the rest was not or nobody knows. It failed on the way, of twenty mails three went; or it is done, and the file of the
    /// booking did not come along.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub some_done: bool,
    /// The ticket of the yes from Gideon that has or had it carried out. Without it that was another yes, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yes: Option<String>,
    /// The statement it read in, as it was when it stopped waiting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<Box<Sheet>>,
}

impl Detail {
    /// By what its mutation is known: also when the history was cleared.
    fn mutation_key(&self) -> Option<String> {
        let account = self.record.proposal.account_id;
        let known = self.known.mutation.clone();
        known.or_else(|| Some(hash(&json!([account, "mutatie", self.mutation()?]))))
    }

    /// The number of the mutation the change made, or made something else of.
    pub fn mutation(&self) -> Option<u64> {
        let made = self.result.as_ref()?["data"]["mutNr"].as_u64();
        made.or_else(|| self.args["nr"].as_u64())
    }

    /// A booking of an older EB MCP, or one that an older one wrote back, does not say what it booked, and a reminder not to whom it went. Its request does.
    fn know_what_it_did(&mut self) {
        let body = std::mem::take(&mut self.body);
        self.know_whom_it_reminded(&body);
        self.body = body;
        let proposal = &self.record.proposal;
        if self.known.concerns.is_empty() {
            self.known.concerns =
                Concern::open_posts(proposal.account_id, &proposal.tool, &self.body, &self.args);
        }
        if self.known.concerns.is_empty()
            && !(self.known.is_known() && proposal.tool == "mutatie_wijzigen")
            && let Some(concerns) =
                Concern::of_booking(proposal.account_id, &proposal.tool, &self.body, None)
        {
            self.known.concerns = concerns;
        }
    }

    /// Where it says so itself, that stays: then it left out who surely got none.
    fn know_whom_it_reminded(&mut self, body: &Value) {
        let (proposal, said) = (&self.record.proposal, &self.known.concerns);
        if proposal.tool == REMINDS && !said.iter().any(|one| one.lately) {
            let these = Concern::of_reminders(proposal.account_id, body, said);
            // In the place of those: each invoice has the same key, and only one of the two would be told. What the request does not have any more stays
            // as it was, and is a reminder all the same: one that was cleared has no request left, and a very large one (`reqlog::shorten`) only its first fifty.
            let left = said
                .iter()
                .filter(|one| !these.iter().any(|new| new.key == one.key));
            let left = left.map(|one| Concern {
                lately: true,
                ..one.clone()
            });
            let left: Vec<Concern> = left.collect();
            self.known.concerns = [these, left].concat();
        }
    }

    /// Keep a week of repeat warnings for reminders and interrupted series of invoice mails.
    fn warns_lately(&self, now: u64) -> bool {
        let week = now.saturating_sub(RECENT.as_millis() as u64);
        self.did_something()
            && self.ended_at() >= week
            && (self.known.concerns.iter().any(|one| one.lately)
                || self.some_done && self.record.proposal.tool == "facturen_mailen")
    }

    /// Whether something of it happened, whatever came of the rest.
    fn did_something(&self) -> bool {
        self.record.status == Status::Done || self.some_done
    }

    /// "mutatie 3908 van 06-11-2026, ", when the change made one.
    fn booked_as(&self) -> Words {
        let Some(number) = self.mutation() else {
            return Words::default();
        };
        let day = self.body["mutatie"]["datum"]
            .as_str()
            .and_then(|day| crate::tools::parse_date(day.get(..10)?).ok());
        match day {
            Some(day) => ours!("mutatie {} van {}, ", number, crate::write::dutch(day)),
            None => ours!("mutatie {}, ", number),
        }
    }

    /// When it ended.
    pub fn ended_at(&self) -> u64 {
        let record = &self.record;
        self.finished_at
            .or(record.decided_at)
            .unwrap_or(record.proposal.asked_at)
    }

    /// Its place among what ended: the whole second, and its number.
    pub fn place_in_time(&self) -> (u64, u64) {
        (self.ended_at() / 1000, self.record.proposal.id)
    }

    /// Since when nothing has to be done with it any more. `None` as long as it waits, runs, or nobody looked what became of it.
    fn over_since(&self) -> Option<u64> {
        let record = &self.record;
        match record.status {
            Status::Waiting | Status::Running => None,
            Status::Unknown => record.settled_at,
            _ => Some(record.decided_at.unwrap_or(record.proposal.asked_at)),
        }
    }

    /// What is left of it once its contents go: the number, the dates, the company, what kind of change it was, what came of it
    /// and how it was approved. Every field is named here, so a new one has to be thought of.
    fn without_contents(&self) -> Detail {
        let Record {
            proposal,
            decided_at,
            decision,
            status,
            error: _,
            note,
            remark: _,
            version,
            bulk,
            approved_in_chat,
            place,
            settled_at,
            forgotten: _,
        } = &self.record;
        let Proposal {
            id,
            account_id,
            account,
            client: _,
            tool,
            title: _,
            lines: _,
            danger,
            asked_at,
            file: _,
            statement: _,
            revision,
            stopped: _,
            label: _,
            batch: _,
            expires_at: _,
        } = proposal;
        Detail {
            record: Record {
                proposal: Proposal {
                    id: *id,
                    account_id: *account_id,
                    account: account.clone(),
                    client: String::new(),
                    tool: tool.clone(),
                    title: crate::tools::kind_of_change(tool),
                    lines: Vec::new(),
                    danger: *danger,
                    asked_at: *asked_at,
                    file: None,
                    statement: None,
                    revision: *revision,
                    stopped: None,
                    label: String::new(),
                    batch: None,
                    expires_at: None,
                },
                decided_at: *decided_at,
                decision: *decision,
                status: *status,
                error: None,
                // Done, but for a part of it: that is what came of it.
                note: note
                    .as_ref()
                    .filter(|_| *status == Status::Done)
                    .map(|_| "Een deel van deze wijziging is niet uitgevoerd.".to_owned()),
                remark: None,
                version: version.clone(),
                bulk: *bulk,
                approved_in_chat: approved_in_chat.as_ref().map(|how| {
                    if how.starts_with(BY_QUESTION) {
                        "Akkoord via een vraag in de AI-client"
                    } else {
                        "Akkoord in de chat"
                    }
                    .to_owned()
                }),
                place: *place,
                settled_at: *settled_at,
                forgotten: true,
            },
            args: Value::Null,
            body: Value::Null,
            result: None,
            log_id: None,
            finished_at: self.finished_at,
            known: Known::default(),
            facts: None,
            counts_from: self.counts_from,
            some_done: self.some_done,
            yes: self.yes.clone(),
            sheet: None,
        }
    }

    /// The record as it is written to the history file or an export: without a link to pay something, and without anything that looks like a
    /// secret in what the user reads: the lines, what differs, what came of it. In
    /// memory the result keeps such a link, because `akkoord_status` is how the AI client gets the outcome of a
    /// change that waited, and for a payment link the link is that outcome. After a restart it is gone.
    fn for_disk(&self) -> Detail {
        let whole = self.without_links();
        match hidden::kept(&whole) {
            Ok(None) => whole,
            Ok(Some(masked)) => masked,
            Err(why) => {
                log::error!("a record with a secret was kept without its contents: {why}");
                self.without_contents()
            }
        }
    }

    /// Without a link to pay something, and without what the history never has of an answer.
    fn without_links(&self) -> Detail {
        Detail {
            args: without_pay_links(&self.args),
            body: without_pay_links(&self.body),
            result: self
                .result
                .as_ref()
                .map(|result| scrub(&without_pay_links(result))),
            ..self.clone()
        }
    }

    /// The same for a file in the folder of proposals, without anything that looks like a secret, in whatever text.
    fn for_folder(&self) -> Detail {
        let whole = self.without_links();
        serde_json::to_value(&whole)
            .ok()
            .and_then(|value| serde_json::from_value(hidden::plain(&value)).ok())
            .unwrap_or_else(|| self.without_contents())
    }
}

/// Why a waiting proposal ended without a yes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The user said no.
    No(Place),
    /// EB MCP refused it by itself, and why.
    Refused(String),
    Lapsed(String),
    /// An AI client took the request back; the text says who and why.
    Withdrawn(String),
    /// The user sent it back: the remark, and the whole answer for the AI client.
    Returned {
        place: Place,
        remark: String,
        message: String,
    },
}

/// What Gideon showed of a proposal: an answer from there is one to that, and to nothing else.
#[derive(Clone, Copy, Debug)]
pub struct AsShown<'a> {
    pub revision: u64,
    /// Over all there was of it (`Approvals::shown`): a number, with its versions, can be given out once more after a history
    /// that was lost.
    pub word: &'a str,
}

/// Why such an answer did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAnswered {
    /// There is no proposal with this number.
    Unknown,
    Ended,
    /// It is not any more what was shown.
    Changed,
    /// It is on its way, or can be.
    Running,
}

/// A proposal whole, with its mark and its statement when it has one.
pub type Marked = (Whole, String, Option<Statement>);

/// Whether a proposal is what was said yes to: whole, with its mark and its statement. It is asked while the queue is held, so what answers asks the queue for
/// nothing.
pub type Same<'a> = &'a dyn Fn(&Whole, &str, Option<&Statement>) -> bool;

/// Whether the import of this proposal, made at this moment, went or can have gone.
pub type Went<'a> = &'a dyn Fn(u64, u64) -> bool;

/// As if nothing was read in before.
#[cfg(test)]
pub fn nothing_before(_: &Statement, _: Went<'_>) -> Result<Arc<ReadBefore>, String> {
    Ok(Arc::default())
}

/// Why an edit of a statement was not made. Nothing of it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotEdited {
    Not(NotAnswered),
    /// The sheet does not take it, in words for the owner.
    Cannot(String),
    /// The same file is not over yet on the account it would go to, as this proposal.
    SameFile(u64),
    /// A line would go along that was read in before, and e-Boekhouden would not leave it out.
    Doubles,
    /// What was read in there before cannot be read.
    NotKnown(String),
}

impl NotEdited {
    pub fn says(&self) -> String {
        match self {
            NotEdited::Not(_) => SHEET_CHANGED.into(),
            NotEdited::Cannot(why) => why.clone(),
            NotEdited::SameFile(other) => format!(
                "Dit afschrift staat op die rekening al in voorstel {other}. Handel dat eerst af."
            ),
            NotEdited::Doubles => DOUBLES.into(),
            NotEdited::NotKnown(_) => NOT_KNOWN.into(),
        }
    }
}

pub const DOUBLES: &str =
    "Regels hieruit zijn al eens ingelezen op deze rekening, dus ontdubbelen blijft aan.";
pub const NOT_KNOWN: &str = "EB MCP kan niet lezen wat er op deze rekening al is ingelezen, dus leest het er niets in. Zeg de beheerder dat de map imported in de datamap nagekeken moet worden.";

/// Why a change may not leave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotLeft {
    /// The yes that had it running is over.
    Over,
    /// EB MCP was told to stop, or was since that yes was given (yes.rs).
    Stopped,
    /// That yes was good until a moment that is over.
    Expired,
    /// It could not be written on the disk that it leaves.
    NotNoted(String),
}

/// What came of a look that was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Looked {
    /// The proposal says what was found, or somebody answered or changed it meanwhile.
    Done,
    /// EB MCP could not look.
    Not(Unread),
}

/// A look the runner has to make.
pub struct Look {
    pub id: u64,
    /// Whether EB MCP may sign in for it again when e-Boekhouden ended the session.
    pub sign_in: bool,
    pub done: oneshot::Sender<Looked>,
    /// There as long as the look is (`Inner::looking`).
    pub going: Option<Arc<()>>,
}

/// What a call that stays open for its proposal hears (`Approvals::listen`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// It ended, with the tool's answer.
    Ended { error: bool, text: String },
    /// There was a yes, and it still waits: the look found something else, or could not look.
    Waits,
}

/// How a yes was given.
struct Yes {
    place: Place,
    /// For one that did not come from EB MCP's own windows.
    how: Option<String>,
    /// For several at once.
    bulk: bool,
    /// For one that is good for a while, and was asked for before this.
    good: Option<Good>,
}

/// Until when a yes is good, and what the mark of the last stop was when it was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Good {
    pub until: Until,
    pub stop_mark: String,
    /// The ticket of its statement, by which this yes is known from every other (`Detail::yes`).
    pub ticket: String,
}

impl Yes {
    fn window(bulk: bool) -> Self {
        Self {
            place: Place::Window,
            how: None,
            bulk,
            good: None,
        }
    }
}

/// Work for the runner of the changes (again.rs).
pub enum Work {
    /// The user said yes to this proposal, which runs from now on. The second number is that yes: a yes that was used
    /// up or taken over by another one runs nothing.
    Yes(u64, u64),
    /// Look whether it is still what was shown, and send nothing.
    Look(Look),
}

impl Work {
    pub fn id(&self) -> u64 {
        match self {
            Work::Yes(id, _) => *id,
            Work::Look(look) => look.id,
        }
    }
}

/// On what ground the runner works on a proposal, and may change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// This yes. The proposal runs, and is the runner's until it ends or waits again.
    Yes(u64),
    /// A look at this revision. The proposal goes on waiting meanwhile, so the user can say yes to it or change it: then
    /// what the look found is about something else, and counts for nothing.
    Look(u64),
}

/// A proposal as the runner takes it.
#[derive(Clone, Debug)]
pub struct Job {
    pub proposal: Proposal,
    pub kept: Kept,
    /// The statement as the user left it on the sheet: that is what goes out.
    pub statement: Option<Statement>,
    pub log_id: Option<u64>,
    pub turn: Turn,
    /// Whose sign-in it was asked and approved for (`proposals::identity`).
    pub identity: String,
}

/// Why a yes did not count, or a remark did not go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotApproved {
    /// It does not wait (any more), or nothing here can carry it out.
    Gone,
    /// It is not any more what the yes was for: this is its revision now.
    Changed(u64),
    /// Only the answer to a question approves it, and this was a word in the chat.
    ByQuestion,
    /// The same statement runs on the same account as this one, or nobody knows what became of it.
    SameFile(u64),
}

/// What a window says of `NotApproved::SameFile`.
pub const SAME_FILE: &str = "Van een eerder voorstel met dit afschrift op deze rekening is niet zeker of het al is ingelezen. Kijk in e-Boekhouden wat er is gebeurd en meld dat eerst bij dat voorstel.";

/// A proposal, its statement, how it was when it is over, and what came of it.
pub type WithStatement = (Whole, Option<Statement>, Option<Sheet>, Option<Value>);

/// Why `withdraw` did nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotWithdrawn {
    /// There is no proposal with this id.
    Unknown,
    /// It does not wait any more; this is where it is now.
    NotWaiting(Status),
}

/// What `decide_all` did with the ids it was given.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecideAll {
    /// Answered now.
    pub decided: Vec<u64>,
    /// Not waiting any more (answered, refused or lapsed already, or never there).
    pub gone: Vec<u64>,
}

/// What the history file holds.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    format: u32,
    /// The app version that wrote the file.
    app_version: String,
    saved_at: u64,
    next: u64,
    /// As of `Inner`. One of before 0.19.0 does not say it.
    #[serde(default)]
    lost: Option<u64>,
    /// Oldest first.
    records: Vec<Detail>,
}

/// What the queue holds of a proposal that has not ended, beside its record.
#[derive(Clone)]
struct Waiting {
    kept: Kept,
    /// The bytes of the file it sends along, for its preview.
    file: Option<Arc<[u8]>>,
    /// The statement it reads in, as the user has it on the sheet.
    statement: Option<Statement>,
    conversation: Option<String>,
    /// The same waits as well, or the same thing in other words: another description, and the same invoice.
    waits: Option<Already>,
    /// The same was done already, or is being done.
    done: Option<Already>,
    /// It pays invoices that wait to be booked themselves.
    unbooked: Option<Already>,
    /// The invoices it pays that were no booking when it got its yes, whether it named them or not. They end before it has its turn.
    pays: BTreeSet<u64>,
    /// EB MCP could not look, and why.
    tried: Option<Tried>,
    /// A look found it different once: a yes that does not say for which revision it is no longer counts.
    differed: bool,
    /// The last look could not build it at all (the bank line is gone, the invoice was processed): what is
    /// shown is still the version before.
    blocked: bool,
    /// The same went out before without a clear answer: the user must know that it may be a second time.
    tried_before: Option<Already>,
    /// What the user last said yes to, or what it was when it went up. What differs is said against this: a later
    /// look may not hide what an earlier one found and nobody answered.
    seen: Shown,
    /// There was a yes, so the user did see `seen`.
    answered: bool,
    /// The yes that has it running.
    yes: u64,
    /// The mark of the last stop when that yes was given (`Yeses::mark`). `None`: there was one, and then it counts for nothing.
    stop_mark: Option<String>,
    /// Until when that yes is good, for one that ends by itself.
    until: Option<Until>,
    /// Until when a word in the chat counts as a yes to it (`akkoord_geven`).
    chat: Until,
    /// Its first request was let go under that yes, so nobody can stop it any more.
    left: bool,
    /// What is surely not done under that yes (`Approvals::not_done_with`). When it waits again it is about these as well.
    not_done: Vec<Concern>,
    /// Its question was put to the user by an AI client, or is left for a call after its card: only an answer to that question, or a
    /// window, may approve it, and never the client's own word (`akkoord_geven`).
    by_question: bool,
    /// Its question was left for a call after its card, and not put since.
    for_press: bool,
    /// How often its question was put to the user.
    asked: u32,
    /// In which conversations a card including it was given as a page or text, and of which version. Not kept: after a restart it is not known any more.
    shown: BTreeSet<(Option<String>, u64)>,
    declined_version: Option<u64>,
    /// How many calls it takes to build it, as far as is known: a look after a yes begins when there is room for them (`EbApi::room_for`).
    calls: usize,
    identity: String,
    effective_login: bool,
    /// The SHA-256 of the file it takes along.
    file_hash: Option<String>,
    /// It has no file, so it ends with the program. The user has to know.
    unkept: Option<Unkept>,
}

/// What a line warns of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mind {
    /// It may have been carried out before.
    TriedBefore,
    /// The same waits as well.
    Second,
    AlreadyDone,
    /// It pays an invoice that is not booked yet.
    InvoiceWaits,
    /// It ends with the program.
    NotKept,
    NotLooked,
    /// What the tool itself says.
    Other,
}

/// The file a proposal takes along, without its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paper {
    pub name: String,
    pub bytes: u64,
    /// The media type, told from the bytes, when it is one that can be shown.
    pub content_type: Option<String>,
    pub sha256: String,
}

/// A proposal with all an app of the owner shows of it, and the word over that (`AsShown`).
#[derive(Clone, Debug)]
pub struct Whole {
    pub record: Record,
    /// `None` as long as it waits or runs.
    pub ended_at: Option<u64>,
    /// As they are, while it waits. The record of one that ended has them without what looks like a secret.
    pub facts: Option<Facts>,
    pub minds: Vec<Warning>,
    pub paper: Option<Paper>,
    /// It could not be made anew, so what is shown is what it was before.
    pub before: bool,
    /// Its question went to the user by an AI client: no word in the chat counts for it any more.
    pub by_question: bool,
    /// It was asked too long ago for a word in the chat.
    pub too_late_in_chat: bool,
    /// What kind of mutation it books, and which one it changes.
    pub soort: Option<Soort>,
    pub changes: Option<u64>,
    /// The number of what it booked. Only of one that is done.
    pub mutation: Option<u64>,
    pub word: String,
}

/// Something to look at first, with what its words name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub kind: Mind,
    pub text: Words,
    /// The other proposals it is about, as far as they are still here.
    pub proposals: Vec<u64>,
    /// The mutation that one of them made, when it is about one.
    pub mutation: Option<u64>,
}

/// One line of a proposal, with of which kind it is when it says to look first, and which other proposals it is about.
struct Row {
    kind: Option<Mind>,
    line: Line,
    by: Vec<u64>,
}

/// A look that could not be made.
#[derive(Clone, Debug)]
struct Tried {
    what: Unread,
    /// There was a yes before it, that led to nothing by this.
    had_yes: bool,
    why: Words,
}

/// What was done already, or may have been, of what a proposal does.
#[derive(Clone, Debug)]
struct Already {
    /// The proposals that did it, and whether each is over (or still runs). Another one makes another version.
    by: Vec<(u64, bool)>,
    line: Line,
}

/// Why a proposal that waits is not on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unkept {
    Secret,
    Disk,
}

/// The questions that were put for one change in one conversation: the change, since a proposal that is withdrawn and asked
/// anew has another number. In memory only.
struct Questions {
    known: Known,
    conversation: Option<String>,
    times: u32,
    /// When the last one was put, or closed without an answer.
    last: std::time::Instant,
    /// The same by the clock, for how long it is remembered.
    at: u64,
    /// Both of the time before that one.
    before: Option<(std::time::Instant, u64)>,
}

/// Of which kind a mutation is, from the request that books it.
fn soort_of(body: &Value) -> Option<Soort> {
    Soort::from_nr(body["mutatie"]["soort"].as_u64()?)
}

/// The first so many characters of a text.
fn cut_short(text: &str, most: usize) -> String {
    match text.chars().count() > most {
        true => text.chars().take(most).chain(['…']).collect(),
        false => text.to_owned(),
    }
}

/// Lines as the user reads them: a label is one line that ends at its own colon.
fn presented(lines: Vec<Line>) -> Vec<Line> {
    lines
        .into_iter()
        .map(|l| Line {
            label: l.label.one_line().with(':', " "),
            value: l.value,
        })
        .collect()
}

impl Waiting {
    /// The others that look alike and that it names as ones that wait.
    fn knowing(&self) -> Vec<u64> {
        let waits = self.waits.iter().flat_map(|waits| &waits.by);
        waits
            .filter(|(_, not_past)| !not_past)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Whether what has to be written whole holds what looks like a secret: the arguments, to run them again, and what the
    /// user read. Then none of it is written, and the proposal ends with the program.
    fn holds_a_secret(&self) -> bool {
        let read = |shown: &Shown| json!([shown.title, shown.lines, shown.facts]);
        hidden::has(&self.kept.raw)
            || hidden::has(&read(&self.kept.shown))
            || hidden::has(&read(&self.seen))
    }

    /// What the file of the proposal holds of it.
    fn saved(&self) -> Option<proposals::Again> {
        if self.holds_a_secret() {
            return None;
        }
        // The marks in it end with the program (hidden.rs).
        let shown = |shown: &Shown| Shown {
            body: hidden::plain(&shown.body),
            also: shown
                .also
                .iter()
                .map(|(name, value)| (name.clone(), hidden::plain(value)))
                .collect(),
            ..shown.clone()
        };
        Some(proposals::Again {
            raw: self.kept.raw.clone(),
            shown: shown(&self.kept.shown),
            source: self.kept.source.as_ref().map(proposals::SavedSource::of),
            statement: self.statement.as_ref().map(proposals::SavedStatement::of),
            waits: self
                .waits
                .as_ref()
                .map(|w| w.by.clone())
                .unwrap_or_default(),
            done: self.done.as_ref().map(|d| d.by.clone()).unwrap_or_default(),
            unbooked: self
                .unbooked
                .as_ref()
                .map(|u| u.by.clone())
                .unwrap_or_default(),
            tried: self.tried.as_ref().is_some_and(|tried| tried.had_yes),
            blocked: self.blocked,
            by_question: self.by_question,
            for_press: self.for_press,
            identity: self.identity.clone(),
            effective_login: self.effective_login,
            tried_before: self
                .tried_before
                .as_ref()
                .map(|t| t.by.clone())
                .unwrap_or_default(),
            seen: shown(&self.seen),
            answered: self.answered,
            words: WORDS,
            asked: self.asked,
        })
    }

    /// A proposal from its file.
    fn from_saved(
        saved: proposals::Again,
        bytes: Option<Arc<[u8]>>,
        asked_at: u64,
    ) -> Result<Self, String> {
        let source = match (saved.source, &bytes) {
            (Some(source), Some(bytes)) => Some(source.whole(bytes.clone())),
            _ => None,
        };
        let statement = match (saved.statement, &bytes) {
            (Some(statement), Some(bytes)) => Some(statement.whole(bytes)?),
            (Some(_), None) => return Err("a statement without its file".into()),
            (None, _) => None,
        };
        Ok(Self {
            file_hash: source.as_ref().map(|s| hex(&s.bytes)),
            kept: Kept {
                raw: saved.raw,
                shown: saved.shown,
                source,
            },
            // Every file but a statement is shown before it goes: the statement has its sheet.
            file: bytes.filter(|_| statement.is_none()),
            statement,
            // A session does not outlive the program, and is no thing to write down.
            conversation: None,
            // The words are made once all others are there (`name_the_others`).
            waits: (!saved.waits.is_empty()).then(|| Already {
                by: saved.waits,
                line: line(SECOND, "er wacht nog een voorstel voor hetzelfde"),
            }),
            done: (!saved.done.is_empty()).then(|| Already {
                by: saved.done,
                line: line(DONE_ALREADY, DONE_ONCE),
            }),
            unbooked: (!saved.unbooked.is_empty()).then(|| Already {
                by: saved.unbooked,
                line: line(
                    UNBOOKED,
                    "een factuur hiervan moet eerst geboekt zijn, en was een voorstel",
                ),
            }),
            pays: BTreeSet::new(),
            tried: saved.tried.then(|| Tried {
                what: Unread::NoAnswer,
                had_yes: true,
                why: "dat was voordat EB MCP opnieuw startte".words(),
            }),
            // The version says so (`believed`).
            differed: false,
            blocked: saved.blocked,
            tried_before: (!saved.tried_before.is_empty()).then(|| Already {
                by: saved.tried_before,
                line: line(TRIED_BEFORE, TRIED_ONCE),
            }),
            seen: saved.seen,
            answered: saved.answered,
            // No yes outlives the program: one that had not sent anything has to be given again.
            yes: 0,
            stop_mark: None,
            until: None,
            chat: Now::here().of_before(asked_at, CHAT_APPROVAL_MAX),
            left: false,
            not_done: Vec::new(),
            by_question: saved.by_question,
            for_press: saved.for_press,
            asked: saved.asked,
            shown: BTreeSet::new(),
            declined_version: None,
            calls: 0,
            identity: saved.identity,
            effective_login: saved.effective_login,
            unkept: None,
        })
    }

    /// The words for one that has no file, and why not.
    fn words_of(unkept: Unkept) -> Line {
        let why = match unkept {
            Unkept::Secret => {
                "hierin staat iets dat op een wachtwoord of een andere geheime code lijkt, en dat schrijft EB MCP niet op de schijf"
            }
            Unkept::Disk => "EB MCP kon dit niet op de schijf schrijven",
        };
        line(
            "Let op, wordt niet bewaard",
            ours!(
                "{}. Het voorstel wacht dus alleen zolang EB MCP draait: stopt of herstart het, dan vervalt het en is er niets gewijzigd",
                why
            ),
        )
    }

    /// It is another version by something else than an edit. What the proposal says of its statement after that.
    fn another_edition(&mut self) -> Option<crate::statement::Info> {
        let statement = self.statement.as_mut()?;
        statement.is_another();
        Some(statement.info())
    }

    /// The lines of the proposal as the user reads them: what the queue has to say first, then the tool's own.
    fn lines(&self, stopped: Option<&Stopped>) -> Vec<Line> {
        presented(
            self.said(stopped)
                .into_iter()
                .map(|said| said.line)
                .collect(),
        )
    }

    /// The same, with for each line that says to look first of which kind it is. That comes from where it is made, and not from its
    /// words. What a tool begins with "Let op" is `Mind::Other`.
    fn said(&self, stopped: Option<&Stopped>) -> Vec<Row> {
        let made = match &self.statement {
            Some(statement) => statement.lines(),
            None => self.kept.shown.lines.clone(),
        };
        let mut lines = Vec::new();
        let mut told =
            |kind, line: Option<Line>, by| lines.extend(line.map(|line| Row { kind, line, by }));
        let mut mind = |kind, line| told(kind, line, Vec::new());
        // Told on its own (`Proposal::stopped`).
        mind(None, stopped.map(|s| line("Let op, veranderd", s.words())));
        let tried = self.tried.as_ref().map(|Tried { had_yes, why, what }| match had_yes {
            true if *what == Unread::InvoiceFirst => line(NOT_LOOKED, why),
            true => line(
                NOT_LOOKED,
                ours!("na het akkoord kon EB MCP dit niet eerst nakijken in e-Boekhouden, dus er is niets verstuurd: {}", why),
            ),
            false => line(
                NOT_CHECKED,
                ours!("EB MCP kon net niet in e-Boekhouden kijken of dit nog klopt: {}", why),
            ),
        });
        mind(Some(Mind::NotLooked), tried);
        for (kind, others) in [
            (Mind::TriedBefore, &self.tried_before),
            (Mind::AlreadyDone, &self.done),
            (Mind::Second, &self.waits),
            (Mind::InvoiceWaits, &self.unbooked),
        ] {
            let by = others.iter().flat_map(|one| &one.by).map(|(id, _)| *id);
            let line = others.as_ref().map(|one| one.line.clone());
            told(Some(kind), line, by.collect());
        }
        let mut mind = |kind, line| told(kind, line, Vec::new());
        mind(Some(Mind::NotKept), self.unkept.map(Self::words_of));
        for line in made {
            let kind = line.label.starts_with("Let op").then_some(Mind::Other);
            mind(kind, Some(line));
        }
        lines
    }

    /// What is another than what the user last said yes to.
    fn changed(&self, now: u64) -> Option<Stopped> {
        let differs = crate::again::differs(&self.seen, &self.kept.shown);
        (!differs.is_empty()).then_some(Stopped {
            why: Why::Changed,
            at: now,
            mutation: None,
            differs,
            seen: self.answered,
            before: false,
        })
    }
}

/// What a client asked together lately. In memory only: after a restart a next one begins a group of its own.
struct Batch {
    /// The company, the client, its conversation, and its word for it.
    of: (Uuid, String, Option<String>, String),
    id: String,
    last: u64,
}

struct Inner {
    next: u64,
    /// The moment of the last one that ended and is not in the history any more. Up to then the history does not say all there was; 0 is that
    /// it does.
    lost: u64,
    batches: Vec<Batch>,
    /// The proposals that wait for the user.
    pending: BTreeMap<u64, Waiting>,
    /// The proposals the user said yes to, until their change ended. One may go back to `pending`.
    running: BTreeMap<u64, Waiting>,
    /// Counts the yeses, so each is one of its own (`Waiting::yes`).
    yeses: u64,
    /// The calls that stay open for a proposal.
    listeners: BTreeMap<u64, Vec<oneshot::Sender<Told>>>,
    /// The questions that are open for a proposal, and hear at once when it gets its yes another way.
    asking: BTreeMap<u64, Vec<oneshot::Sender<()>>>,
    open_questions: BTreeMap<u64, Asker>,
    /// How many of these there were, so that each has a number of its own.
    places: u64,
    /// The numbers whose records were cleared: their files go once the history on the disk is without them (`save`).
    cleared: Vec<u64>,
    /// The looks the owner asked for that still go on (`look_only`).
    looking: BTreeMap<u64, std::sync::Weak<()>>,
    /// What was put to the user a while ago, for how long it rests.
    questions: Vec<Questions>,
    /// The changes with a file in the folder of proposals, and how far that file says they are.
    on_disk: BTreeMap<u64, State>,
    /// Oldest first.
    records: VecDeque<Detail>,
}

/// What came of the files of one number at the start (`Approvals::take_in`).
enum Taken {
    Waits(Box<Detail>, Box<Waiting>),
    /// It may have been carried out.
    Unknown,
    Over,
}

/// The label of the line that says that a change may have been carried out before.
const TRIED_BEFORE: &str = "Let op, al eerder verstuurd";

/// What it says when only the file of the proposal still knows it.
const TRIED_ONCE: &str = "deze wijziging, of een deel ervan, ging al eerder naar e-Boekhouden zonder duidelijk antwoord, en kan dus al gebeurd zijn. Dan gebeurt het nu twee keer. Kijk eerst in e-Boekhouden";

/// The label of the line that says that the same waits as well.
const SECOND: &str = "Let op, een tweede";

/// The label of the line that says that an invoice it pays is no booking yet.
const UNBOOKED: &str = "Let op, nog niet geboekt";

/// The tool whose requests are reminders.
const REMINDS: &str = "aanmaning_versturen";

/// The label of the line that says that the same was done already.
const DONE_ALREADY: &str = "Let op, al gedaan";

/// What it says when only the file of the proposal still knows it.
const DONE_ONCE: &str = "deze wijziging, of een deel ervan, is al gedaan. Na akkoord gebeurt het nog een keer. Kijk eerst in e-Boekhouden";

/// How a question was put to the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Put {
    /// How often it was put, with this time.
    pub times: u32,
    /// It is known that the change was asked for in another conversation than this one.
    pub elsewhere: bool,
    /// He can answer in Gideon as well.
    pub gideon: bool,
    /// When it was counted. The words say how long it waits by this moment.
    pub at: u64,
}

/// A change that was on its way when EB MCP stopped: nobody knows whether it came through.
fn stopped_while_running(detail: &mut Detail, now: u64) {
    let tool = &detail.record.proposal.tool;
    let note = crate::tools::unknown_note(tool, STOPPED_WHILE_RUNNING);
    // Its end has the time of now, and it can have stopped days ago.
    let when = format!(
        "{STOPPED_WHILE_RUNNING}, en dat kan eerder zijn geweest dan de tijd die erbij staat"
    );
    let to_the_owner = crate::tools::unknown_for_the_owner(tool, &when);
    let record = &mut detail.record;
    record.status = Status::Unknown;
    record.error = None;
    record.note = Some(to_the_owner);
    detail.result = Some(json!({"status": Status::Unknown.dutch(), "let_op": note}));
    detail.finished_at = Some(now);
}

/// The same, for one that may have come to that already: then it stays as it was.
fn came_to_nothing_known(detail: &mut Detail, now: u64) {
    if detail.record.status != Status::Unknown {
        stopped_while_running(detail, now);
    }
}

fn lapsed(detail: &mut Detail, why: &str, now: u64) {
    let record = &mut detail.record;
    record.status = Status::Lapsed;
    record.decision = Some(Decision::Lapsed);
    record.decided_at = Some(now);
    record.error = Some(why.to_owned());
}

/// A change of which nothing is left but its number: its files cannot be read, and the history does not have it yet.
fn unreadable(id: u64, now: u64) -> Detail {
    let mut detail = Detail {
        record: Record {
            proposal: Proposal {
                id,
                account_id: Uuid::nil(),
                account: "onbekend".into(),
                client: "onbekend".into(),
                tool: String::new(),
                title: "Een wijziging die EB MCP niet meer kan lezen".into(),
                lines: Vec::new(),
                danger: true,
                asked_at: now,
                file: None,
                statement: None,
                revision: 1,
                stopped: None,
                label: String::new(),
                batch: None,
                expires_at: None,
            },
            decided_at: None,
            decision: None,
            status: Status::Running,
            error: None,
            note: None,
            remark: None,
            bulk: false,
            version: APP_VERSION.to_owned(),
            approved_in_chat: None,
            place: None,
            settled_at: None,
            forgotten: false,
        },
        args: Value::Null,
        body: Value::Null,
        result: None,
        log_id: None,
        finished_at: None,
        known: Known::default(),
        facts: None,
        counts_from: None,
        some_done: false,
        yes: None,
        sheet: None,
    };
    stopped_while_running(&mut detail, now);
    detail.record.note = Some(format!(
        "{STOPPED_WHILE_RUNNING}, en de bestanden ervan zijn niet meer te lezen. Er kan iets zijn veranderd. Kijk in e-Boekhouden wat er is gewijzigd rond het moment dat EB MCP stopte. Dat kan eerder zijn dan de tijd die erbij staat."
    ));
    detail
}

/// A proposal from its file, that waits again. The file is not believed further than it has to be: it may have been changed, or
/// come from another place. What the user reads is made anew from what is compared after his yes (`Shown`), so what a yes
/// is given to is what is held against what the tool makes then. Nothing in it makes the question milder: what decides
/// how it is asked follows from the tool, and a moment that has not come yet does not count. The account's own name and what its
/// settings ask come after this (`check_accounts`). What cannot be checked is who asked it and when.
fn believed(detail: &mut Detail, waiting: &mut Waiting, now: u64) {
    use crate::accounts::Kind;
    let record = &mut detail.record;
    // A yes that led to nothing before the program stopped is used up.
    record.status = Status::Waiting;
    record.decision = None;
    record.decided_at = None;
    record.approved_in_chat = None;
    record.place = None;
    record.bulk = false;
    record.error = None;
    record.note = None;
    record.remark = None;
    let proposal = &mut record.proposal;
    let shown = &waiting.kept.shown;
    proposal.title = shown.title.one_line();
    proposal.danger = shown.danger || Kind::of(&proposal.tool, false) != Kind::Change;
    proposal.statement = waiting.statement.as_ref().map(Statement::info);
    proposal.file = match &waiting.kept.source {
        Some(source) if waiting.statement.is_none() => {
            // By what the tool itself reads, and no other argument: its file can have more of them than the call had.
            let (name, pad) = match proposal.tool.as_str() {
                "mutatie_toevoegen" => ("bijlage_naam", "bijlage"),
                _ => ("naam", "pad"),
            };
            let arg = |key: &str| waiting.kept.raw.get(key).and_then(Value::as_str);
            // The window opens it from there, so it is the path in the call or none.
            let said = |path: &&Path| arg(pad).is_some_and(|pad| Path::new(pad.trim()) == *path);
            let path = source.path.as_deref().filter(said);
            let path = path.unwrap_or(Path::new(""));
            // Its name is what the tool will give it: that of the call, or else the one it was uploaded under.
            let name = crate::tools::name_in_call(arg(name), arg(pad));
            let name = name.or_else(|| source.upload.clone());
            let name = name.as_deref().unwrap_or(&source.name);
            Some(Attachment {
                sent: None,
                ..Attachment::new(path, name, &source.bytes)
            })
        }
        _ => None,
    };
    proposal.asked_at = proposal.asked_at.min(now);
    let longest = proposal.asked_at + WAITS.as_millis() as u64;
    proposal.expires_at = Some(proposal.expires_at.map_or(longest, |at| at.min(longest)));
    let before = proposal.stopped.take();
    let at = before.as_ref().map_or(now, |stopped| stopped.at.min(now));
    proposal.stopped = waiting.changed(at);
    if waiting.blocked {
        // Why it could not be made any more is a text; the next look finds it again.
        let mut stopped = proposal.stopped.take().unwrap_or(Stopped {
            why: Why::Changed,
            at,
            mutation: None,
            differs: Vec::new(),
            seen: waiting.answered,
            before: true,
        });
        // What stands there is what it was, also when it differs from the version of before.
        stopped.before = true;
        stopped.why = before.map_or(Why::Changed, |stopped| stopped.why);
        stopped.differs.insert(
            0,
            Differs {
                label: "Nu".into(),
                was: None,
                now: None,
                text: Some("EB MCP kon dit niet meer maken zoals het er staat. Dat was voordat EB MCP opnieuw startte".into()),
                amounts: false,
            },
        );
        proposal.stopped = Some(stopped);
    }
    waiting.differed = proposal.revision > 1;
    detail.facts = kept_facts(shown.facts.as_ref());
    // What it books follows from its request, whatever its file says: one of an older version says nothing.
    let was = shown
        .also
        .iter()
        .find(|(name, _)| name == crate::tools::THE_MUTATION)
        .map(|(_, model)| model);
    let concerns = Concern::of_booking(proposal.account_id, &proposal.tool, &shown.body, was)
        .unwrap_or_else(|| std::mem::take(&mut detail.known.concerns));
    detail.known = Known::asked(proposal.account_id, &proposal.tool, &waiting.kept.raw)
        .built(
            proposal.account_id,
            &proposal.tool,
            shown,
            waiting.kept.source.as_ref(),
        )
        .concerning(concerns);
}

impl Inner {
    /// Puts a record where it belongs by its id, in the place of what the history had of it.
    fn put_back(&mut self, detail: Detail) {
        let id = detail.record.proposal.id;
        match self.records.iter().position(|d| d.record.proposal.id >= id) {
            Some(at) if self.records[at].record.proposal.id == id => self.records[at] = detail,
            Some(at) => self.records.insert(at, detail),
            None => self.records.push_back(detail),
        }
    }

    fn record_mut(&mut self, id: u64) -> Option<&mut Detail> {
        self.records.iter_mut().find(|d| d.record.proposal.id == id)
    }

    fn push(&mut self, detail: Detail) {
        self.records.push_back(detail);
        while self.records.len() > CAPACITY {
            // The oldest of what was not carried out, then of what was, and then of what is `onbekend`, was looked at, and is not of this week. What nobody looked at
            // stays, however many there are: it says that something may have happened.
            let now = now_ms();
            let oldest = |which: &dyn Fn(&Detail) -> bool| self.records.iter().position(which);
            let unknown = |d: &Detail| d.record.status == Status::Unknown;
            let week = RECENT.as_millis() as u64;
            let done = |d: &Detail| d.did_something() && !d.record.status.open() && !unknown(d);
            // First what never happened: what was done, or a part of it, tells that the same went already. Recent mail warnings stay, however many there are.
            let found = oldest(&|d| !d.record.status.open() && !unknown(d) && !done(d))
                .or_else(|| oldest(&|d| done(d) && !d.warns_lately(now)))
                .or_else(|| {
                    oldest(&|d| {
                        unknown(d)
                            && d.record
                                .settled_at
                                .is_some_and(|at| now >= at.saturating_add(week))
                    })
                });
            let Some(oldest) = found else { break };
            let gone = self.records.remove(oldest);
            self.lost = self.lost.max(gone.map_or(0, |gone| gone.ended_at()));
        }
    }
}

/// Which call has the question of a proposal.
struct Asker {
    number: u64,
    conversation: Option<String>,
    /// Taken when its answer is there: from then on nobody takes the question over.
    over: Option<oneshot::Sender<()>>,
}

impl Asker {
    /// Whether a call of this conversation can have the question now.
    fn gives_way_to(&self, conversation: Option<&str>) -> bool {
        self.over.is_some() && self.conversation.as_deref() == conversation
    }
}

/// Held through the look and the whole question, including every part. Dropping a cancelled
/// call releases its place without waiting for the client to disconnect.
pub struct OpenQuestion<'a> {
    approvals: &'a Approvals,
    id: u64,
    number: u64,
    over: oneshot::Receiver<()>,
}

impl OpenQuestion<'_> {
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Ends when a later call of the same conversation has the question now: this one asks no more, and what is answered to it does not count.
    pub async fn taken_over(&mut self) {
        if (&mut self.over).await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// The answer is there, or this call ends the question itself, and from here on it is this one that counts. `false`: a later call has the question, and this one does nothing.
    pub fn has_its_answer(&mut self) -> bool {
        let mut inner = self.approvals.lock();
        let mine = inner.open_questions.get_mut(&self.id);
        let Some(asker) = mine.filter(|asker| asker.number == self.number) else {
            return false;
        };
        asker.over = None;
        true
    }

    pub fn is_taken_over(&self) -> bool {
        let inner = self.approvals.lock();
        inner.open_questions.get(&self.id).map(|a| a.number) != Some(self.number)
    }
}

impl Drop for OpenQuestion<'_> {
    fn drop(&mut self) {
        let mut inner = self.approvals.lock();
        if inner.open_questions.get(&self.id).map(|a| a.number) == Some(self.number) {
            inner.open_questions.remove(&self.id);
        }
    }
}

pub struct Approvals {
    inner: Mutex<Inner>,
    /// Counts every change; `saved` holds the count the file on disk has.
    changes: AtomicU64,
    saved: AtomicU64,
    /// The file `save` writes, set once by `open`. Without it the history lives in memory only.
    file: OnceLock<PathBuf>,
    /// The files of what waits and of what is being sent, set once by `open_in`. Without it they live in memory only.
    folder: OnceLock<Folder>,
    /// Held by `save` from the copy to the rename, so an older copy never lands after a newer one.
    saving: Mutex<()>,
    /// Where a yes goes: what looks and sends (again.rs). Without it nothing can be approved.
    runner: OnceLock<mpsc::UnboundedSender<Work>>,
    /// The request log, whose entry of the call ends with its proposal.
    log: Option<Arc<RequestLog>>,
    /// Gives the mark of the last stop (`stop_by`).
    stop: OnceLock<StopMark>,
    /// How long a question rests after the first time it was put.
    rest_ms: AtomicU64,
}

type StopMark = Box<dyn Fn() -> Option<String> + Send + Sync>;

impl Default for Approvals {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                next: 1,
                lost: 0,
                batches: Vec::new(),
                pending: BTreeMap::new(),
                running: BTreeMap::new(),
                yeses: 0,
                listeners: BTreeMap::new(),
                asking: BTreeMap::new(),
                open_questions: BTreeMap::new(),
                places: 0,
                cleared: Vec::new(),
                looking: BTreeMap::new(),
                questions: Vec::new(),
                on_disk: BTreeMap::new(),
                records: VecDeque::new(),
            }),
            changes: AtomicU64::new(0),
            saved: AtomicU64::new(0),
            file: OnceLock::new(),
            folder: OnceLock::new(),
            saving: Mutex::new(()),
            runner: OnceLock::new(),
            log: None,
            stop: OnceLock::new(),
            rest_ms: AtomicU64::new(REST_MS),
        }
    }
}

/// Where the history lives in the app's config folder. Development builds keep their own file, as the
/// request log does, so a debug build never touches the installed app's history.
pub fn history_file(dir: &Path) -> PathBuf {
    dir.join(if cfg!(debug_assertions) {
        "dev-approvals.json.gz"
    } else {
        "approvals.json.gz"
    })
}

/// A copy without secrets: the mask in the place of each (hidden.rs), and of everything whose name holds a word for one. What
/// the history masks costs no proposal anything, so there a false hit is no loss.
pub fn scrub(value: &Value) -> Value {
    hidden::hide(&scrub_result(value), &|_| MASK.to_owned())
}

/// The same for what a tool gave back, by the names alone: the AI client has to get the outcome of a change that waited, and
/// a link in it is that outcome.
fn scrub_result(value: &Value) -> Value {
    const SECRET_KEYS: [&str; 8] = [
        "password",
        "wachtwoord",
        "token",
        "cookie",
        "secret",
        "authorization",
        "sessionhash",
        "sessionkey",
    ];
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| {
                    let lower = key.to_ascii_lowercase().replace(['-', '_'], "");
                    let secret = SECRET_KEYS.iter().any(|s| lower.contains(s));
                    let kept = if secret && !value.is_null() {
                        Value::String(MASK.to_owned())
                    } else {
                        scrub_result(value)
                    };
                    (key.clone(), kept)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(scrub_result).collect()),
        other => other.clone(),
    }
}

/// What the history keeps of a value: without secrets, and shortened when it is large.
fn kept(value: &Value) -> Value {
    shorten(&scrub(value)).0
}

/// The facts as the history keeps them: without secrets, as whole as the words are. What waits has them as they are (`Kept::shown`).
fn kept_facts(facts: Option<&Facts>) -> Option<Facts> {
    serde_json::from_value(scrub(&serde_json::to_value(facts?).ok()?)).ok()
}

/// A text without secrets.
fn hidden_text(text: &str) -> String {
    match hidden::hide(&json!(text), &|_| MASK.to_owned()) {
        Value::String(text) => text,
        _ => MASK.to_owned(),
    }
}

fn kept_result(value: &Value) -> Value {
    shorten(&scrub_result(value)).0
}

/// `moment` among our words.
pub fn when(ms: u64) -> Words {
    let moment = moment(ms);
    let (day, time) = moment.split_once(' ').unwrap_or_default();
    ours!("{} {}", figures(day.into()), figures(time.into()))
}

/// A moment in the user's own time, "23-12-2026 19:40".
pub fn moment(ms: u64) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(DateTime::from_timestamp_millis)
        .map(|t| t.with_timezone(&Local).format("%d-%m-%Y %H:%M").to_string())
        .unwrap_or_default()
}

impl Approvals {
    /// The queue of an app or server whose calls are in `log`.
    pub fn with_log(log: Arc<RequestLog>) -> Self {
        Self {
            log: Some(log),
            ..Self::default()
        }
    }

    /// Hands every yes to `runner` from now on. `false` when there is one already.
    pub fn run_with(&self, runner: mpsc::UnboundedSender<Work>) -> bool {
        self.runner.set(runner).is_ok()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    fn new_detail(
        inner: &mut Inner,
        ask: Ask,
        technical: Technical,
        now: u64,
        auto: bool,
    ) -> Detail {
        let id = inner.next;
        inner.next += 1;
        let batch = Self::batch(inner, &ask, technical.conversation.as_deref(), now);
        Detail {
            record: Record {
                proposal: Proposal {
                    id,
                    account_id: ask.account_id,
                    account: readable::one_line(&ask.account),
                    client: readable::one_line(&ask.client),
                    tool: ask.tool,
                    title: ask.title.one_line(),
                    lines: presented(ask.lines),
                    danger: ask.danger,
                    asked_at: now,
                    file: ask.file,
                    statement: ask.statement.as_ref().map(Statement::info),
                    revision: 1,
                    stopped: None,
                    label: hidden_text(&readable::one_line(&ask.label)),
                    batch,
                    expires_at: (!auto).then(|| now + WAITS.as_millis() as u64),
                },
                decided_at: auto.then_some(now),
                decision: auto.then_some(Decision::Auto),
                status: if auto {
                    Status::Running
                } else {
                    Status::Waiting
                },
                error: None,
                note: None,
                remark: None,
                version: APP_VERSION.to_owned(),
                bulk: false,
                approved_in_chat: None,
                place: None,
                settled_at: None,
                forgotten: false,
            },
            args: kept(&technical.args),
            body: kept(&technical.body),
            result: None,
            log_id: technical.log_id,
            finished_at: None,
            known: technical.known,
            facts: kept_facts(ask.facts.as_ref()),
            counts_from: None,
            some_done: false,
            yes: None,
            sheet: None,
        }
    }

    /// The id of the group a change belongs to: the same for the same word of one client in one conversation, for one company, as long
    /// as the last one was not long ago. Behind a gateway that puts conversations in one session those can share it.
    fn batch(inner: &mut Inner, ask: &Ask, conversation: Option<&str>, now: u64) -> Option<String> {
        let word = ask.batch.as_deref()?;
        let over = GROUPED.as_millis() as u64;
        inner
            .batches
            .retain(|batch| now < batch.last.saturating_add(over));
        let of = (
            ask.account_id,
            ask.client.clone(),
            conversation.map(str::to_owned),
            word.to_owned(),
        );
        if let Some(batch) = inner.batches.iter_mut().find(|batch| batch.of == of) {
            batch.last = now;
            return Some(batch.id.clone());
        }
        let id = Uuid::new_v4().simple().to_string();
        inner.batches.push(Batch {
            of,
            id: id.clone(),
            last: now,
        });
        Some(id)
    }

    /// Puts a proposal up for the user, on the disk first. The receiver hears what comes of it (`Told`). `Err` when the very
    /// same waits already, unless it is `beside`, the one the client says it means another one next to.
    pub fn ask(
        &self,
        mut ask: Ask,
        mut technical: Technical,
        beside: Option<u64>,
        now: u64,
    ) -> Result<(Proposal, oneshot::Receiver<Told>), NotUp> {
        let (sender, receiver) = oneshot::channel();
        let proposal = {
            let mut inner = self.lock();
            let again = std::mem::take(&mut technical.again);
            let line = Self::bank_line_of(&inner, ask.account_id, &ask.tool, &technical.args, None);
            technical.known.on_bank_line(line);
            let same = Self::open_same(&inner, &technical.known);
            // A statement is held to be the same by what it is now, below: the user can have put the other one on another account.
            if let Some((first, _)) = same.first()
                && ask.statement.is_none()
                && !beside.is_some_and(|beside| same.iter().any(|(id, _)| *id == beside))
            {
                return Err(NotUp::Same(*first));
            }
            if let Some(statement) = &ask.statement
                && let Some(first) = Self::same_file(&inner, None, ask.account_id, statement)
            {
                return Err(NotUp::SameFile(first));
            }
            let of_account = inner.records.iter().filter(|d| {
                d.record.status == Status::Waiting && d.record.proposal.account_id == ask.account_id
            });
            if of_account.count() >= MOST_WAITING {
                return Err(NotUp::TooMany);
            }
            let waits = Self::waits_too(&inner, None, &technical.known, None);
            let done = Self::already(&inner, None, &technical.known, now, &[]);
            let tried_before = Self::warning(&inner, &ask.tool, &technical.known, now);
            let kept = Kept {
                raw: again.raw,
                shown: Shown {
                    title: ask.title.clone(),
                    lines: ask.lines.clone(),
                    danger: ask.danger,
                    body: technical.body.clone(),
                    also: again.also,
                    facts: ask.facts.clone(),
                },
                source: again.source,
            };
            let unbooked = Self::unbooked(&inner, None, ask.account_id, &kept.shown, None);
            let statement = ask.statement.take();
            let conversation = technical.conversation.clone();
            let mut detail = Self::new_detail(&mut inner, ask, technical, now, false);
            detail.record.proposal.statement = statement.as_ref().map(Statement::info);
            // The bytes stay apart from the record: the history and the windows get the proposal without them.
            let file = detail
                .record
                .proposal
                .file
                .as_mut()
                .and_then(|file| file.sent.take());
            let mut waiting = Waiting {
                seen: kept.shown.clone(),
                tried_before,
                answered: false,
                yes: 0,
                stop_mark: None,
                until: None,
                chat: Now::here().within(CHAT_APPROVAL_MAX),
                left: false,
                not_done: Vec::new(),
                file_hash: kept.source.as_ref().map(|s| hex(&s.bytes)),
                by_question: again.by_question,
                for_press: false,
                asked: 0,
                shown: BTreeSet::new(),
                declined_version: None,
                calls: again.calls,
                identity: again.identity,
                effective_login: true,
                kept,
                file,
                statement,
                conversation,
                waits,
                done,
                unbooked,
                pays: BTreeSet::new(),
                tried: None,
                differed: false,
                blocked: false,
                unkept: None,
            };
            let saved = waiting.saved();
            if saved.is_none() && self.folder.get().is_some() {
                waiting.unkept = Some(Unkept::Secret);
            }
            detail.record.proposal.lines = waiting.lines(None);
            let proposal = detail.record.proposal.clone();
            if saved.is_none() {
                log::warn!(
                    "proposal {}: it looks like it holds a secret, so it is not kept on the disk",
                    proposal.id
                );
            } else if let Some(folder) = self.folder.get() {
                let saved = Saved {
                    state: State::Waiting,
                    detail: detail.for_folder(),
                    waiting: saved,
                };
                let bytes = waiting.kept.source.as_ref().map(|s| &*s.bytes);
                folder
                    .put(proposal.id, &saved, bytes)
                    .map_err(NotUp::NotKept)?;
                inner.on_disk.insert(proposal.id, State::Waiting);
            }
            inner.push(detail);
            inner.pending.insert(proposal.id, waiting);
            inner.listeners.insert(proposal.id, vec![sender]);
            proposal
        };
        self.changed();
        Ok((proposal, receiver))
    }

    /// The other proposal that reads the same file in on the same account and is not over: it waits, runs, or ended without anybody knowing
    /// how, until the owner looked.
    fn same_file(
        inner: &Inner,
        id: Option<u64>,
        account: Uuid,
        statement: &Statement,
    ) -> Option<u64> {
        Self::same_file_of(inner, id, account, statement, true)
    }

    /// `waits`: also one that only waits. That one is in the way of another one beside it, and not of a yes.
    fn same_file_of(
        inner: &Inner,
        id: Option<u64>,
        account: Uuid,
        statement: &Statement,
        waits: bool,
    ) -> Option<u64> {
        // By the number of the account at e-Boekhouden, as in `imported.rs`: one administration can stand here twice.
        let is_this = |sha256: &str, ledger: Option<&crate::statement::Ledger>| {
            let ids = (
                ledger.map(|one| one.id),
                statement.account().map(|one| one.id),
            );
            sha256 == statement.sha256 && ids.0 == ids.1
        };
        let of = |detail: &&Detail| {
            let proposal = &detail.record.proposal;
            if id == Some(proposal.id) {
                return false;
            }
            let open = inner.pending.get(&proposal.id).filter(|_| waits);
            let open = open.or_else(|| inner.running.get(&proposal.id));
            match open.and_then(|waiting| waiting.statement.as_ref()) {
                Some(other) => is_this(&other.sha256, other.account()),
                None if !detail.record.to_settle() || proposal.statement.is_none() => false,
                None => match &detail.sheet {
                    Some(other) => is_this(&other.sha256, other.account()),
                    // One of before 0.19.0 does not say which file it was, nor where it went. Then it can be this one.
                    None => proposal.account_id == account,
                },
            }
        };
        let found = inner.records.iter().find(of);
        found.map(|detail| detail.record.proposal.id)
    }

    /// The one that is in the way of a yes to this one: the same file on the same account runs, or nobody knows what became of it. That is looked
    /// at when one is put up or gets another account as well, but the account of one that waits can go at e-Boekhouden, and then it is another.
    pub fn in_the_way(&self, id: u64) -> Option<u64> {
        Self::in_the_way_of(&self.lock(), id)
    }

    fn in_the_way_of(inner: &Inner, id: u64) -> Option<u64> {
        let statement = inner.pending.get(&id)?.statement.as_ref()?;
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id)?;
        let account = detail.record.proposal.account_id;
        Self::same_file_of(inner, Some(id), account, statement, false)
    }

    /// Whether what was written down of an import (`imported.rs`) went, or can have gone. One the history does not have any more counts.
    pub fn may_have_gone(&self, id: u64, asked_at: u64) -> bool {
        Self::went(&self.lock(), id, asked_at)
    }

    fn went(inner: &Inner, id: u64, asked_at: u64) -> bool {
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id);
        detail.is_none_or(|detail| {
            let status = detail.record.status;
            detail.record.proposal.asked_at != asked_at
                || matches!(status, Status::Done | Status::Running)
                || Self::in_doubt(detail)
        })
    }

    /// Looks up anew what was read in before on the account of a statement that waits. When it says something else by that it is another
    /// version: whoever is asked for a yes reads it. An error is that it cannot be looked up, and then nothing may be asked.
    pub fn know_again(
        &self,
        id: u64,
        known: impl Fn(&Statement, Went<'_>) -> Result<Arc<ReadBefore>, String>,
    ) -> Result<(), String> {
        let mut inner = self.lock();
        let Some(at) = inner
            .records
            .iter()
            .position(|d| d.record.proposal.id == id)
        else {
            return Ok(());
        };
        let proposal = &inner.records[at].record.proposal;
        let this = (id, proposal.asked_at);
        let waiting = inner.pending.get(&id);
        let Some(statement) = waiting.and_then(|waiting| waiting.statement.as_ref()) else {
            return Ok(());
        };
        // By its moment as well: after a history that was lost a number is given out once more.
        let went = |other: u64, asked_at: u64| {
            (other, asked_at) != this && Self::went(&inner, other, asked_at)
        };
        let now = known(statement, &went)?;
        if now == statement.known {
            return Ok(());
        }
        let stopped = inner.records[at].record.proposal.stopped.clone();
        let Some(waiting) = inner.pending.get_mut(&id) else {
            return Ok(());
        };
        if let Some(statement) = &mut waiting.statement {
            statement.knows(now);
        }
        let lines = waiting.lines(stopped.as_ref());
        // After a start it is looked up for the first time, and says what it said before.
        if lines == inner.records[at].record.proposal.lines {
            return Ok(());
        }
        let info = inner
            .pending
            .get_mut(&id)
            .and_then(Waiting::another_edition);
        let proposal = &mut inner.records[at].record.proposal;
        (proposal.lines, proposal.statement) = (lines, info);
        proposal.revision += 1;
        self.keep_version(&mut inner, id, true);
        drop(inner);
        self.changed();
        Ok(())
    }

    /// How many invoices surely went out by mail in this time, and how many reminders. `None` when that cannot be said: one of them has an end
    /// that nobody knows, or went in part, or the history forgot what was in it.
    pub fn sent_between(&self, since: u64, until: u64) -> (Option<u64>, Option<u64>) {
        let inner = self.lock();
        if inner.lost >= since.max(1) {
            return (None, None);
        }
        let of = |tools: &[&str], many: &dyn Fn(&Value) -> Option<u64>| {
            let those = inner.records.iter().filter(|detail| {
                let record = &detail.record;
                tools.contains(&record.proposal.tool.as_str())
                    && !record.status.open()
                    && (since..until).contains(&detail.ended_at())
            });
            let one = |detail: &Detail| match detail.record.status {
                Status::Done => many(&detail.result.as_ref()?["data"]),
                _ if Self::in_doubt(detail) => None,
                _ => Some(0),
            };
            those.map(one).try_fold(0_u64, |sum, one| Some(sum + one?))
        };
        let invoices = of(
            &["factuur_mailen", "facturen_mailen"],
            &|data| match data["verstuurd"].as_array() {
                Some(all) => u64::try_from(all.len()).ok(),
                None => data["verstuurd_aan"].as_str().map(|_| 1),
            },
        );
        let reminders = of(&["aanmaning_versturen"], &|data| data["verstuurd"].as_u64());
        (invoices, reminders)
    }

    /// Every statement that is not over, or ended within what the history keeps, the newest first: its number, whose it is, and how it
    /// was. `same`: only this file.
    pub fn statements(&self, same: Option<&str>) -> Vec<(u64, Uuid, Sheet)> {
        let inner = self.lock();
        let of = |detail: &Detail| {
            let proposal = &detail.record.proposal;
            let open = inner.pending.get(&proposal.id);
            let open = open.or_else(|| inner.running.get(&proposal.id));
            let is = |sha256: &str| same.is_none_or(|same| same == sha256);
            let sheet = match open.and_then(|waiting| waiting.statement.as_ref()) {
                Some(statement) => is(&statement.sha256).then(|| statement.sheet()),
                None => detail
                    .sheet
                    .as_deref()
                    .filter(|one| is(&one.sha256))
                    .cloned(),
            };
            sheet.map(|sheet| (proposal.id, proposal.account_id, sheet))
        };
        let mut all: Vec<_> = inner.records.iter().filter_map(of).collect();
        all.sort_by_key(|(id, ..)| std::cmp::Reverse(*id));
        all
    }

    /// The statement of a proposal that has not ended, as it is now.
    pub fn open_statement(&self, id: u64) -> Option<Statement> {
        Self::statement_in(&self.lock(), id)
    }

    fn statement_in(inner: &Inner, id: u64) -> Option<Statement> {
        let open = inner.pending.get(&id).or_else(|| inner.running.get(&id));
        open.and_then(|waiting| waiting.statement.clone())
    }

    /// A proposal with its statement and, when that is over, how it was: of one moment, so that they are of one version.
    pub fn with_statement(&self, id: u64) -> Option<WithStatement> {
        let inner = self.lock();
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id)?;
        let mut sheet = detail.sheet.as_deref().cloned();
        // Nothing of it surely went, so it has no lines that did.
        if detail.record.status == Status::Failed && !Self::in_doubt(detail) {
            sheet = sheet.map(|sheet| Sheet {
                lines: Vec::new(),
                ..sheet
            });
        }
        let open = Self::statement_in(&inner, id);
        let result = detail.result.clone();
        Some((Self::whole_of(&inner, detail), open, sheet, result))
    }

    /// Whether the owner gave it in Gideon. Nothing an AI client does or may do is about that one.
    pub fn is_of_the_owner(&self, id: u64) -> bool {
        let inner = self.lock();
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id);
        detail.is_some_and(|detail| detail.record.proposal.is_of_the_owner())
    }

    /// As a history that has all there ever was.
    #[cfg(test)]
    pub fn nothing_was_lost(&self) {
        self.lock().lost = 0;
    }

    /// As one of before 0.19.0 stands in the history.
    #[cfg(test)]
    pub fn as_before_the_sheets(&self, id: u64) {
        self.lock().record_mut(id).unwrap().sheet = None;
    }

    /// Whether it is not over yet, in one way or the other.
    pub fn waits_or_runs(&self, id: u64) -> bool {
        let inner = self.lock();
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id);
        detail.is_some_and(|detail| detail.record.status.open())
    }

    /// Whether there is one with this number that an AI client may hear of.
    pub fn is_for_a_client(&self, id: u64) -> bool {
        let inner = self.lock();
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id);
        detail.is_some_and(|detail| !detail.record.proposal.is_of_the_owner())
    }

    /// What there is to say yes to is about to be shown to somebody: from here on a change makes another edition of it.
    pub fn give_out(&self, id: u64, seen: AsShown<'_>) -> Result<(), NotAnswered> {
        let mut inner = self.lock();
        if !Self::answerable(&inner, id, seen)? {
            return Err(NotAnswered::Running);
        }
        let waiting = inner.pending.get_mut(&id);
        if let Some(statement) = waiting.and_then(|waiting| waiting.statement.as_mut())
            && !std::mem::replace(&mut statement.given_out, true)
        {
            self.keep_version(&mut inner, id, true);
        }
        Ok(())
    }

    /// What waits as well and is the same, or does the same thing in other words. `named`: only those of these, that a proposal
    /// says already. With each whether a yes may not go past it: `false` for one that only looks alike (`Known::only_alike`). A yes to
    /// a version that named such a one was given knowing it, so that stays named when it was booked meanwhile, and makes no new version.
    fn waits_too(
        inner: &Inner,
        id: Option<u64>,
        known: &Known,
        named: Option<&[(u64, bool)]>,
    ) -> Option<Already> {
        let (mut by, mut same, mut told) = (Vec::new(), Vec::new(), Vec::new());
        for detail in &inner.records {
            let proposal = &detail.record.proposal;
            let said = named.map(|named| named.iter().find(|(other, _)| *other == proposal.id));
            let there = match detail.record.status {
                Status::Waiting => true,
                Status::Running | Status::Done => matches!(said, Some(Some((_, false)))),
                _ => false,
            };
            if !there || Some(proposal.id) == id || said == Some(None) {
                continue;
            }
            let this = (proposal.id, proposal.asked_at);
            if detail.known.is(known) {
                same.push(this);
            } else if let Some(name) = known.shared_once(&detail.known) {
                // Which is which: two that look alike are told apart by their numbers and nothing else.
                let which = match (detail.known.invoices(), known.invoices()) {
                    (there, here) if there.is_empty() || here.is_empty() => Words::default(),
                    (there, here) => ours!(". Daar is het {}, hier {}", there, here),
                };
                told.push(ours!(
                    "dit staat ook in {}: {}{}",
                    Self::named(&[this]),
                    Self::called(name),
                    which
                ));
            } else {
                continue;
            }
            by.push((proposal.id, !known.only_alike(&detail.known)));
        }
        if !same.is_empty() {
            told.insert(
                0,
                ours!(
                    "precies dezelfde wijziging wacht al als {}",
                    Self::named(&same)
                ),
            );
        }
        (!by.is_empty()).then(|| Already {
            by,
            line: line(
                SECOND,
                ours!("{}\nZeg je op meer dan een van deze voorstellen ja, dan wordt het vaker gedaan", Words::join(told, "\n")),
            ),
        })
    }

    /// The invoices a payment is for that are no booking yet, since they are a proposal of the same company that waits or runs.
    /// `named` as in `waits_too`: who gives the one its yes and then the other did both knowing it, so nothing changes in between.
    fn unbooked(
        inner: &Inner,
        id: Option<u64>,
        account: Uuid,
        shown: &Shown,
        named: Option<&[(u64, bool)]>,
    ) -> Option<Already> {
        let payments = &shown.facts.as_ref()?.booking.as_ref()?.payments;
        let paid_by = soort_of(&shown.body)?;
        let same = |one: &str, other: &str| crate::write::same_invoice(one.trim(), other.trim());
        let (mut by, mut told) = (Vec::new(), Vec::new());
        for detail in &inner.records {
            let proposal = &detail.record.proposal;
            let number = proposal.id;
            let there = match (detail.record.status, named) {
                (Status::Waiting | Status::Running, None) => true,
                (Status::Waiting | Status::Running | Status::Done, Some(named)) => {
                    named.iter().any(|(other, _)| *other == number)
                }
                _ => false,
            };
            // One that changes a mutation is about an invoice that is booked.
            let books = proposal.tool == "mutatie_toevoegen" && proposal.account_id == account;
            if !there || !books || Some(number) == id {
                continue;
            }
            let waiting = inner
                .pending
                .get(&number)
                .or_else(|| inner.running.get(&number));
            let (facts, body) = waiting.map_or((&detail.facts, &detail.body), |waiting| {
                (&waiting.kept.shown.facts, &waiting.kept.shown.body)
            });
            let Some(booking) = facts.as_ref().and_then(|facts| facts.booking.as_ref()) else {
                continue;
            };
            if !soort_of(body).is_some_and(|soort| paid_by.pays(soort)) {
                continue;
            }
            let (Some(relation), Some(invoice)) = (&booking.relation, &booking.invoice) else {
                continue;
            };
            let paid = payments.iter().any(|payment| {
                let its = payment.invoice.as_ref();
                payment.relation.id == relation.id && its.is_some_and(|its| same(its, invoice))
            });
            if paid {
                by.push((number, false));
                told.push(ours!(
                    "eerst moet voorstel {} geboekt zijn, dat is factuur {}",
                    number,
                    theirs(invoice)
                ));
            }
        }
        (!by.is_empty()).then(|| Already {
            by,
            line: line(UNBOOKED, Words::join(told, "\n")),
        })
    }

    /// Puts a payment back when its yes has its turn and an invoice it is for did not become a booking: e-Boekhouden would not find it.
    /// The yeses of one company go one after the other, so what got its yes before this one has ended by now. `false`: it can go.
    ///
    /// When the proposal did not name that invoice it waits as another version, that says so.
    pub fn waits_for_its_invoice(&self, id: u64, turn: Turn) -> bool {
        let inner = self.lock();
        let of = |id: u64| inner.records.iter().find(|d| d.record.proposal.id == id);
        let waiting = Self::of_turn(&inner, id, turn).filter(|_| matches!(turn, Turn::Yes(_)));
        let Some((waiting, detail)) = waiting.zip(of(id)) else {
            return false;
        };
        let ids = |some: &Option<Already>| -> BTreeSet<u64> {
            let by = some.iter().flat_map(|one| &one.by);
            by.map(|(other, _)| *other).collect()
        };
        let said = ids(&waiting.unbooked);
        let mut all = &said | &waiting.pays;
        // And one that came after the yes.
        all.extend(ids(&Self::unbooked_of(&inner, detail, waiting)));
        // It stays to be read until the next look, so it says how it was.
        let how = |other: &u64| {
            Some(match of(*other).map(|d| d.record.status) {
                Some(Status::Done) => return None,
                Some(Status::Waiting) => "wachtte nog op akkoord",
                Some(Status::Running) => "was nog bezig",
                Some(Status::Failed) => "was mislukt",
                Some(Status::Unknown) => "was misschien geboekt en misschien niet",
                Some(_) => "ging niet door",
                None => "was niet meer terug te vinden",
            })
        };
        let not_booked: Vec<(u64, &'static str)> = all
            .iter()
            .filter_map(|other| Some((*other, how(other)?)))
            .collect();
        if not_booked.is_empty() {
            return false;
        }
        let another = not_booked.iter().any(|(other, _)| !said.contains(other));
        let told = not_booked
            .iter()
            .map(|(other, how)| ours!("voorstel {} {}", other, how));
        let why = ours!(
            "eerst moest de factuur geboekt zijn die hiermee betaald wordt, en dat was zij niet, dus er is niets verstuurd: {}",
            Words::join(told, ", ")
        );
        drop(inner);
        self.reopen(id, turn, |waiting, _| {
            waiting.tried = Some(Tried {
                what: Unread::InvoiceFirst,
                had_yes: true,
                why,
            });
            another
        });
        true
    }

    /// The invoices this one is for that are no booking at this moment, whatever it said of them.
    fn unbooked_of(inner: &Inner, detail: &Detail, waiting: &Waiting) -> Option<Already> {
        let proposal = &detail.record.proposal;
        let shown = &waiting.kept.shown;
        Self::unbooked(inner, Some(proposal.id), proposal.account_id, shown, None)
    }

    /// In which order several get their yes: the oldest first, for a later one names the ones before it that look alike. What pays an
    /// invoice that is among them goes after all the others, or it would leave before that one is booked. Also when it does not name that
    /// one yet, since nobody looked after it came.
    fn in_turn(inner: &Inner, ids: &mut [(u64, Option<u64>)]) {
        let all: BTreeSet<u64> = ids.iter().map(|(id, _)| *id).collect();
        let pays_one = |id: &u64| {
            let detail = inner.records.iter().find(|d| d.record.proposal.id == *id);
            let Some((waiting, detail)) = inner.pending.get(id).zip(detail) else {
                return false;
            };
            let of_it = Self::unbooked_of(inner, detail, waiting);
            of_it.is_some_and(|of_it| of_it.by.iter().any(|(other, _)| all.contains(other)))
        };
        ids.sort_by_cached_key(|(id, _)| (pays_one(id), *id));
    }

    /// The name of something that is done once, when it is still known.
    fn called(name: &str) -> Words {
        if name.is_empty() {
            "hetzelfde".words()
        } else {
            theirs(name)
        }
    }

    /// The bank line an edited mutation was booked from: an edit does not say it, and that line stays used.
    /// `id`: of the edit, when it is among the records.
    fn bank_line_of(
        inner: &Inner,
        account: Uuid,
        tool: &str,
        args: &Value,
        id: Option<u64>,
    ) -> Option<Concern> {
        let number = args["nr"].as_u64().filter(|_| tool == "mutatie_wijzigen")?;
        // By its hash: the history can have been cleared of the number.
        let mutation = Some(hash(&json!([account, "mutatie", number])));
        inner
            .records
            .iter()
            .filter(|d| Some(d.record.proposal.id) != id && d.mutation_key() == mutation)
            .flat_map(|d| &d.known.concerns)
            .find(|c| c.is_bank_line)
            .cloned()
    }

    /// The same for one among the records.
    fn keep_the_bank_line(inner: &mut Inner, id: u64) {
        let at = inner
            .records
            .iter()
            .position(|d| d.record.proposal.id == id);
        if let Some(at) = at
            && inner.records[at].record.proposal.tool == "mutatie_wijzigen"
        {
            let mut detail = inner.records[at].clone();
            Self::with_its_bank_line(inner, &mut detail);
            inner.records[at] = detail;
        }
    }

    fn with_its_bank_line(inner: &Inner, detail: &mut Detail) {
        let proposal = &detail.record.proposal;
        let (account, id) = (proposal.account_id, Some(proposal.id));
        let line = Self::bank_line_of(inner, account, &proposal.tool, &detail.args, id);
        detail.known.on_bank_line(line);
    }

    /// Whether the mutation a booking made is not that any more: it was deleted here after it, so booking it anew is no second
    /// time, or edited into something else, and then the edit says what it is.
    fn overtaken(inner: &Inner, booking: &Detail) -> bool {
        Self::after_it(inner, booking, |d| {
            let proposal = &d.record.proposal;
            proposal.tool == "mutatie_verwijderen"
                || proposal.tool == "mutatie_wijzigen" && !d.known.concerns.is_empty()
        })
    }

    /// Whether it was deleted. For the very same change only that counts: it was carried out, whatever became of it later.
    fn deleted(inner: &Inner, booking: &Detail) -> bool {
        Self::after_it(inner, booking, |d| {
            d.record.proposal.tool == "mutatie_verwijderen"
        })
    }

    /// Whether something like that was done here to the mutation of a booking, after it.
    fn after_it(inner: &Inner, booking: &Detail, which: impl Fn(&Detail) -> bool) -> bool {
        let Some(mutation) = booking.mutation_key() else {
            return false;
        };
        let when = |d: &Detail| (d.finished_at, d.record.proposal.id);
        inner.records.iter().any(|d| {
            which(d)
                && d.record.status == Status::Done
                && when(d) > when(booking)
                && d.mutation_key().as_ref() == Some(&mutation)
        })
    }

    /// Who did, or is doing, what this change does: the very same since it was asked at `since`, the same thing that is
    /// done once, whenever that was, or something that went to the same one in the week before that (`Concern::lately`). It warns and forbids nothing: two
    /// real invoices can have one amount and one day.
    /// `knowing`: those that look alike and that the user reads of already as ones that wait.
    fn already(
        inner: &Inner,
        id: Option<u64>,
        known: &Known,
        since: u64,
        knowing: &[u64],
    ) -> Option<Already> {
        let mut by = Vec::new();
        let mut told = Vec::new();
        let mut only_reminders = true;
        for detail in &inner.records {
            let record = &detail.record;
            let done = record.status == Status::Done;
            if Some(record.proposal.id) == id
                || knowing.contains(&record.proposal.id)
                || !(done || record.status == Status::Running)
            {
                continue;
            }
            let once = known
                .shared_once(&detail.known)
                .filter(|_| !Self::overtaken(inner, detail));
            let same = detail.known.is(known)
                && (!done || detail.finished_at.is_some_and(|at| at >= since))
                && !Self::deleted(inner, detail);
            if let Some(reminded) = Self::reminded(detail, known, since) {
                by.push((record.proposal.id, done));
                told.push(reminded);
                continue;
            }
            if once.is_none() && !same {
                continue;
            }
            let (what, done_word) = match once {
                Some(name) => (Self::called(name), "geboekt"),
                None => ("precies dezelfde wijziging".words(), "gedaan"),
            };
            let who = Self::named(&[(record.proposal.id, record.proposal.asked_at)]);
            only_reminders = false;
            by.push((record.proposal.id, done));
            told.push(if done {
                ours!(
                    "al {} als {}{}: {}",
                    done_word,
                    detail.booked_as(),
                    who,
                    what
                )
            } else {
                ours!("loopt op dit moment als {}: {}", who, what)
            });
        }
        (!by.is_empty()).then(|| Already {
            by,
            line: line(
                DONE_ALREADY,
                ours!(
                    "{}\n{}",
                    Words::join(told, "\n"),
                    match only_reminders {
                        true => "Na akkoord gaat er nog een uit",
                        false => "Na akkoord gebeurt het nog een keer",
                    }
                ),
            ),
        })
    }

    /// Which reminders of `known` went in the week before `since`, or may have gone, by this change: to whom, when, and how that ended when there is
    /// something to say of it. One rule for each way it can have ended, so that nobody gets a second one without a word.
    fn reminded(detail: &Detail, known: &Known, since: u64) -> Option<Words> {
        /// The user reads it in a question.
        const NAMED: usize = 25;
        const INVOICES: usize = 3;
        const ENDED: usize = 400;
        let record = &detail.record;
        let runs = record.status == Status::Running;
        let week = since.saturating_sub(RECENT.as_millis() as u64);
        let at = detail.ended_at();
        if !runs && !(at >= week && (detail.did_something() || Self::in_doubt(detail))) {
            return None;
        }
        let both = known.both_remind(&detail.known);
        // Somebody else of these can have got one as well, and nobody can tell any more.
        let more = known.may_remind_the_same(&detail.known, record.proposal.account_id);
        let more = more.then_some("Van een deel is hier niet meer bekend aan wie: kijk in e-Boekhouden bij de open posten of deze relaties er een kregen");
        if both.is_empty() {
            return Some(ours!(
                "op {} gingen er al herinneringen uit, als voorstel {}. {}",
                when(at),
                record.proposal.id,
                more?
            ));
        }
        // Each relatie counts once, however many invoices it has.
        let one = |(name, invoices): &(&str, Vec<&str>)| {
            let mut told: Vec<Words> = invoices.iter().take(INVOICES).map(theirs).collect();
            if let Some(more) = invoices.len().checked_sub(INVOICES + 1) {
                told.push(ours!("en nog {}", more + 1));
            }
            match told.is_empty() {
                true => Self::called(name),
                false => {
                    ours!(
                        "{} ({} {})",
                        Self::called(name),
                        match invoices.len() {
                            1 => "factuur",
                            _ => "facturen",
                        },
                        Words::join(told, ", ")
                    )
                }
            }
        };
        let mut told: Vec<Words> = both.iter().take(NAMED).map(one).collect();
        if let Some(more) = both.len().checked_sub(NAMED + 1) {
            told.push(ours!("en nog {} andere", more + 1));
        }
        let (id, told) = (record.proposal.id, Words::join(told, ", "));
        let how = match record.status {
            Status::Running => {
                return Some(ours!(
                    "op dit moment gaat er al een herinnering uit, als voorstel {}, voor {}",
                    id,
                    told
                ));
            }
            Status::Done => "ging er al een herinnering uit",
            Status::Failed => "gingen er al herinneringen uit, en toen stopte het",
            _ => "ging er misschien al een herinnering uit, zonder duidelijk antwoord",
        };
        let ended = record.note.as_deref().or(record.error.as_deref());
        let ended =
            ended.map(|ended| ours!("\nZo eindigde het: {}", message(cut_short(ended, ENDED))));
        Some(ours!(
            "op {} {}. Dat was voorstel {}, voor {}{}{}",
            when(at),
            how,
            id,
            told,
            ended.unwrap_or_default(),
            more.map_or_else(Words::default, |more| ours!(". {}", more))
        ))
    }

    /// What a waiting proposal says of others from now on: `now`, as the history has it, after it said `before`. What was over stays
    /// over, also when the history was cleared or let go of what it was. `only_file`: the words when nothing else knows it.
    fn goes_on(
        inner: &Inner,
        before: Option<&Already>,
        now: Option<Already>,
        only_file: &'static str,
    ) -> Option<Already> {
        let Some(before) = before else {
            return now;
        };
        let forgotten = |id: u64| {
            let record = inner.records.iter().find(|d| d.record.proposal.id == id);
            record.is_none_or(|d| d.known == Known::default())
        };
        let mut by: Vec<(u64, bool)> = before
            .by
            .iter()
            .filter(|(id, over)| *over && forgotten(*id))
            .copied()
            .collect();
        let gone = !by.is_empty();
        by.extend(now.iter().flat_map(|now| &now.by));
        by.sort_unstable();
        // Nothing new: the words of before can name what the history does not have any more.
        if by == before.by && (gone || now.is_none()) {
            return (!by.is_empty()).then(|| before.clone());
        }
        let mut told: Vec<Words> = now.map(|now| now.line.value).into_iter().collect();
        if gone {
            told.push(only_file.words());
        }
        (!by.is_empty()).then(|| Already {
            by,
            line: line(&before.line.label, Words::join(told, "\n")),
        })
    }

    /// What proposal `id` says from now on of what was done and of what may have been.
    fn told_by_now(
        inner: &Inner,
        id: u64,
        known: &Known,
        tool: &str,
        since: u64,
        said: (Option<&Already>, Option<&Already>),
        knowing: &[u64],
    ) -> (Option<Already>, Option<Already>) {
        let done = Self::already(inner, Some(id), known, since, knowing);
        // What went out in the week before it was asked counts as long as it waits.
        let tried = Self::warning(inner, tool, known, since);
        (
            Self::goes_on(inner, said.0, done, DONE_ONCE),
            Self::goes_on(inner, said.1, tried, TRIED_ONCE),
        )
    }

    /// Holds a waiting proposal against what was done, is being done, or went out without a clear answer by now. When there is
    /// something new to say it is a new version: a yes to it without that does not count.
    fn hear(&self, inner: &mut Inner, id: u64) {
        let Some((known, tool, asked_at, account)) = inner.record_mut(id).map(|d| {
            let proposal = &d.record.proposal;
            let tool = proposal.tool.clone();
            (
                d.known.clone(),
                tool,
                proposal.asked_at,
                proposal.account_id,
            )
        }) else {
            return;
        };
        let Some(waiting) = inner.pending.get(&id) else {
            return;
        };
        let said = (waiting.done.as_ref(), waiting.tried_before.as_ref());
        let by = |one: Option<&Already>| one.map(|one| one.by.clone());
        let before = (by(said.0), by(said.1), by(waiting.waits.as_ref()));
        let unbooked_before = by(waiting.unbooked.as_ref());
        let shown = &waiting.kept.shown;
        let unbooked =
            |named: Option<&[(u64, bool)]>| Self::unbooked(inner, Some(id), account, shown, named);
        let knowing = waiting.knowing();
        let (mut done, mut tried) =
            Self::told_by_now(inner, id, &known, &tool, asked_at, said, &knowing);
        // One that came after it is no reason for a new version, and one it named that does not wait any more is.
        let named = before.2.as_deref().unwrap_or_default();
        let waits = Self::waits_too(inner, Some(id), &known, Some(named));
        let still_unbooked = unbooked(Some(unbooked_before.as_deref().unwrap_or_default()));
        let changed = before != (by(done.as_ref()), by(tried.as_ref()), by(waits.as_ref()))
            || unbooked_before != by(still_unbooked.as_ref());
        let all = changed.then(|| {
            let waits = Self::waits_too(inner, Some(id), &known, None);
            (waits, unbooked(None))
        });
        if changed && !knowing.is_empty() {
            // The next version says of each how it is by then.
            (done, tried) = Self::told_by_now(inner, id, &known, &tool, asked_at, said, &[]);
        }
        let Some(waiting) = inner.pending.get_mut(&id) else {
            return;
        };
        (waiting.done, waiting.tried_before) = (done, tried);
        let Some(all) = all else { return };
        (waiting.waits, waiting.unbooked) = all;
        waiting.differed = true;
        let info = waiting.another_edition();
        let waiting = waiting.clone();
        if let Some(detail) = inner.record_mut(id) {
            let proposal = &mut detail.record.proposal;
            proposal.statement = info;
            proposal.revision += 1;
            proposal.lines = waiting.lines(proposal.stopped.as_ref());
        }
        self.keep_version(inner, id, true);
    }

    /// What the user reads when this change, or a part of it, went out not long ago and nobody knows whether it came through.
    fn warning(inner: &Inner, tool: &str, known: &Known, now: u64) -> Option<Already> {
        let look = crate::tools::where_to_look(tool);
        let mut told = Vec::new();
        // Of reminders each says to whom it went, also when it is the very same.
        let mut by: Vec<(u64, bool)> = Vec::new();
        for detail in inner.records.iter().filter(|d| Self::in_doubt(d)) {
            if let Some(reminded) = Self::reminded(detail, known, now) {
                by.push((detail.record.proposal.id, true));
                told.push(ours!("{}\nKijk eerst {}", reminded, look));
            }
        }
        let reminded: BTreeSet<u64> = by.iter().map(|(id, _)| *id).collect();
        let tried = Self::unknown_same(inner, known, now);
        let tried: Vec<_> = tried
            .into_iter()
            .filter(|(id, _)| !reminded.contains(id))
            .collect();
        by.extend(tried.iter().map(|(id, _)| (*id, true)));
        // One of which a part went says which part, in the words it ended with.
        let part_of = |id: u64| {
            let detail = inner.records.iter().find(|d| d.record.proposal.id == id);
            detail.filter(|d| d.record.status == Status::Failed)
        };
        let mut shared_all = Self::unknown_shared(inner, known, now);
        shared_all.retain(|(id, ..)| !reminded.contains(id));
        let ids: BTreeSet<u64> = tried
            .iter()
            .map(|(id, _)| *id)
            .chain(shared_all.iter().map(|(id, ..)| *id))
            .collect();
        for one in ids.iter().filter_map(|id| part_of(*id)) {
            /// More than enough to name hundreds of invoices, and never a whole question.
            const MOST: usize = 1_500;
            let ended = match one.record.error.as_deref() {
                Some(error) => ours!("Zo eindigde het: {}", message(cut_short(error, MOST))),
                None => "De details zijn gewist. Kijk eerst in e-Boekhouden wat er al is gedaan."
                    .words(),
            };
            told.push(ours!(
                "een deel hiervan is al uitgevoerd: {} stopte onderweg. Dat deel gebeurt nu nog een keer, als het hier weer bij staat. {}",
                Self::named(&[(one.record.proposal.id, one.record.proposal.asked_at)]),
                ended
            ));
        }
        by.extend(
            ids.iter()
                .filter(|id| part_of(**id).is_some())
                .map(|id| (*id, true)),
        );
        let tried: Vec<(u64, u64)> = tried
            .into_iter()
            .filter(|(id, _)| part_of(*id).is_none())
            .collect();
        if !tried.is_empty() {
            told.push(ours!(
                "precies dezelfde wijziging ging al naar e-Boekhouden als {}, en er kwam geen duidelijk antwoord. Zij kan dus al gebeurd zijn, en dan gebeurt het nu twee keer. Kijk eerst {}",
                Self::named(&tried),
                look
            ));
        }
        // Not the same change, and it does the same with one of the same things: mails an invoice that may be mailed
        // already.
        let shared: Vec<Words> = shared_all
            .iter()
            .filter(|(id, ..)| part_of(*id).is_none() && !tried.iter().any(|(same, _)| same == id))
            .map(|(id, at, names)| {
                by.push((*id, true));
                ours!(
                    "voorstel {} (gevraagd op {}): {}",
                    id,
                    when(*at),
                    Words::join(names, ", ")
                )
            })
            .collect();
        if !shared.is_empty() {
            told.push(ours!(
                "een deel hiervan ging al naar e-Boekhouden zonder duidelijk antwoord, en kan dus al gebeurd zijn. Dan gebeurt het nu twee keer. Kijk eerst {}\n{}",
                look,
                Words::join(shared, "\n")
            ));
        }
        by.sort_unstable();
        by.dedup();
        (!by.is_empty()).then(|| Already {
            by,
            line: line(TRIED_BEFORE, Words::join(told, "\n")),
        })
    }

    /// Tells everything that waits what just became of another change.
    fn tell_the_others(&self, inner: &mut Inner) {
        let ids: Vec<u64> = inner.pending.keys().copied().collect();
        for id in ids {
            self.hear(inner, id);
        }
    }

    fn named(some: &[(u64, u64)]) -> Words {
        let one = |(id, at): &(u64, u64)| ours!("voorstel {} (gevraagd op {})", id, when(*at));
        Words::join(some.iter().map(one), " en ")
    }

    /// The changes that are the very same and have not ended: they wait, or run at this moment. The id and when each
    /// was asked, oldest first.
    fn open_same(inner: &Inner, known: &Known) -> Vec<(u64, u64)> {
        Self::known_as(inner, known, |d| d.record.status.open())
    }

    /// The very same changes that went out not long ago without a clear answer.
    fn unknown_same(inner: &Inner, known: &Known, now: u64) -> Vec<(u64, u64)> {
        Self::known_as(inner, known, |d| {
            Self::recent_unknown(d, now) && !Self::deleted(inner, d)
        })
    }

    /// The changes that went out not long ago without a clear answer and did something with one of the same things:
    /// the id, when it was asked, and the names of those.
    fn unknown_shared(inner: &Inner, known: &Known, now: u64) -> Vec<(u64, u64, Vec<Words>)> {
        inner
            .records
            .iter()
            .filter(|d| {
                // What is done once does not become less so after a week.
                let once = || known.shared_once(&d.known).is_some();
                Self::in_doubt(d) && (Self::recent_unknown(d, now) || once())
            })
            .filter_map(|d| {
                // Of what is done once the name that says most is enough.
                let names: Vec<Words> = match known.shared_once(&d.known) {
                    Some(name) => vec![Self::called(name)],
                    None => known
                        .shared(&d.known)
                        .iter()
                        .map(|n| Self::called(n))
                        .collect(),
                };
                let proposal = &d.record.proposal;
                (!names.is_empty() && !Self::overtaken(inner, d)).then_some((
                    proposal.id,
                    proposal.asked_at,
                    names,
                ))
            })
            .collect()
    }

    /// Whether something of it may be there although it did not end well: nobody knows, or a part went before it stopped.
    fn in_doubt(detail: &Detail) -> bool {
        match detail.record.status {
            Status::Unknown => true,
            Status::Failed => detail.some_done,
            _ => false,
        }
    }

    fn recent_unknown(detail: &Detail, now: u64) -> bool {
        let since = now.saturating_sub(RECENT.as_millis() as u64);
        Self::in_doubt(detail)
            && detail
                .finished_at
                .unwrap_or(detail.record.proposal.asked_at)
                >= since
    }

    fn known_as(inner: &Inner, known: &Known, which: impl Fn(&Detail) -> bool) -> Vec<(u64, u64)> {
        inner
            .records
            .iter()
            .filter(|d| which(d) && d.known.is(known))
            .map(|d| (d.record.proposal.id, d.record.proposal.asked_at))
            .collect()
    }

    /// Records a change that runs without asking, on an account that needs no approval for it. Its id. A change
    /// that may not run by itself comes back as it was given.
    #[allow(clippy::result_large_err)]
    pub fn record_auto(
        &self,
        ask: Ask,
        mut technical: Technical,
        beside: Option<u64>,
        now: u64,
    ) -> Result<u64, (NotAlone, Ask, Technical)> {
        let id = {
            let mut inner = self.lock();
            let line = Self::bank_line_of(&inner, ask.account_id, &ask.tool, &technical.args, None);
            technical.known.on_bank_line(line);
            let same = Self::open_same(&inner, &technical.known);
            if let Some((first, _)) = same.first()
                && !beside.is_some_and(|beside| same.iter().any(|(id, _)| *id == beside))
            {
                return Err((NotAlone::Same(*first), ask, technical));
            }
            let before = Self::warning(&inner, &ask.tool, &technical.known, now)
                .or_else(|| Self::already(&inner, None, &technical.known, now, &[]))
                .or_else(|| Self::waits_too(&inner, None, &technical.known, None));
            if let Some(before) = before {
                return Err((NotAlone::Before(before.line.value), ask, technical));
            }
            let mut detail = Self::new_detail(&mut inner, ask, technical, now, true);
            // Nothing waits, so nothing is previewed: the bytes are not kept.
            if let Some(file) = detail.record.proposal.file.as_mut() {
                file.sent = None;
            }
            let id = detail.record.proposal.id;
            inner.push(detail);
            id
        };
        self.changed();
        Ok(id)
    }

    /// Writes how a proposal stands now over its file. Only a failed `State::Sending` stops anything: every other
    /// file left behind says less has happened than did, and then it is looked at, or asked, once more.
    fn keep(&self, inner: &mut Inner, id: u64, state: State) -> Result<(), String> {
        let Some(folder) = self.folder.get() else {
            return Ok(());
        };
        let before = inner.on_disk.get(&id).copied();
        // Only a change that is about to leave gets a file it did not have.
        if before.is_none() && state != State::Sending {
            return Ok(());
        }
        let Some(detail) = inner.records.iter().find(|d| d.record.proposal.id == id) else {
            return Ok(());
        };
        let detail = detail.for_folder();
        let waiting = || {
            let waiting = inner.pending.get(&id).or_else(|| inner.running.get(&id));
            waiting.and_then(Waiting::saved)
        };
        let of = |state: State| Saved {
            state,
            detail: detail.clone(),
            waiting: (state == State::Waiting).then(waiting).flatten(),
        };
        let saved = of(state);
        // Not to be run again after a restart: then it had better have no file at all.
        if state == State::Waiting && saved.waiting.is_none() {
            self.forget(inner, id, Unkept::Secret);
            return Ok(());
        }
        let mut put = folder.put(id, &saved, None);
        let mut now = put.is_ok().then_some(state).or(before);
        if state == State::Sending
            && put.is_ok()
            && let Err(e) = folder.put_sent(id, &detail)
        {
            // Nothing leaves, so it is what it was. When that cannot be written either it says that it was sent, which is
            // less than the truth and does no harm.
            put = Err(e);
            if before.is_none() {
                folder.remove(id);
                now = None;
            } else if folder.put(id, &of(State::Waiting), None).is_ok() {
                now = Some(State::Waiting);
            }
        }
        if let Err(e) = &put {
            log::warn!("proposal {id} is not on the disk as it is now: {e}");
        }
        if state == State::Ended {
            if put.is_ok() {
                folder.remove_file(id);
            } else if before != Some(State::Sending) {
                // It must not come back as if it still waited. One that was sent keeps saying so: at the next start nobody
                // knows what came of it, and without its file it would seem that nothing was changed.
                folder.remove(id);
                now = None;
            }
        }
        match now {
            Some(state) => inner.on_disk.insert(id, state),
            None => inner.on_disk.remove(&id),
        };
        put
    }

    /// Asks this for the mark of the last stop. Set once, at the start; without it there is no stop here.
    pub fn stop_by(&self, mark: impl Fn() -> Option<String> + Send + Sync + 'static) {
        let _ = self.stop.set(Box::new(mark));
    }

    fn stop_mark(&self) -> Option<String> {
        self.stop.get().map_or(Some(String::new()), |mark| mark())
    }

    /// The first request of a change is about to leave: that is on the disk before it does, and from here on nobody can stop it.
    /// `turn`: the yes that has it running, `None` for a change that needed none. All of it under one lock, so a no is either
    /// before it, and then nothing leaves, or hears that it is on its way. `Err`: nothing may leave.
    pub fn sending(&self, id: u64, turn: Option<Turn>) -> Result<(), NotLeft> {
        let mut inner = self.lock();
        let holds = match turn {
            Some(turn @ Turn::Yes(_)) => Self::of_turn(&inner, id, turn).is_some(),
            Some(Turn::Look(_)) => false,
            None => !inner.running.contains_key(&id),
        };
        if !holds {
            return Err(NotLeft::Over);
        }
        let until = inner.running.get(&id).and_then(|waiting| waiting.until);
        if until.is_some_and(|until| until.is_over(Now::here())) {
            return Err(NotLeft::Expired);
        }
        // No yes outlives a stop, also not when that is over by now.
        let mark = self.stop_mark();
        let given = inner.running.get(&id).map(|waiting| &waiting.stop_mark);
        if mark.is_none() || given.is_some_and(|given| *given != mark) {
            return Err(NotLeft::Stopped);
        }
        self.keep(&mut inner, id, State::Sending)
            .map_err(NotLeft::NotNoted)?;
        if let Some(waiting) = inner.running.get_mut(&id) {
            waiting.left = true;
        }
        Ok(())
    }

    /// As if so much was done after all this that there was no room for it.
    #[cfg(test)]
    pub fn fill_after_for_test(&self) {
        let mut inner = self.lock();
        let mut done = inner.records[0].clone();
        done.record.status = Status::Done;
        done.finished_at = Some(now_ms());
        (done.some_done, done.known) = (false, Known::default());
        for _ in 0..CAPACITY + 5 {
            done.record.proposal.id = inner.next;
            inner.next += 1;
            inner.push(done.clone());
        }
        drop(inner);
        self.changed();
    }

    /// What it is about falls away, as with a version that did not know that yet.
    #[cfg(test)]
    pub fn about_nothing_for_test(&self, id: u64) {
        self.lock().record_mut(id).unwrap().known.concerns.clear();
    }

    /// As if so much was done before all this that there is no room for more, and then one more thing is.
    #[cfg(test)]
    pub fn fill_for_test(&self) {
        let mut inner = self.lock();
        let mut done = inner.records[0].clone();
        done.record.status = Status::Done;
        (done.some_done, done.known) = (false, Known::default());
        for n in 0.. {
            done.record.proposal.id = u64::from(u32::MAX) + n;
            if inner.records.len() >= CAPACITY {
                break;
            }
            inner.records.push_front(done.clone());
        }
        inner.push(done);
        assert_eq!(inner.records.len(), CAPACITY);
    }

    /// As if it ended so much earlier.
    #[cfg(test)]
    pub fn ended_before_for_test(&self, id: u64, ms: u64) {
        let mut inner = self.lock();
        let at = &mut inner.record_mut(id).unwrap().finished_at;
        *at = at.map(|at| at - ms);
    }

    /// As if the machine slept since it was asked, or its clock was set back.
    #[cfg(test)]
    pub fn asked_long_ago(&self, id: u64) {
        let mut inner = self.lock();
        let waiting = inner.pending.get_mut(&id).unwrap();
        waiting.chat = Now::here().within(std::time::Duration::ZERO);
    }

    /// How long a word in the chat still counts for it: nothing for one that does not wait.
    pub fn left_in_chat(&self, id: u64) -> std::time::Duration {
        let inner = self.lock();
        let waiting = inner.pending.get(&id);
        waiting.map_or_else(Default::default, |waiting| waiting.chat.left(Now::here()))
    }

    /// Whether the yes that has it running was good until a moment that is over by now.
    pub fn is_over(&self, id: u64) -> bool {
        let inner = self.lock();
        let until = inner.running.get(&id).and_then(|waiting| waiting.until);
        until.is_some_and(|until| until.is_over(Now::here()))
    }

    /// The request did not leave after all.
    pub fn not_sent(&self, id: u64) {
        let mut inner = self.lock();
        let Some(waiting) = inner.running.get_mut(&id) else {
            return;
        };
        waiting.left = false;
        // First: together with a file that says it waits, it says that it was sent.
        if let Some(folder) = self.folder.get() {
            folder.remove_sent(id);
        }
        let _ = self.keep(&mut inner, id, State::Waiting);
    }

    /// Takes a proposal off the disk: it does not outlive the program any more, and lapses at the next start. The user reads that.
    fn forget(&self, inner: &mut Inner, id: u64, why: Unkept) {
        if let Some(folder) = self.folder.get() {
            folder.remove(id);
        }
        inner.on_disk.remove(&id);
        let Some(waiting) = inner.pending.get_mut(&id) else {
            return;
        };
        waiting.unkept = Some(why);
        let waiting = waiting.clone();
        if let Some(detail) = inner.record_mut(id) {
            let proposal = &mut detail.record.proposal;
            proposal.lines = waiting.lines(proposal.stopped.as_ref());
        }
    }

    /// Whether this proposal waits without a file, and ends with the program.
    pub fn unkept(&self, id: u64) -> bool {
        let inner = self.lock();
        inner.pending.get(&id).is_some_and(|w| w.unkept.is_some())
    }

    pub fn question_is_open(&self, id: u64) -> bool {
        self.lock().open_questions.contains_key(&id)
    }

    /// Whether its question is open and stays where it is: in another conversation, or answered at this moment.
    pub fn question_is_taken(&self, id: u64, conversation: Option<&str>) -> bool {
        let inner = self.lock();
        let open = inner.open_questions.get(&id);
        open.is_some_and(|asker| !asker.gives_way_to(conversation))
    }

    /// Takes the place of the one question a proposal can have open. In the same conversation a second call is a client that gave
    /// up on the first, or went away in the middle of it, and nothing says so here: it takes the question over. `None`: it is open in
    /// another conversation, or was answered (`question_is_taken`).
    pub fn begin_question(&self, id: u64, conversation: Option<&str>) -> Option<OpenQuestion<'_>> {
        self.take_place(&mut self.lock(), id, conversation)
    }

    /// The same for a question that follows the card of this version. A card is for one question, however that ends, and is used up as
    /// the place is taken: else an agent could go on asking with one card. `None` as well when none was shown here since the last question.
    pub fn begin_question_of_card(
        &self,
        id: u64,
        version: u64,
        conversation: Option<&str>,
    ) -> Option<OpenQuestion<'_>> {
        let mut inner = self.lock();
        let card = (conversation.map(str::to_owned), version);
        if !inner.pending.get(&id)?.shown.contains(&card) {
            return None;
        }
        let open = self.take_place(&mut inner, id, conversation)?;
        if let Some(waiting) = inner.pending.get_mut(&id) {
            waiting.shown.clear();
        }
        Some(open)
    }

    fn take_place(
        &self,
        inner: &mut Inner,
        id: u64,
        conversation: Option<&str>,
    ) -> Option<OpenQuestion<'_>> {
        let open = inner.open_questions.get(&id);
        if open.is_some_and(|asker| !asker.gives_way_to(conversation)) {
            return None;
        }
        inner.places += 1;
        let number = inner.places;
        let (sender, over) = oneshot::channel();
        let asker = Asker {
            number,
            conversation: conversation.map(str::to_owned),
            over: Some(sender),
        };
        let before = inner.open_questions.insert(id, asker);
        if let Some(over) = before.and_then(|before| before.over) {
            let _ = over.send(());
        }
        Some(OpenQuestion {
            approvals: self,
            id,
            number,
            over,
        })
    }

    /// How long a question rests after it was put for the `times`th time: twice as long each time.
    fn rest(&self, times: u32) -> std::time::Duration {
        let first = std::time::Duration::from_millis(self.rest_ms.load(Ordering::Relaxed));
        (first * (1 << times.saturating_sub(1).min(16))).min(LONGEST_REST)
    }

    /// Sets how long a question rests after the first time it was put.
    #[cfg(test)]
    pub fn set_rest(&self, first: std::time::Duration) {
        self.rest_ms
            .store(first.as_millis() as u64, Ordering::Relaxed);
    }

    /// The question of this proposal is put to the user by an AI client, in this conversation. `Err`: the same change was put a
    /// moment ago in the same conversation, and may be put again after this long. What another conversation asked does not
    /// count, and a yes ends it (`approve`). A proposal that does not wait any more has nothing to rest for.
    pub fn put_question(
        &self,
        id: u64,
        conversation: Option<&str>,
    ) -> Result<Put, std::time::Duration> {
        let mut inner = self.lock();
        let inner = &mut *inner;
        let known = inner.record_mut(id).map(|d| d.known.clone());
        let (Some(waiting), Some(known)) = (inner.pending.get_mut(&id), known) else {
            return Ok(Put::default());
        };
        let of_this = |q: &Questions| q.known.is(&known);
        // Another number of the same change was put before.
        let before: u32 = inner
            .questions
            .iter()
            .filter(|q| of_this(q))
            .fold(0, |sum, q| sum.saturating_add(q.times));
        let here = inner
            .questions
            .iter_mut()
            .find(|q| of_this(q) && q.conversation.as_deref() == conversation);
        let was_by_question = std::mem::replace(&mut waiting.by_question, true);
        let rest = here
            .as_ref()
            .and_then(|q| self.rest(q.times).checked_sub(q.last.elapsed()))
            .filter(|rest| !rest.is_zero());
        if rest.is_none() {
            waiting.for_press = false;
            waiting.asked = waiting.asked.max(before).saturating_add(1);
        }
        let put = Put {
            times: waiting.asked,
            elsewhere: match (waiting.conversation.as_deref(), conversation) {
                (Some(first), Some(now)) => first != now,
                _ => false,
            },
            gideon: false,
            at: now_ms(),
        };
        if rest.is_none() {
            let last = std::time::Instant::now();
            match here {
                Some(here) => {
                    here.times = here.times.saturating_add(1);
                    here.before = Some((here.last, here.at));
                    here.last = last;
                    here.at = now_ms();
                }
                None => inner.questions.push(Questions {
                    known,
                    conversation: conversation.map(str::to_owned),
                    times: 1,
                    last,
                    at: now_ms(),
                    before: None,
                }),
            }
        }
        if (rest.is_none() || !was_by_question) && self.keep(inner, id, State::Waiting).is_err() {
            // After a restart it would not be known, and then the client's own word could approve it.
            self.forget(inner, id, Unkept::Disk);
        }
        rest.map_or(Ok(put), Err)
    }

    /// Its question was not put after all, for it is too long: it does not count as one that was, and rests nowhere.
    pub fn question_not_put(&self, id: u64, conversation: Option<&str>) {
        let mut inner = self.lock();
        let inner = &mut *inner;
        let Some(known) = inner.record_mut(id).map(|d| d.known.clone()) else {
            return;
        };
        let here = |q: &Questions| q.known.is(&known) && q.conversation.as_deref() == conversation;
        for questions in inner.questions.iter_mut().filter(|q| here(q)) {
            questions.times = questions.times.saturating_sub(1);
            if let Some(before) = questions.before.take() {
                (questions.last, questions.at) = before;
            }
        }
        inner.questions.retain(|q| !(here(q) && q.times == 0));
        if let Some(waiting) = inner.pending.get_mut(&id) {
            waiting.asked = waiting.asked.saturating_sub(1);
        }
    }

    /// Its question was closed without a yes or a no in this conversation: from now on it rests there.
    pub fn question_closed(&self, id: u64, conversation: Option<&str>) {
        let mut inner = self.lock();
        let Some(known) = inner.record_mut(id).map(|d| d.known.clone()) else {
            return;
        };
        for questions in &mut inner.questions {
            if questions.known.is(&known) && questions.conversation.as_deref() == conversation {
                questions.last = std::time::Instant::now();
                questions.at = now_ms();
            }
        }
    }

    /// Its question follows a separate call to show the card. From now on only an answer to a question approves it, as if it was put.
    pub fn leave_for_press(&self, id: u64) {
        let mut inner = self.lock();
        let inner = &mut *inner;
        let Some(waiting) = inner.pending.get_mut(&id) else {
            return;
        };
        waiting.by_question = true;
        waiting.for_press = true;
        if self.keep(inner, id, State::Waiting).is_err() {
            // As in `put_question`.
            self.forget(inner, id, Unkept::Disk);
        }
    }

    /// A decline here leaves the proposal available to its owner. Only this version has that status.
    pub fn declined_in_chat(&self, id: u64, version: u64) {
        if let Some(waiting) = self.lock().pending.get_mut(&id) {
            waiting.declined_version = Some(version);
        }
    }

    pub fn was_declined(&self, id: u64, version: u64) -> bool {
        self.lock()
            .pending
            .get(&id)
            .is_some_and(|w| w.declined_version == Some(version))
    }

    pub fn shown_version(&self, id: u64, conversation: Option<&str>) -> Option<u64> {
        let inner = self.lock();
        inner
            .pending
            .get(&id)?
            .shown
            .iter()
            .filter(|(here, _)| here.as_deref() == conversation)
            .map(|(_, version)| *version)
            .max()
    }

    /// The card included this version in this conversation.
    pub fn card_shown(&self, id: u64, version: u64, conversation: Option<&str>) {
        let mut inner = self.lock();
        if let Some(waiting) = inner.pending.get_mut(&id) {
            waiting
                .shown
                .insert((conversation.map(str::to_owned), version));
        }
    }

    /// Whether its question follows a card, and when it does whether that was given in this conversation as it is now, as far as is known.
    pub fn for_press(&self, id: u64, conversation: Option<&str>) -> Option<bool> {
        let inner = self.lock();
        let waiting = inner.pending.get(&id)?;
        let here = (
            conversation.map(str::to_owned),
            Self::revision_of(&inner, id),
        );
        waiting.for_press.then(|| waiting.shown.contains(&here))
    }

    /// Whether only an answer to a question approves it: one was put by an AI client, or is left for a call after its card.
    pub fn by_question(&self, id: u64) -> bool {
        self.lock().pending.get(&id).is_some_and(|w| w.by_question)
    }

    /// What has to be done now and then as long as the program runs: ends what waited too long, and removes the files that count
    /// for nothing any more. How many ended.
    pub fn tidy(&self, now: u64) -> usize {
        let over = self.expire(now);
        self.lock()
            .questions
            .retain(|questions| now < questions.at + FORGOTTEN.as_millis() as u64);
        if let Some(folder) = self.folder.get() {
            let inner = self.lock();
            folder.sweep_old(&|id| {
                inner.on_disk.contains_key(&id)
                    || inner
                        .records
                        .iter()
                        .find(|d| d.record.proposal.id == id)
                        .is_some_and(|d| {
                            let open = d.record.status.open() || d.record.to_settle();
                            open || Self::recent_unknown(d, now)
                        })
            });
        }
        over
    }

    /// Removes the contents of what was over `days` or more before `now`, a time that can be believed (clock.rs), and leaves that it
    /// happened. What waits, runs, or is `onbekend` until the user settled it stays whole. How many.
    pub fn forget_contents(&self, now: u64, days: u32) -> usize {
        let after = u64::from(days.max(LEAST_DAYS)) * DAY;
        let (mut cut, mut dated) = (0, false);
        for detail in &mut self.lock().records {
            let Some(over) = detail.over_since() else {
                continue;
            };
            // Also one that was cleared, and is still known.
            if detail.record.forgotten && detail.known == Known::default() {
                continue;
            }
            let since = detail.counts_from.unwrap_or(over);
            if clock::is_no_date(since, now) {
                detail.counts_from = Some(now);
                dated = true;
            } else if now.saturating_sub(since) >= after {
                *detail = detail.without_contents();
                cut += 1;
            }
        }
        if cut > 0 || dated {
            self.changed();
        }
        if let Some(file) = self.file.get() {
            logstore::forget_aside(file, now);
        }
        if cut > 0 {
            log::info!(
                "approvals: the contents of {cut} change(s) are gone, they were older than {days} days"
            );
        }
        cut
    }

    /// Leegmaken: removes what is over, in memory and on the disk, at once. What waits, runs or is `onbekend` stays. So does that a
    /// change was carried out while another one waited, without its contents: that one may turn out to be the same
    /// (`already`). Recent mail warnings stay as well. How many went. Compressing takes time: async code calls this through `spawn_blocking`.
    pub fn clear(&self) -> Result<usize, String> {
        let gone = {
            let mut inner = self.lock();
            let inner = &mut *inner;
            let open = |d: &Detail| d.record.status.open();
            let since = inner
                .records
                .iter()
                .filter(|d| open(d))
                .map(|d| d.record.proposal.asked_at)
                .min();
            let before = inner.records.len();
            let cleared = &mut inner.cleared;
            let lost = &mut inner.lost;
            inner.records.retain_mut(|detail| {
                if open(detail) || detail.record.status == Status::Unknown {
                    return true;
                }
                let done = detail.record.status == Status::Done;
                if detail.warns_lately(now_ms())
                    || done && since.is_some_and(|since| detail.finished_at >= Some(since))
                {
                    let mut known = detail.known.without_names();
                    known.mutation = detail.mutation_key();
                    *detail = detail.without_contents();
                    detail.known = known;
                    return true;
                }
                cleared.push(detail.record.proposal.id);
                *lost = (*lost).max(detail.ended_at());
                false
            });
            before - inner.records.len()
        };
        self.changed();
        self.save()?;
        if let Some(file) = self.file.get() {
            logstore::remove_aside(file);
        }
        Ok(gone)
    }

    /// The user looked in e-Boekhouden what became of a change that ended `onbekend`. It stays `onbekend`, and goes on counting as one
    /// that may have come through; only from now on it counts how long its contents are kept.
    pub fn settle(&self, id: u64, now: u64) -> Result<(), String> {
        {
            let mut inner = self.lock();
            let record = inner
                .record_mut(id)
                .map(|detail| &mut detail.record)
                .ok_or_else(|| format!("Voorstel {id} staat niet in de geschiedenis."))?;
            match record.status {
                Status::Unknown => {}
                Status::Waiting => {
                    return Err(format!(
                        "Voorstel {id} wacht nog op akkoord: er is nog niets mee gebeurd, dus er is niets na te kijken."
                    ));
                }
                Status::Running => {
                    return Err(format!(
                        "Voorstel {id} loopt op dit moment; wacht tot de uitkomst er is."
                    ));
                }
                _ => return Err(format!("Van voorstel {id} is de uitkomst al bekend.")),
            }
            record.settled_at.get_or_insert(now);
        }
        self.changed();
        Ok(())
    }

    /// Ends what waited longer than `WAITS`. How many.
    pub fn expire(&self, now: u64) -> usize {
        let mut inner = self.lock();
        let over: Vec<u64> = inner
            .pending
            .keys()
            .copied()
            .filter(|id| Self::expired(&inner, *id, now))
            .collect();
        for id in &over {
            let lapsed = Answer::Lapsed(LAPSED_EXPIRED.to_owned());
            self.close_one(&mut inner, *id, lapsed, now, false);
        }
        self.tell_of(&mut inner, &over);
        over.len()
    }

    fn expired(inner: &Inner, id: u64, now: u64) -> bool {
        inner
            .records
            .iter()
            .find(|d| d.record.proposal.id == id)
            .and_then(|d| d.record.proposal.expires_at)
            .is_some_and(|at| now >= at)
    }

    /// Holds what waits against the account list and the settings as they are now, for the start of the program: they can
    /// have changed while it did not run, and what a file says of them counts for nothing. An account that is gone or no
    /// longer allows this kind of change refuses it, and other sign-in details let it lapse. `by_question`: whether such a
    /// change (`danger`) is put to the user in a question here; then only his answer to that counts. How many ended.
    pub fn check_accounts(
        &self,
        accounts: &crate::accounts::AccountStore,
        server: bool,
        by_question: &dyn Fn(bool) -> bool,
        now: u64,
    ) -> usize {
        use crate::accounts::{Kind, Level};
        let mut inner = self.lock();
        let ids: Vec<u64> = inner.pending.keys().copied().collect();
        let mut ended = 0;
        for id in ids {
            let (Some(waiting), Some(at)) = (
                inner.pending.get(&id),
                inner
                    .records
                    .iter()
                    .position(|d| d.record.proposal.id == id),
            ) else {
                continue;
            };
            let identity = waiting.identity.clone();
            let unverified = server && !waiting.effective_login;
            let proposal = &mut inner.records[at].record.proposal;
            let danger = proposal.danger;
            let kind = Kind::of(&proposal.tool, danger);
            let answer = match accounts.get(proposal.account_id) {
                None => Some(Answer::Refused(REFUSED_ACCOUNT_GONE.into())),
                Some(account) => {
                    proposal.account = readable::one_line(&account.label);
                    if account.rights.level(kind) == Level::Off && !proposal.is_of_the_owner() {
                        Some(Answer::Refused(turned_off(account.rights, kind)))
                    } else if unverified {
                        Some(Answer::Lapsed(LAPSED_OLD_LOGIN.into()))
                    } else if proposals::identity(&account) != identity {
                        Some(Answer::Lapsed(LAPSED_ACCOUNT_CHANGED.into()))
                    } else {
                        None
                    }
                }
            };
            if let Some(answer) = answer {
                self.close(&mut inner, id, answer, now, false);
                ended += 1;
            } else if let Some(waiting) = inner.pending.get_mut(&id) {
                waiting.by_question |= by_question(danger);
            }
        }
        ended
    }

    /// Tells the calls that stay open for a proposal.
    fn tell(inner: &mut Inner, id: u64, told: &Told) {
        inner.asking.remove(&id);
        for listener in inner.listeners.remove(&id).unwrap_or_default() {
            let _ = listener.send(told.clone());
        }
    }

    /// Hears what comes of a proposal that has not ended. `None` when it has.
    pub fn listen(&self, id: u64) -> Option<oneshot::Receiver<Told>> {
        let mut inner = self.lock();
        if !inner.pending.contains_key(&id) && !inner.running.contains_key(&id) {
            return None;
        }
        let (sender, receiver) = oneshot::channel();
        inner.listeners.entry(id).or_default().push(sender);
        Some(receiver)
    }

    /// Hears that a proposal that waits got its yes, before anything comes of that. Nothing comes when it ends another way, or did not wait.
    pub fn hears_a_yes(&self, id: u64) -> oneshot::Receiver<()> {
        let mut inner = self.lock();
        let (sender, receiver) = oneshot::channel();
        if inner.running.contains_key(&id) {
            // It has its yes by now.
            let _ = sender.send(());
        } else if inner.pending.contains_key(&id) {
            let asking = inner.asking.entry(id).or_default();
            asking.retain(|one| !one.is_closed());
            asking.push(sender);
        }
        receiver
    }

    /// Ends a proposal without its change: one that waits, or one the runner found it may not send any more.
    /// `false` when it was neither.
    fn close(&self, inner: &mut Inner, id: u64, answer: Answer, now: u64, bulk: bool) -> bool {
        let closed = self.close_one(inner, id, answer, now, bulk);
        if closed {
            self.tell_of(inner, &[id]);
        }
        closed
    }

    /// Those that say of one of these that it waits, or that it runs, hear once that it does not.
    fn tell_of(&self, inner: &mut Inner, closed: &[u64]) {
        let names = |one: &Option<Already>| {
            one.as_ref()
                .is_some_and(|one| one.by.iter().any(|(other, _)| closed.contains(other)))
        };
        let told: Vec<u64> = inner
            .pending
            .iter()
            .filter(|(_, w)| names(&w.waits) || names(&w.done) || names(&w.unbooked))
            .map(|(other, _)| *other)
            .collect();
        for other in told {
            self.hear(inner, other);
        }
    }

    /// `close`, for one of several: they are told together after the last one (`tell_of`).
    fn close_one(&self, inner: &mut Inner, id: u64, answer: Answer, now: u64, bulk: bool) -> bool {
        let was = inner.running.remove(&id);
        let Some(was) = was.or_else(|| inner.pending.remove(&id)) else {
            return false;
        };
        // Without its lines: the history keeps those that went, and none did.
        let sheet = was.statement.as_ref().map(|one| {
            let lines = Vec::new();
            Box::new(Sheet {
                lines,
                ..one.sheet()
            })
        });
        let (mut place, mut remark) = (None, None);
        let (decision, status, message) = match answer {
            Answer::No(where_from) => {
                place = Some(where_from);
                (Decision::Refused, Status::Refused, where_from.no().into())
            }
            Answer::Refused(message) => (Decision::Refused, Status::Refused, message),
            Answer::Lapsed(message) => (Decision::Lapsed, Status::Lapsed, message),
            Answer::Withdrawn(message) => (Decision::Withdrawn, Status::Withdrawn, message),
            Answer::Returned {
                place: where_from,
                remark: said,
                message,
            } => {
                (place, remark) = (Some(where_from), Some(said));
                (Decision::Returned, Status::Returned, message)
            }
        };
        if let Some(detail) = inner.record_mut(id) {
            detail.sheet = sheet;
            let record = &mut detail.record;
            record.decided_at = Some(now);
            record.bulk = bulk;
            record.decision = Some(decision);
            record.status = status;
            record.remark = remark;
            record.place = place;
            if place.is_some() {
                // The user stopped what he had said yes to: that yes led to nothing.
                record.approved_in_chat = None;
            }
            record.error = Some(message.clone());
            if let (Some(log), Some(entry)) = (&self.log, detail.log_id) {
                log.finish_mcp(entry, Outcome::Refused, None, Some(message.clone()));
            }
        }
        let _ = self.keep(inner, id, State::Ended);
        Self::tell(
            inner,
            id,
            &Told::Ended {
                error: true,
                text: message,
            },
        );
        self.changed();
        true
    }

    /// A yes to one proposal: from here its change is the runner's, and a second yes finds nothing. `revision`:
    /// the one the user saw; without it the yes counts only for a proposal no look ever found different.
    fn approve(
        &self,
        inner: &mut Inner,
        id: u64,
        revision: Option<u64>,
        yes: Yes,
        now: u64,
    ) -> Result<(), NotApproved> {
        if inner.pending.contains_key(&id) && Self::expired(inner, id, now) {
            let lapsed = Answer::Lapsed(LAPSED_EXPIRED.to_owned());
            self.close(inner, id, lapsed, now, false);
        }
        // At the yes itself, under the lock: the same may have got a yes a moment ago, and be on its way.
        self.hear(inner, id);
        let Some(waiting) = inner.pending.get(&id) else {
            return Err(NotApproved::Gone);
        };
        // Here, under the lock that takes the yes: the question can have been put since the caller looked.
        if waiting.by_question && yes.place == Place::Chat {
            return Err(NotApproved::ByQuestion);
        }
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id);
        // What the owner put up himself is not for an AI client to say yes to. Here as well, for it can have come up since the caller looked.
        let in_a_client = matches!(yes.place, Place::Chat | Place::Question);
        if in_a_client && detail.is_some_and(|d| d.record.proposal.is_of_the_owner()) {
            return Err(NotApproved::Gone);
        }
        if let Some(other) = Self::in_the_way_of(inner, id) {
            return Err(NotApproved::SameFile(other));
        }
        let is_now = detail.map_or(1, |d| d.record.proposal.revision);
        if revision.map_or(waiting.differed, |seen| seen != is_now) {
            return Err(NotApproved::Changed(is_now));
        }
        let pays = detail.and_then(|detail| Self::unbooked_of(inner, detail, waiting));
        let pays = pays.iter().flat_map(|one| &one.by);
        let pays: BTreeSet<u64> = pays.map(|(other, _)| *other).collect();
        let Some(runner) = self.runner.get() else {
            log::error!("proposal {id}: nothing runs the changes here, so it goes on waiting");
            return Err(NotApproved::Gone);
        };
        inner.yeses += 1;
        let this = inner.yeses;
        if runner.send(Work::Yes(id, this)).is_err() {
            log::error!("proposal {id}: the runner of the changes is gone, so it goes on waiting");
            return Err(NotApproved::Gone);
        }
        let ticket = yes.good.as_ref().map(|good| good.ticket.clone());
        if let Some(mut waiting) = inner.pending.remove(&id) {
            waiting.yes = this;
            waiting.pays = pays;
            (waiting.stop_mark, waiting.until) = match yes.good {
                Some(good) => (Some(good.stop_mark), Some(good.until)),
                // Said in an AI client it is for now, and not for when the machine wakes up tomorrow.
                None if matches!(yes.place, Place::Chat | Place::Question) => (
                    self.stop_mark(),
                    Some(Now::here().within(CHAT_APPROVAL_MAX)),
                ),
                None => (self.stop_mark(), None),
            };
            waiting.seen = waiting.kept.shown.clone();
            waiting.answered = true;
            let sheet = waiting.statement.as_ref().map(|one| Box::new(one.sheet()));
            if let Some(detail) = inner.record_mut(id) {
                detail.sheet = sheet;
            }
            inner.running.insert(id, waiting);
        }
        for asking in inner.asking.remove(&id).unwrap_or_default() {
            let _ = asking.send(());
        }
        // He answered, so what has to be asked after this is asked at once.
        if let Some(known) = inner.record_mut(id).map(|d| d.known.clone()) {
            inner
                .questions
                .retain(|questions| !questions.known.is(&known));
        }
        if let Some(detail) = inner.record_mut(id) {
            detail.yes = ticket;
            let record = &mut detail.record;
            record.decided_at = Some(now);
            record.bulk = yes.bulk;
            record.decision = Some(Decision::Approved);
            record.status = Status::Running;
            record.approved_in_chat = yes.how;
            record.place = Some(yes.place);
        }
        self.changed();
        Ok(())
    }

    /// An answer for a test, which knows what waits: a yes without the version it is for. No window can give one.
    #[cfg(test)]
    pub fn decide(&self, id: u64, approve: bool, now: u64) -> bool {
        match approve {
            true => {
                let mut inner = self.lock();
                self.approve(&mut inner, id, None, Yes::window(false), now)
                    .is_ok()
            }
            false => self.refuse(id, now),
        }
    }

    /// The user's no. `false` when the proposal is not waiting any more. It needs no version: nothing goes by it.
    pub fn refuse(&self, id: u64, now: u64) -> bool {
        let mut inner = self.lock();
        inner.pending.contains_key(&id)
            && self.close(&mut inner, id, Answer::No(Place::Window), now, false)
    }

    /// A yes to the proposal as it was shown in `revision`.
    pub fn approve_shown(&self, id: u64, revision: u64, now: u64) -> Result<(), NotApproved> {
        let mut inner = self.lock();
        self.approve(&mut inner, id, Some(revision), Yes::window(false), now)
    }

    /// A yes that came another way than through EB MCP's windows (`akkoord_geven`, the question in the AI
    /// client): `place` says which, and `how` the same with the client and the words, as the history shows it.
    pub fn approve_in_chat(
        &self,
        id: u64,
        revision: Option<u64>,
        place: Place,
        how: String,
        now: u64,
    ) -> Result<(), NotApproved> {
        let mut inner = self.lock();
        let yes = Yes {
            place,
            how: Some(how),
            bulk: false,
            good: None,
        };
        self.approve(&mut inner, id, revision, yes, now)
    }

    /// The proposal as the runner takes it for this turn. `None` when that yes no longer has it running, or when
    /// the revision to look at is no longer the one that waits.
    pub fn job(&self, id: u64, turn: Turn) -> Option<Job> {
        let inner = self.lock();
        let waiting = Self::of_turn(&inner, id, turn)?;
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id)?;
        Some(Job {
            proposal: detail.record.proposal.clone(),
            kept: waiting.kept.clone(),
            statement: waiting.statement.clone(),
            log_id: detail.log_id,
            turn,
            identity: waiting.identity.clone(),
        })
    }

    /// How many calls it takes to build this one, 0 when that is not known.
    pub fn calls_of(&self, id: u64) -> usize {
        let inner = self.lock();
        let open = inner.pending.get(&id).or_else(|| inner.running.get(&id));
        open.map_or(0, |waiting| waiting.calls)
    }

    /// As after a restart: nobody knows how many it takes.
    #[cfg(test)]
    pub fn forget_calls(&self, id: u64) {
        let mut inner = self.lock();
        inner.pending.get_mut(&id).unwrap().calls = 0;
    }

    /// So many it took this time.
    pub fn took_calls(&self, id: u64, calls: usize) {
        let mut inner = self.lock();
        let inner = &mut *inner;
        let open = inner.pending.get_mut(&id);
        if let Some(waiting) = open.or_else(|| inner.running.get_mut(&id)) {
            waiting.calls = waiting.calls.max(calls);
        }
    }

    fn of_turn(inner: &Inner, id: u64, turn: Turn) -> Option<&Waiting> {
        match turn {
            Turn::Yes(yes) => inner.running.get(&id).filter(|w| w.yes == yes),
            Turn::Look(revision) => inner
                .pending
                .get(&id)
                .filter(|_| Self::revision_of(inner, id) == revision),
        }
    }

    /// The account of a proposal that has not ended, and its revision.
    pub fn open_of(&self, id: u64) -> Option<(Uuid, u64)> {
        let inner = self.lock();
        let open = inner.pending.contains_key(&id) || inner.running.contains_key(&id);
        inner
            .records
            .iter()
            .find(|d| open && d.record.proposal.id == id)
            .map(|d| (d.record.proposal.account_id, d.record.proposal.revision))
    }

    /// Gives the runner a look at a waiting proposal; resolves when it has looked. `None` when it does not wait.
    pub fn look(&self, id: u64) -> Option<oneshot::Receiver<Looked>> {
        self.give_look(&self.lock(), id, true, None)
    }

    /// The same for the owner, who wants to know how it is and starts nothing by that: EB MCP does not sign in for it. One at a
    /// time for each proposal, also when nobody waits for that one any more: `Err` as long as it goes on. `Ok(None)`: it does not wait.
    pub fn look_only(&self, id: u64) -> Result<Option<oneshot::Receiver<Looked>>, Unread> {
        let mut inner = self.lock();
        inner.looking.retain(|_, look| look.strong_count() > 0);
        if inner.looking.contains_key(&id) {
            return Err(Unread::Busy);
        }
        let going = Arc::new(());
        if !inner.pending.contains_key(&id) {
            return Ok(None);
        }
        // Nothing runs the looks here: the program is stopping.
        let look = self
            .give_look(&inner, id, false, Some(going.clone()))
            .ok_or(Unread::NoAnswer)?;
        inner.looking.insert(id, Arc::downgrade(&going));
        Ok(Some(look))
    }

    fn give_look(
        &self,
        inner: &Inner,
        id: u64,
        sign_in: bool,
        going: Option<Arc<()>>,
    ) -> Option<oneshot::Receiver<Looked>> {
        if !inner.pending.contains_key(&id) {
            return None;
        }
        let (done, looked) = oneshot::channel();
        let look = Look {
            id,
            sign_in,
            done,
            going,
        };
        self.runner.get()?.send(Work::Look(look)).ok()?;
        Some(looked)
    }

    /// A word over all there is of a proposal, for an answer that is given elsewhere (`AsShown`): 64 of 0-9a-f. `None` when there
    /// is none with this number.
    pub fn shown(&self, id: u64) -> Option<String> {
        let inner = self.lock();
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id)?;
        Some(Self::word(&inner, detail))
    }

    /// What waits or runs, and what nobody looked at yet of what ended without anyone knowing how. Each the oldest first, whole. Under
    /// one lock, so one that ends meanwhile is in one of the two.
    pub fn open_and_unsettled(&self) -> (Vec<Whole>, Vec<Whole>) {
        let inner = self.lock();
        let all = |which: &dyn Fn(&Detail) -> bool| {
            let those = inner.records.iter().filter(|detail| which(detail));
            let mut all: Vec<Whole> = those.map(|detail| Self::whole_of(&inner, detail)).collect();
            all.sort_by_key(|one| one.record.proposal.id);
            all
        };
        (
            all(&|d| d.record.status.open()),
            all(&|d| d.record.to_settle()),
        )
    }

    /// One proposal whole, also when it ended.
    pub fn whole(&self, id: u64) -> Option<Whole> {
        let inner = self.lock();
        let detail = inner.records.iter().find(|d| d.record.proposal.id == id)?;
        Some(Self::whole_of(&inner, detail))
    }

    fn whole_of(inner: &Inner, detail: &Detail) -> Whole {
        let proposal = &detail.record.proposal;
        let id = &proposal.id;
        let waiting = inner.pending.get(id).or_else(|| inner.running.get(id));
        let minds = waiting.map_or_else(Vec::new, |waiting| {
            let said = waiting.said(proposal.stopped.as_ref()).into_iter();
            let warning = |said: Row| {
                let of = |id: &u64| inner.records.iter().find(|d| d.record.proposal.id == *id);
                let others: Vec<&Detail> = said.by.iter().filter_map(of).collect();
                let kind = said.kind?;
                Some(Warning {
                    kind,
                    text: presented(vec![said.line]).pop()?.value,
                    proposals: others.iter().map(|d| d.record.proposal.id).collect(),
                    mutation: match others[..] {
                        [one] if kind == Mind::AlreadyDone && one.record.status == Status::Done => {
                            one.mutation()
                        }
                        _ => None,
                    },
                })
            };
            said.filter_map(warning).collect()
        });
        let hash = waiting.and_then(|w| w.file_hash.clone());
        Whole {
            record: detail.record.clone(),
            ended_at: (!detail.record.status.open()).then(|| detail.ended_at()),
            facts: match waiting {
                Some(waiting) => waiting.kept.shown.facts.clone(),
                None => detail.facts.clone(),
            },
            minds,
            // A statement is no paper that is shown: what goes out of it is in its words.
            paper: proposal
                .file
                .as_ref()
                .zip(hash)
                .map(|(file, sha256)| Paper {
                    name: readable::one_line(&file.name),
                    bytes: file.size,
                    content_type: file.kind.clone(),
                    sha256,
                }),
            // One from the file of 0.10 does not say it itself.
            before: proposal.stopped.as_ref().is_some_and(|s| s.before)
                || waiting.is_some_and(|w| w.blocked),
            by_question: waiting.is_some_and(|w| w.by_question),
            too_late_in_chat: waiting.is_some_and(|w| w.chat.is_over(Now::here())),
            soort: waiting.and_then(|w| soort_of(&w.kept.shown.body)),
            changes: detail.args["nr"]
                .as_u64()
                .filter(|_| proposal.tool == "mutatie_wijzigen"),
            mutation: Some(detail)
                .filter(|detail| detail.record.status == Status::Done)
                .and_then(Detail::mutation),
            word: Self::word(inner, detail),
        }
    }

    /// The bytes of the file that goes along with a proposal as it was shown: those that would go out. `Ok(None)` when it has none.
    pub fn paper_shown(
        &self,
        id: u64,
        seen: AsShown<'_>,
    ) -> Result<Option<Arc<[u8]>>, NotAnswered> {
        let inner = self.lock();
        match Self::answerable(&inner, id, seen) {
            // Looking at it is no answer: it can be on its way.
            Ok(_) | Err(NotAnswered::Running) => {}
            Err(why) => return Err(why),
        }
        let waiting = inner.pending.get(&id).or_else(|| inner.running.get(&id));
        Ok(waiting.and_then(|w| w.file.clone()))
    }

    /// The word of a proposal as if its record were this one.
    #[cfg(test)]
    pub fn word_for_test(&self, id: u64, detail: &Detail) -> String {
        assert_eq!(detail.record.proposal.id, id);
        Self::word(&self.lock(), detail)
    }

    fn word(inner: &Inner, detail: &Detail) -> String {
        let proposal = &detail.record.proposal;
        let id = &proposal.id;
        let waiting = inner.pending.get(id).or_else(|| inner.running.get(id));
        let file = waiting.and_then(|w| w.file_hash.as_ref());
        // As they are shown while it waits: the record has them without what looks like a secret.
        let facts = match waiting {
            Some(waiting) => &waiting.kept.shown.facts,
            None => &detail.facts,
        };
        hex(json!([proposal, facts, file]).to_string().as_bytes())
    }

    /// Whether this is what was shown, and whether it can still be stopped. `true`: it waits, `false`: there was a yes, and
    /// nothing left yet.
    fn answerable(inner: &Inner, id: u64, seen: AsShown<'_>) -> Result<bool, NotAnswered> {
        let detail = inner
            .records
            .iter()
            .find(|d| d.record.proposal.id == id)
            .ok_or(NotAnswered::Unknown)?;
        if !detail.record.status.open() {
            return Err(NotAnswered::Ended);
        }
        if detail.record.proposal.revision != seen.revision
            || Self::word(inner, detail) != seen.word
        {
            return Err(NotAnswered::Changed);
        }
        if inner.pending.contains_key(&id) {
            return Ok(true);
        }
        match inner.running.get(&id) {
            Some(waiting) if !waiting.left => Ok(false),
            // Also a change that needed no yes: nothing here can stop that.
            _ => Err(NotAnswered::Running),
        }
    }

    /// What a yes to a proposal is held to that no person reads: the arguments it is run with again, the request, what the tool named
    /// beside it, and the bytes of its file. With when it was asked, since a number can come back.
    fn mark_of(inner: &Inner, detail: &Detail) -> Option<String> {
        let proposal = &detail.record.proposal;
        let waiting = inner.pending.get(&proposal.id)?;
        let (kept, shown) = (&waiting.kept, &waiting.kept.shown);
        // A statement goes out as it stands on the sheet.
        let sheet = waiting.statement.as_ref().map(Statement::as_args);
        let all = json!([
            proposal.id,
            proposal.account_id,
            proposal.tool,
            proposal.asked_at,
            kept.raw,
            shown.body,
            shown.also,
            waiting.file_hash,
            sheet
        ]);
        Some(hex(all.to_string().as_bytes()))
    }

    /// These proposals whole, each with its mark, for a yes that is asked for: all of one moment. `Err` names the first that does not
    /// wait as it was shown.
    pub fn whole_marked(
        &self,
        shown: &[(u64, AsShown<'_>)],
    ) -> Result<Vec<Marked>, (u64, NotAnswered)> {
        let inner = self.lock();
        let of = |(id, seen): &(u64, AsShown<'_>)| {
            match Self::answerable(&inner, *id, *seen) {
                Ok(true) => {}
                Ok(false) => return Err((*id, NotAnswered::Running)),
                Err(why) => return Err((*id, why)),
            }
            let detail = inner.records.iter().find(|d| d.record.proposal.id == *id);
            let open = inner.pending.get(id);
            let statement = open.and_then(|waiting| waiting.statement.clone());
            let marked = |d| {
                Some((
                    Self::whole_of(&inner, d),
                    Self::mark_of(&inner, d)?,
                    statement,
                ))
            };
            detail.and_then(marked).ok_or((*id, NotAnswered::Unknown))
        };
        shown.iter().map(of).collect()
    }

    /// A yes from Gideon to these proposals, each when it still is what was said yes to (`same`). All of them are held against that under
    /// one lock and before the first gets its yes, since that changes what is said of others. In the order of `in_turn`.
    /// What comes of each is heard through what this gives for it. `None`: it does not wait any more, or is something else now, and
    /// this yes does nothing. Another one can have (`hears_of_another`).
    pub fn approve_same(
        &self,
        ids: &[u64],
        good: &Good,
        same: Same<'_>,
        now: u64,
    ) -> Vec<(u64, Option<oneshot::Receiver<Told>>)> {
        let mut inner = self.lock();
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        for id in &ids {
            self.hear(&mut inner, *id);
        }
        let held = |id: &u64| {
            let detail = inner.records.iter().find(|d| d.record.proposal.id == *id)?;
            let mark = Self::mark_of(&inner, detail)?;
            let revision = detail.record.proposal.revision;
            let statement = inner
                .pending
                .get(id)
                .and_then(|waiting| waiting.statement.as_ref());
            same(&Self::whole_of(&inner, detail), &mark, statement).then_some(revision)
        };
        let mut held: Vec<(u64, Option<u64>)> = ids.iter().map(|id| (*id, held(id))).collect();
        Self::in_turn(&inner, &mut held);
        let mut given = Vec::new();
        for (id, revision) in held {
            let yes = Yes {
                place: Place::Gideon,
                how: None,
                bulk: ids.len() > 1,
                good: Some(good.clone()),
            };
            let told = revision.and_then(|_| {
                self.approve(&mut inner, id, revision, yes, now).ok()?;
                let (sender, told) = oneshot::channel();
                inner.listeners.entry(id).or_default().push(sender);
                Some(told)
            });
            given.push((id, told));
        }
        given
    }

    /// As when nobody is left to tell the calls that stay open what came of theirs.
    #[cfg(test)]
    pub fn tells_nobody(&self) {
        self.lock().listeners.clear();
    }

    /// Hears what comes of a proposal that another yes has running. `None` when none has.
    pub fn hears_of_another(&self, id: u64) -> Option<oneshot::Receiver<Told>> {
        let mut inner = self.lock();
        if !inner.running.contains_key(&id) {
            return None;
        }
        let (sender, told) = oneshot::channel();
        inner.listeners.entry(id).or_default().push(sender);
        Some(told)
    }

    /// Why a proposal that had a yes waits again although nothing in it is another: the look could not be made, or it did not leave.
    pub fn why_not_sent(&self, id: u64) -> Option<Unread> {
        let inner = self.lock();
        let tried = inner.pending.get(&id)?.tried.as_ref()?;
        tried.had_yes.then_some(tried.what)
    }

    /// A no from Gideon to a proposal as it was shown there. Also after a yes, as long as nothing left: then nothing does.
    pub fn refuse_shown(&self, id: u64, seen: AsShown<'_>, now: u64) -> Result<(), NotAnswered> {
        let mut inner = self.lock();
        Self::answerable(&inner, id, seen)?;
        self.close(&mut inner, id, Answer::No(Place::Gideon), now, false);
        Ok(())
    }

    /// The user sends a proposal back from Gideon as it was shown there (`give_back`). Only one that waits.
    pub fn give_back_shown(
        &self,
        id: u64,
        seen: AsShown<'_>,
        remark: &str,
        answer: impl FnOnce(&str, Option<&Statement>) -> String,
        now: u64,
    ) -> Result<(), NotAnswered> {
        let mut inner = self.lock();
        if !Self::answerable(&inner, id, seen)? {
            return Err(NotAnswered::Running);
        }
        self.return_it(&mut inner, id, Place::Gideon, remark, answer, now);
        Ok(())
    }

    /// Changes a proposal by what the runner found in this turn. When it was a yes that had it running, it waits
    /// again and that yes is used up. When the turn does not hold any more (the user said yes to it, or changed it,
    /// while it was only looked at), nothing changes. `change` says whether it is another revision now.
    fn reopen(
        &self,
        id: u64,
        turn: Turn,
        change: impl FnOnce(&mut Waiting, &mut Proposal) -> bool,
    ) {
        let mut inner = self.lock();
        if Self::of_turn(&inner, id, turn).is_none() {
            return;
        }
        let had_yes = matches!(turn, Turn::Yes(_));
        let taken = if had_yes {
            inner.running.remove(&id)
        } else {
            inner.pending.remove(&id)
        };
        let Some(mut waiting) = taken else { return };
        let mut another = false;
        let not_done = std::mem::take(&mut waiting.not_done);
        if let Some(detail) = inner.record_mut(id) {
            let proposal = &mut detail.record.proposal;
            another = change(&mut waiting, proposal);
            if had_yes && !another && !waiting.blocked {
                // He said yes to what had become another. What he has to hear now is why that yes led to nothing.
                let at = proposal.stopped.as_ref().map_or_else(now_ms, |one| one.at);
                proposal.stopped = waiting.changed(at);
            }
            let account = proposal.account_id;
            detail.known.concerns.extend(not_done);
            detail.known = std::mem::take(&mut detail.known).built(
                proposal.account_id,
                &proposal.tool,
                &waiting.kept.shown,
                waiting.kept.source.as_ref(),
            );
            let (known, asked_at) = (detail.known.clone(), proposal.asked_at);
            let tool = proposal.tool.clone();
            let unbooked = Self::unbooked(&inner, Some(id), account, &waiting.kept.shown, None);
            let by = |one: &Option<Already>| one.as_ref().map(|one| one.by.clone());
            // Whoever looks sees how it is by now: the invoice was booked, or came to wait.
            another |= !had_yes && by(&unbooked) != by(&waiting.unbooked);
            if another {
                waiting.differed = true;
                waiting.unbooked = unbooked;
                let info = waiting.another_edition();
                if let Some(detail) = inner.record_mut(id) {
                    detail.record.proposal.statement = info;
                    detail.record.proposal.revision += 1;
                }
                waiting.waits = Self::waits_too(&inner, Some(id), &known, None);
                // Of this version: it can have become what went out before, or something else than that.
                let said = (waiting.done.take(), waiting.tried_before.take());
                (waiting.done, waiting.tried_before) = Self::told_by_now(
                    &inner,
                    id,
                    &known,
                    &tool,
                    asked_at,
                    (said.0.as_ref(), said.1.as_ref()),
                    &[],
                );
            }
        }
        if let Some(detail) = inner.record_mut(id) {
            if had_yes {
                detail.yes = None;
            }
            let record = &mut detail.record;
            let proposal = &mut record.proposal;
            proposal.lines = waiting.lines(proposal.stopped.as_ref());
            if had_yes {
                record.status = Status::Waiting;
                record.decision = None;
                record.decided_at = None;
                record.approved_in_chat = None;
                record.place = None;
                record.bulk = false;
            }
            detail.body = kept(&waiting.kept.shown.body);
            detail.facts = kept_facts(waiting.kept.shown.facts.as_ref());
            if had_yes && let (Some(log), Some(entry)) = (&self.log, detail.log_id) {
                log.wait_mcp(entry);
            }
        }
        inner.pending.insert(id, waiting);
        self.keep_version(&mut inner, id, another);
        if had_yes {
            // It is not on its way any more, and heard nothing itself as long as it was.
            self.tell_the_others(&mut inner);
            Self::tell(&mut inner, id, &Told::Waits);
        }
        drop(inner);
        self.changed();
    }

    /// Writes how a waiting proposal is now. `another`: it is another version. One that cannot be written may not outlive the
    /// program: at the next start the version before it would be there, and the next number would be given out for a second
    /// time, for something else.
    fn keep_version(&self, inner: &mut Inner, id: u64, another: bool) {
        if self.keep(inner, id, State::Waiting).is_err() && another {
            self.forget(inner, id, Unkept::Disk);
        }
    }

    /// The tool built something else than what waited. The proposal is that now, and says what differs from what
    /// the user last said yes to.
    /// `made`: the statement as the tool made it now.
    pub fn differs(&self, id: u64, turn: Turn, shown: Shown, made: Option<&Statement>, now: u64) {
        self.reopen(id, turn, |waiting, proposal| {
            let renewed = match (&mut waiting.statement, made) {
                (Some(statement), Some(made)) => statement.renew(made),
                _ => None,
            };
            waiting.tried = None;
            waiting.differed = true;
            waiting.blocked = false;
            proposal.title = shown.title.one_line();
            proposal.danger = shown.danger;
            waiting.kept.shown = shown;
            proposal.stopped = waiting.changed(now);
            if let Some((was, is)) = renewed {
                let stopped = proposal.stopped.get_or_insert(Stopped {
                    why: Why::Changed,
                    at: now,
                    mutation: None,
                    differs: Vec::new(),
                    seen: waiting.answered,
                    before: false,
                });
                stopped.differs.insert(
                    0,
                    Differs {
                        label: "Rekening".into(),
                        was: Some(was),
                        now: Some(is),
                        text: None,
                        amounts: false,
                    },
                );
            }
            proposal.statement = waiting.another_edition();
            true
        });
    }

    /// What the change does something with, as the tool found it in this turn.
    pub fn concerns(&self, id: u64, turn: Turn, concerns: Vec<Concern>) {
        let mut inner = self.lock();
        if Self::of_turn(&inner, id, turn).is_some()
            && let Some(detail) = inner.record_mut(id)
        {
            detail.known.concerns = concerns;
            if let Some(waiting) = inner.running.get_mut(&id) {
                waiting.not_done.clear();
            }
            Self::keep_the_bank_line(&mut inner, id);
        }
    }

    /// These are surely not done by a change that runs: nobody is told of them later.
    pub fn not_done_with(&self, id: u64, which: &[Concern]) {
        let mut inner = self.lock();
        if inner.running.contains_key(&id)
            && let Some(detail) = inner.record_mut(id)
        {
            let not = |one: &mut Concern| which.iter().any(|not| not.key == one.key);
            let taken: Vec<Concern> = detail.known.concerns.extract_if(.., not).collect();
            let left = inner.running.get_mut(&id).is_some_and(|waiting| {
                waiting.not_done.extend(taken);
                waiting.left
            });
            // When the program stops here, that is what is found of it. Where it cannot be written the one before it stays, that says no less.
            let detail = inner.records.iter().find(|d| d.record.proposal.id == id);
            if left && let (Some(folder), Some(detail)) = (self.folder.get(), detail) {
                let _ = folder.put_sent(id, &detail.for_folder());
            }
        }
    }

    /// Whether something was done since, or went out without a clear answer, of which this one says nothing. The last look of every yes, wherever it was
    /// given, once the tool said what it is about: then nothing leaves, and it waits as the next version. What waits or runs beside it is after it.
    pub fn did_not_say(&self, id: u64) -> bool {
        let inner = self.lock();
        let Some(waiting) = inner.running.get(&id) else {
            return false;
        };
        let Some(detail) = inner.records.iter().find(|d| d.record.proposal.id == id) else {
            return false;
        };
        let proposal = &detail.record.proposal;
        let said = (waiting.done.as_ref(), waiting.tried_before.as_ref());
        let knowing = waiting.knowing();
        let since = proposal.asked_at;
        let (done, tried) = Self::told_by_now(
            &inner,
            id,
            &detail.known,
            &proposal.tool,
            since,
            said,
            &knowing,
        );
        let known = |other: u64| {
            let all = said.0.into_iter().chain(said.1).flat_map(|one| &one.by);
            all.clone().any(|(id, _)| *id == other)
        };
        let all = done.iter().chain(&tried).flat_map(|one| &one.by);
        let mut over = all.filter(|(_, over)| *over);
        over.any(|(other, _)| !known(*other))
    }

    /// The tool cannot build it any more, for the reason in `stopped`. What waits is still the version before.
    ///
    /// What an earlier look found in that version is still true and still not seen, so it stays there to read.
    pub fn blocked(&self, id: u64, turn: Turn, mut stopped: Stopped) {
        self.reopen(id, turn, |waiting, proposal| {
            stopped.seen = waiting.answered;
            stopped.before = true;
            if let Some(found) = waiting.changed(stopped.at) {
                stopped.differs.extend(found.differs);
            }
            waiting.tried = None;
            waiting.differed = true;
            waiting.blocked = true;
            let before = proposal.stopped.as_ref().filter(|before| {
                (before.why, &before.mutation, &before.differs)
                    == (stopped.why, &stopped.mutation, &stopped.differs)
            });
            let same = before.is_some();
            // Seen again is no news: what was shown of it is still what there is, and an answer to that counts.
            if let Some(before) = before {
                stopped.at = before.at;
            }
            proposal.stopped = Some(stopped);
            !same
        });
    }

    /// The look found what waits. When the tool could not build it before, it can again.
    pub fn as_shown(&self, id: u64, turn: Turn, now: u64) {
        self.reopen(id, turn, |waiting, proposal| {
            waiting.tried = None;
            if !std::mem::take(&mut waiting.blocked) {
                return false;
            }
            proposal.stopped = waiting.changed(now);
            true
        });
    }

    /// EB MCP could not look, so nothing was sent.
    pub fn not_looked(&self, id: u64, turn: Turn, what: Unread, why: String) {
        self.reopen(id, turn, |waiting, _| {
            let before = waiting.tried.as_ref().is_some_and(|tried| tried.had_yes);
            waiting.tried = Some(Tried {
                what,
                had_yes: before || matches!(turn, Turn::Yes(_)),
                why: message(&why),
            });
            false
        });
    }

    /// The account does not allow the change any more: it ends, when the turn still holds.
    pub fn refused(&self, id: u64, turn: Turn, why: String, now: u64) {
        let mut inner = self.lock();
        if Self::of_turn(&inner, id, turn).is_some() {
            self.close(&mut inner, id, Answer::Refused(why), now, false);
        }
    }

    /// Lets every write in the folder of proposals fail, as on a full disk, or no longer.
    #[cfg(test)]
    pub fn disk_full_for_test(&self, full: bool) {
        let folder = self.folder.get().unwrap();
        folder.full.store(full, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub fn folder_for_test(&self) -> &Folder {
        self.folder.get().unwrap()
    }

    /// Makes a proposal look `ms` older, for tests of what an old proposal may not do.
    #[cfg(test)]
    pub fn age_for_test(&self, id: u64, ms: u64) {
        let mut inner = self.lock();
        if let Some(detail) = inner.record_mut(id) {
            detail.record.proposal.asked_at = detail.record.proposal.asked_at.saturating_sub(ms);
        }
    }

    /// The same answer for exactly the proposals in `ids`, for a test: a yes without the versions it is for.
    #[cfg(test)]
    pub fn decide_all(&self, ids: &[u64], approve: bool, now: u64) -> DecideAll {
        let shown: Vec<(u64, Option<u64>)> = ids.iter().map(|id| (*id, None)).collect();
        self.decide_all_shown(&shown, approve, now)
    }

    /// The same answer for exactly these proposals, each with the revision the user saw. A proposal that came up meanwhile is not among
    /// them and keeps waiting. One that is another by now goes on waiting as well, and counts as gone.
    pub fn decide_all_shown(
        &self,
        shown: &[(u64, Option<u64>)],
        approve: bool,
        now: u64,
    ) -> DecideAll {
        let mut done = DecideAll::default();
        let mut inner = self.lock();
        let mut shown = shown.to_vec();
        Self::in_turn(&inner, &mut shown);
        for (id, revision) in shown {
            if done.decided.contains(&id) || done.gone.contains(&id) {
                continue;
            }
            let answered = if approve {
                self.approve(&mut inner, id, revision, Yes::window(true), now)
                    .is_ok()
            } else {
                inner.pending.contains_key(&id)
                    && self.close_one(&mut inner, id, Answer::No(Place::Window), now, true)
            };
            if answered {
                done.decided.push(id);
            } else {
                done.gone.push(id);
            }
        }
        if !approve {
            self.tell_of(&mut inner, &done.decided);
        }
        done
    }

    /// An AI client takes a waiting proposal back, with `reason` as the history shows it. Only a proposal that
    /// still waits can go: once the user approved, the change runs and is no longer the client's to stop.
    pub fn withdraw(&self, id: u64, reason: String, now: u64) -> Result<(), NotWithdrawn> {
        let mut inner = self.lock();
        // What the owner put up himself is not the client's to take back, also not when it came up since the caller looked.
        let of = |d: &&Detail| d.record.proposal.id == id;
        let detail = inner.records.iter().find(of);
        if detail.is_some_and(|d| d.record.proposal.is_of_the_owner()) {
            return Err(NotWithdrawn::Unknown);
        }
        if !inner.pending.contains_key(&id) {
            return Err(match inner.record_mut(id) {
                Some(detail) => NotWithdrawn::NotWaiting(detail.record.status),
                None => NotWithdrawn::Unknown,
            });
        }
        self.close(&mut inner, id, Answer::Withdrawn(reason), now, false);
        Ok(())
    }

    /// The user sends a waiting proposal back to the AI client with `remark`. `revision`: the one that stood on the screen when he sent
    /// it; to another one it does not go. `answer` makes the text the client gets from the remark and, for a statement, the sheet as it
    /// stands.
    pub fn give_back(
        &self,
        id: u64,
        revision: u64,
        remark: &str,
        answer: impl FnOnce(&str, Option<&Statement>) -> String,
        now: u64,
    ) -> Result<(), NotApproved> {
        let mut inner = self.lock();
        if !inner.pending.contains_key(&id) {
            return Err(NotApproved::Gone);
        }
        let is_now = Self::revision_of(&inner, id);
        if revision != is_now {
            return Err(NotApproved::Changed(is_now));
        }
        self.return_it(&mut inner, id, Place::Window, remark, answer, now)
            .then_some(())
            .ok_or(NotApproved::Gone)
    }

    fn return_it(
        &self,
        inner: &mut Inner,
        id: u64,
        place: Place,
        remark: &str,
        answer: impl FnOnce(&str, Option<&Statement>) -> String,
        now: u64,
    ) -> bool {
        let statement = inner.pending.get(&id).and_then(|w| w.statement.as_ref());
        let returned = Answer::Returned {
            place,
            remark: remark.to_owned(),
            message: answer(remark, statement),
        };
        self.close(inner, id, returned, now, false)
    }

    /// The statement of a proposal that still waits, as the sheet shows it.
    pub fn statement(&self, id: u64) -> Option<crate::statement::View> {
        let inner = self.lock();
        let statement = inner.pending.get(&id)?.statement.as_ref()?;
        let mut view = statement.view();
        view.revision = Self::revision_of(&inner, id);
        Some(view)
    }

    /// One change from the sheet to the statement of a waiting proposal. The proposal's lines follow, so the
    /// queue and the history say what the user approved. `None` when it does not wait any more. `known`: what was read in before on an account.
    pub fn statement_edit(
        &self,
        id: u64,
        revision: u64,
        edit: crate::statement::Edit,
        known: impl Fn(&Statement, Went<'_>) -> Result<Arc<ReadBefore>, String>,
    ) -> Option<Result<crate::statement::View, String>> {
        let mut inner = self.lock();
        let is_now = Self::revision_of(&inner, id);
        inner.pending.get(&id)?.statement.as_ref()?;
        if revision != is_now {
            return Some(Err(SHEET_CHANGED.to_owned()));
        }
        let edited = self.edit(&mut inner, id, vec![edit], known);
        let view = inner.pending.get(&id)?.statement.as_ref()?.view();
        let revision = Self::revision_of(&inner, id);
        drop(inner);
        if let Err(why) = edited {
            return Some(Err(why.says()));
        }
        self.changed();
        Some(Ok(crate::statement::View { revision, ..view }))
    }

    /// The same from Gideon, for what was shown there: all of these or none.
    pub fn statement_edit_shown(
        &self,
        id: u64,
        seen: AsShown<'_>,
        edits: Vec<crate::statement::Edit>,
        known: impl Fn(&Statement, Went<'_>) -> Result<Arc<ReadBefore>, String>,
    ) -> Result<(), NotEdited> {
        let mut inner = self.lock();
        match Self::answerable(&inner, id, seen) {
            Ok(true) => {}
            Ok(false) => return Err(NotEdited::Not(NotAnswered::Running)),
            Err(why) => return Err(NotEdited::Not(why)),
        }
        self.edit(&mut inner, id, edits, known)?;
        drop(inner);
        self.changed();
        Ok(())
    }

    fn edit(
        &self,
        inner: &mut Inner,
        id: u64,
        edits: Vec<crate::statement::Edit>,
        known: impl Fn(&Statement, Went<'_>) -> Result<Arc<ReadBefore>, String>,
    ) -> Result<(), NotEdited> {
        let gone = || NotEdited::Not(NotAnswered::Ended);
        let at = inner
            .records
            .iter()
            .position(|d| d.record.proposal.id == id);
        let at = at.ok_or_else(gone)?;
        let proposal = &inner.records[at].record.proposal;
        let (account, this) = (proposal.account_id, (id, proposal.asked_at));
        let was = inner.pending.get(&id).and_then(|one| one.statement.clone());
        let mut statement = was.ok_or_else(gone)?;
        let place = statement.account().map(|one| one.id);
        for edit in edits {
            statement.apply(edit).map_err(NotEdited::Cannot)?;
        }
        if statement.account().map(|one| one.id) != place {
            if let Some(other) = Self::same_file(inner, Some(id), account, &statement) {
                return Err(NotEdited::SameFile(other));
            }
            let went = |other: u64, asked_at: u64| {
                (other, asked_at) != this && Self::went(inner, other, asked_at)
            };
            statement.known = known(&statement, &went).map_err(NotEdited::NotKnown)?;
        }
        if statement.doubles() {
            return Err(NotEdited::Doubles);
        }
        statement.is_another();
        let info = statement.info();
        let Some(waiting) = inner.pending.get_mut(&id) else {
            return Err(gone());
        };
        waiting.statement = Some(statement);
        let stopped = inner.records[at].record.proposal.stopped.clone();
        let lines = waiting.lines(stopped.as_ref());
        let proposal = &mut inner.records[at].record.proposal;
        proposal.lines = lines;
        proposal.statement = Some(info);
        proposal.revision += 1;
        self.keep_version(inner, id, true);
        Ok(())
    }

    fn revision_of(inner: &Inner, id: u64) -> u64 {
        inner
            .records
            .iter()
            .find(|d| d.record.proposal.id == id)
            .map_or(1, |d| d.record.proposal.revision)
    }

    /// Ends one waiting proposal without the user's answer: refused (`Answer::Refused`) or lapsed.
    pub fn end(&self, id: u64, answer: Answer, now: u64) -> bool {
        let mut inner = self.lock();
        inner.pending.contains_key(&id) && self.close(&mut inner, id, answer, now, false)
    }

    /// The changes of this account, held as they are: nothing of it gets a yes, begins, ends or comes up for as long as this is there.
    pub fn hold(&self, account: Uuid) -> Held<'_> {
        Held {
            all: self,
            inner: self.lock(),
            account,
        }
    }

    /// Ends every waiting proposal of an account with `answer`: refused when the account is removed or set to
    /// read-only, lapsed when its sign-in details changed. How many there were.
    pub fn end_account(&self, account_id: Uuid, answer: Answer, now: u64) -> usize {
        self.end_account_where(account_id, |_| Some(answer.clone()), now)
    }

    /// Ends the waiting proposals of an account that `pick` gives an answer for, and leaves the rest waiting:
    /// the user turned one kind of change off and kept another. How many it ended.
    pub fn end_account_where(
        &self,
        account_id: Uuid,
        pick: impl Fn(&Proposal) -> Option<Answer>,
        now: u64,
    ) -> usize {
        let mut inner = self.lock();
        let ended: Vec<(u64, Answer)> = inner
            .records
            .iter()
            .filter(|d| {
                d.record.proposal.account_id == account_id
                    && inner.pending.contains_key(&d.record.proposal.id)
            })
            .filter_map(|d| pick(&d.record.proposal).map(|answer| (d.record.proposal.id, answer)))
            .collect();
        for (id, answer) in &ended {
            self.close_one(&mut inner, *id, answer.clone(), now, false);
        }
        let ids: Vec<u64> = ended.iter().map(|(id, _)| *id).collect();
        self.tell_of(&mut inner, &ids);
        ended.len()
    }

    /// The outcome of a change that ran: done with the tool's answer, or failed with the error. Only a
    /// running record takes it; one that was refused or lapsed keeps saying so.
    pub fn finish(&self, id: u64, outcome: Result<&Value, String>, now: u64) {
        self.finish_noted(id, outcome, None, now);
    }

    /// As `finish`, with what did not come of a change that is done (`Record::note`).
    pub fn finish_noted(
        &self,
        id: u64,
        outcome: Result<&Value, String>,
        note: Option<String>,
        now: u64,
    ) {
        let mut inner = self.lock();
        inner.running.remove(&id);
        let Some(detail) = inner.record_mut(id) else {
            return;
        };
        if detail.record.status != Status::Running {
            return;
        }
        match outcome {
            Ok(result) => {
                detail.record.status = Status::Done;
                detail.record.note = note;
                detail.result = Some(kept_result(result));
            }
            Err(message) => {
                detail.record.status = Status::Failed;
                detail.record.error = Some(message);
            }
        }
        detail.finished_at = Some(now);
        let _ = self.keep(&mut inner, id, State::Ended);
        self.tell_the_others(&mut inner);
        drop(inner);
        self.changed();
    }

    /// A change that is there without all that goes with it (`Detail::some_done`).
    pub fn finish_in_part(&self, id: u64, result: &Value, note: Option<String>, now: u64) {
        if let Some(detail) = self.lock().record_mut(id) {
            detail.some_done = true;
        }
        self.finish_noted(id, Ok(result), note, now);
    }

    /// A change that failed. `some_done`: part of it was carried out before that.
    pub fn finish_failed(&self, id: u64, message: String, some_done: bool, now: u64) {
        if some_done && let Some(detail) = self.lock().record_mut(id) {
            detail.some_done = true;
        }
        self.finish(id, Err(message), now);
    }

    /// Ends the record of a change whose own task broke off (a change without approval): unknown when its
    /// request was let go, failed when not. A proposal that waits or that the runner has is left alone.
    pub fn stopped_halfway(&self, id: u64, sent: bool, why: &str, now: u64) {
        {
            let inner = self.lock();
            if inner.pending.contains_key(&id) || inner.running.contains_key(&id) {
                return;
            }
        }
        if sent {
            let tool = self.get(id).map(|detail| detail.record.proposal.tool);
            let tool = tool.unwrap_or_default();
            let to_the_client = json!({"status": Status::Unknown.dutch(), "let_op": crate::tools::unknown_note(&tool, why)});
            let note = crate::tools::unknown_for_the_owner(&tool, why);
            self.finish_unknown(id, &to_the_client, note, now);
        } else {
            self.finish(id, Err(why.to_owned()), now);
        }
    }

    /// Tells the calls that stay open for a proposal how its change ended.
    pub fn ended(&self, id: u64, error: bool, text: String) {
        Self::tell(&mut self.lock(), id, &Told::Ended { error, text });
    }

    /// The end of a change whose outcome is not known (`Status::Unknown`): the tool's answer is kept, and `note`
    /// says what to look at before anyone tries again. Only a running record takes it.
    pub fn finish_unknown(&self, id: u64, result: &Value, note: String, now: u64) {
        let mut inner = self.lock();
        inner.running.remove(&id);
        let Some(detail) = inner.record_mut(id) else {
            return;
        };
        if detail.record.status != Status::Running {
            return;
        }
        detail.record.status = Status::Unknown;
        detail.record.note = Some(note);
        detail.result = Some(kept_result(result));
        detail.finished_at = Some(now);
        let _ = self.keep(&mut inner, id, State::Ended);
        self.tell_the_others(&mut inner);
        drop(inner);
        self.changed();
    }

    /// The change that has not ended and is the very same: a client that gave up on its call has no voorstel_id and
    /// may send the call again, which would put the same change in the queue twice. Its id. `beside`: the client
    /// means another one next to that one, so there is none.
    pub fn open_as(&self, known: &Known, beside: Option<u64>) -> Option<u64> {
        let inner = self.lock();
        let same = Self::open_same(&inner, known);
        if beside.is_some_and(|beside| same.iter().any(|(id, _)| *id == beside)) {
            return None;
        }
        same.first().map(|(id, _)| *id)
    }

    /// Whether a proposal that has not ended was asked in this conversation.
    pub fn asked_in(&self, id: u64, conversation: Option<&str>) -> bool {
        let inner = self.lock();
        let open = inner.pending.get(&id).or_else(|| inner.running.get(&id));
        conversation.is_some() && open.is_some_and(|w| w.conversation.as_deref() == conversation)
    }

    /// The waiting proposals, oldest first.
    pub fn list(&self) -> Vec<Proposal> {
        let inner = self.lock();
        inner
            .pending
            .keys()
            .filter_map(|id| {
                inner
                    .records
                    .iter()
                    .find(|d| d.record.proposal.id == *id)
                    .map(|d| d.record.proposal.clone())
            })
            .collect()
    }

    /// The file of a proposal that still waits, with the bytes that go out after Goedkeuren; `None` when it has
    /// none or no longer waits. The preview shows only this, never a path from elsewhere.
    pub fn waiting_file(&self, id: u64) -> Option<(Attachment, Arc<[u8]>)> {
        let inner = self.lock();
        let sent = inner.pending.get(&id)?.file.clone()?;
        inner
            .records
            .iter()
            .find(|d| d.record.proposal.id == id)
            .and_then(|d| d.record.proposal.file.clone())
            .map(|file| (file, sent))
    }

    pub fn count(&self) -> usize {
        self.lock().pending.len()
    }

    /// The history, newest first, without the technical data; at most `limit` records.
    pub fn history(&self, limit: Option<usize>) -> Vec<Record> {
        self.lock()
            .records
            .iter()
            .rev()
            .enumerate()
            // What somebody still has to look at is told however many came after it.
            .filter(|(nth, d)| {
                *nth < limit.unwrap_or(CAPACITY) || limit.is_none() && d.record.to_settle()
            })
            .map(|(_, d)| d.record.clone())
            .collect()
    }

    /// What ended, the latest first: by the whole second in which it did, and then by its number, since a no to many has one moment.
    /// `before`: only what comes after this place in that order. At most `limit` that `wanted` takes, and whether there are more.
    pub fn ended_whole(
        &self,
        before: Option<(u64, u64)>,
        limit: usize,
        wanted: &dyn Fn(&Detail) -> bool,
    ) -> (Vec<Detail>, bool) {
        let inner = self.lock();
        let mut found: Vec<&Detail> = inner
            .records
            .iter()
            .filter(|d| !d.record.status.open())
            .filter(|d| before.is_none_or(|before| d.place_in_time() < before))
            .collect();
        found.sort_by_key(|d| std::cmp::Reverse(d.place_in_time()));
        let mut found = found.into_iter().filter(|d| wanted(d));
        let page = found.by_ref().take(limit).cloned().collect();
        (page, found.next().is_some())
    }

    /// One proposal with its technical data.
    pub fn get(&self, id: u64) -> Option<Detail> {
        self.lock()
            .records
            .iter()
            .find(|d| d.record.proposal.id == id)
            .cloned()
    }

    /// The proposals asked at or after `since_ms`, newest first, with their technical data.
    pub fn since(&self, since_ms: u64) -> Vec<Detail> {
        self.lock()
            .records
            .iter()
            .rev()
            .filter(|d| d.record.proposal.asked_at >= since_ms)
            .cloned()
            .collect()
    }

    /// What waits or runs, however old, and everything asked at or after `since_ms`, newest first.
    pub fn open_or_since(&self, since_ms: u64) -> Vec<Detail> {
        self.lock()
            .records
            .iter()
            .rev()
            .filter(|d| d.record.status.open() || d.record.proposal.asked_at >= since_ms)
            .cloned()
            .collect()
    }

    /// The highest id given out so far; 0 before the first.
    pub fn last_id(&self) -> u64 {
        self.lock().next.saturating_sub(1)
    }

    /// Opens what is kept in the data folder `dir`: the history, and the proposals with files of their own. What
    /// waited goes on waiting. What was being sent when EB MCP stopped comes back as `Unknown`. The folder is this
    /// program's alone from now on: `Err` when another has it, or when it cannot be used. Called once, at startup, before
    /// any tool call.
    pub fn open_in(&self, dir: &Path) -> Result<(), NotOpen> {
        let folder = Folder::open(dir)?;
        let found = folder.all();
        self.load(
            history_file(dir),
            &found.iter().map(|kept| kept.id).collect(),
        );
        let now = now_ms();
        let (waits, unknown) = {
            let mut inner = self.lock();
            let (found, strange): (Vec<_>, Vec<_>) = found
                .into_iter()
                .partition(|kept| kept.id < inner.next + FAR);
            for kept in strange {
                log::warn!(
                    "proposal {} is not a number of this EB MCP; its files stay where they are",
                    kept.id
                );
            }
            let highest = found.last().map_or(0, |kept| kept.id);
            inner.next = inner.next.max(highest + 1);
            let mut waiting = Vec::new();
            let mut unknown = 0;
            for kept in found {
                match self.take_in(&mut inner, &folder, kept, now) {
                    Taken::Waits(detail, one) => waiting.push((*detail, *one)),
                    Taken::Unknown => unknown += 1,
                    Taken::Over => {}
                }
            }
            // After the others, since they say what is not certain.
            let mut waits = 0;
            for (detail, one) in waiting {
                waits += usize::from(Self::wait_on(&mut inner, &folder, detail, one, now));
            }
            Self::name_the_others(&mut inner);
            // What ended just before the program stopped, and was not told yet.
            self.tell_the_others(&mut inner);
            (waits, unknown)
        };
        if self.folder.set(folder).is_err() {
            log::warn!("approvals: opened twice, the first folder stays in use");
        }
        {
            // With the moments as they are believed now: by when it was asked a file and the history are known to be of the same
            // change.
            let mut inner = self.lock();
            let ids: Vec<u64> = inner.pending.keys().copied().collect();
            for id in ids {
                let _ = self.keep(&mut inner, id, State::Waiting);
            }
        }
        self.changed();
        log::info!("approvals: {waits} proposal(s) go on waiting, {unknown} change(s) broke off");
        self.tidy(now);
        Ok(())
    }

    /// What the files of one number say, held against the history.
    fn take_in(
        &self,
        inner: &mut Inner,
        folder: &Folder,
        kept: proposals::Kept,
        now: u64,
    ) -> Taken {
        let id = kept.id;
        for why in [
            kept.waiting.as_ref().and_then(|w| w.as_ref().err()),
            kept.sent.as_ref().and_then(|s| s.as_ref().err()),
        ]
        .into_iter()
        .flatten()
        {
            log::warn!("a file of proposal {id} is set aside, it cannot be read: {why}");
        }
        let has_sent = kept.sent.is_some();
        let mut sent = kept.sent.and_then(Result::ok);
        let damaged = matches!(kept.waiting, Some(Err(_)));
        let mut found = kept.waiting.and_then(Result::ok);
        if let Some(found) = &mut found
            && let Some(again) = &found.saved.waiting
        {
            // Its own request, that is whole: the one of its record can be cut short.
            found.saved.detail.know_whom_it_reminded(&again.shown.body);
        }
        for detail in sent
            .iter_mut()
            .chain(found.as_mut().map(|f| &mut f.saved.detail))
        {
            detail.know_what_it_did();
        }
        let state = found.as_ref().map(|f| f.saved.state);
        let in_file = found.as_ref().map(|f| &f.saved.detail);
        // It may have left, and no file says what came of it.
        let left = match state {
            Some(State::Ended) => in_file.is_some_and(|d| d.record.status == Status::Unknown),
            Some(State::Sending) => true,
            _ => has_sent,
        };
        // An older EB MCP, which knows no such files, can have given the number out once more. Then what the history has under it
        // is another change, that ended with that program, and what waits here waits for a yes to the wrong number.
        let asked_at = |d: &Detail| d.record.proposal.asked_at;
        let of_file = sent.as_ref().or(in_file).map(asked_at);
        if let Some(theirs) = inner.record_mut(id)
            && of_file.is_some_and(|at| at != asked_at(theirs))
        {
            match theirs.record.status {
                Status::Waiting => lapsed(theirs, LAPSED_RESTART, now),
                Status::Running => stopped_while_running(theirs, now),
                _ => {}
            }
        }
        // It is over, and the history has it. What was told to have ended never comes back as something that waits.
        let ended = inner
            .record_mut(id)
            .filter(|d| !d.record.status.open())
            .cloned();
        if let Some(over) = ended {
            let from_file = sent.or_else(|| in_file.filter(|_| left).cloned());
            let same = from_file
                .as_ref()
                .or(in_file)
                .is_none_or(|d| d.record.proposal.asked_at == over.record.proposal.asked_at);
            let status = over.record.status;
            if left && !same {
                let Some(mut detail) = from_file else {
                    return Taken::Over;
                };
                let new = inner.next;
                inner.next += 1;
                detail.record.proposal.id = new;
                came_to_nothing_known(&mut detail, now);
                if let Some(note) = &mut detail.record.note {
                    note.push_str(&format!(" Dit was eerder voorstel {id}; dat nummer is intussen van een andere wijziging."));
                }
                if folder.put_sent(new, &detail.for_folder()).is_ok() {
                    folder.remove(id);
                }
                inner.put_back(detail);
                return Taken::Unknown;
            }
            folder.remove_waiting(id);
            // How it ended was written, and only the history did not have it yet.
            if status == Status::Lapsed
                && same
                && state == Some(State::Ended)
                && !left
                && let Some(found) = found
            {
                folder.remove_sent(id);
                inner.put_back(found.saved.detail);
                return Taken::Over;
            }
            // An older EB MCP lets what ran lapse, and says that nothing was changed. The file knows better.
            if left && matches!(status, Status::Lapsed | Status::Unknown) {
                let mut detail = match (status, from_file) {
                    // The history has it whole, but for what an older one left out.
                    (Status::Unknown, Some(from_file)) => Detail {
                        // It says itself who surely got none.
                        known: if over.known.concerns.iter().any(|one| one.lately)
                            || (over.record.proposal.tool == "facturen_mailen"
                                && !over.known.concerns.is_empty())
                        {
                            over.known.clone()
                        } else {
                            from_file.known
                        },
                        ..over.clone()
                    },
                    (_, Some(from_file)) => from_file,
                    (_, None) => over.clone(),
                };
                came_to_nothing_known(&mut detail, now);
                if !has_sent || status == Status::Lapsed {
                    let _ = folder.put_sent(id, &detail.for_folder());
                }
                inner.put_back(detail);
                return Taken::Unknown;
            }
            folder.remove_sent(id);
            return Taken::Over;
        }
        if left || damaged && state.is_none() {
            // Nobody can say how far a file was that cannot be read.
            let mut detail = sent
                .or_else(|| in_file.cloned())
                .or_else(|| inner.record_mut(id).cloned())
                .unwrap_or_else(|| unreadable(id, now));
            came_to_nothing_known(&mut detail, now);
            let _ = folder.put_sent(id, &detail.for_folder());
            if let Some(state) = state {
                inner.on_disk.insert(id, state);
            }
            inner.put_back(detail);
            return Taken::Unknown;
        }
        let Some(proposals::Found { saved, bytes }) = found else {
            return Taken::Over;
        };
        let mut detail = saved.detail;
        inner.on_disk.insert(id, saved.state);
        if saved.state == State::Waiting {
            if saved
                .waiting
                .as_ref()
                .is_some_and(|again| again.words != WORDS)
            {
                log::info!("proposal {id} has the words of another version, and lapses");
                lapsed(&mut detail, LAPSED_OLD_WORDS, now);
                inner.put_back(detail);
                return Taken::Over;
            }
            let waiting = saved
                .waiting
                .ok_or_else(|| "it does not say what waits".to_owned())
                .and_then(|again| {
                    Waiting::from_saved(again, bytes, detail.record.proposal.asked_at)
                });
            match waiting {
                Ok(mut waiting) => {
                    believed(&mut detail, &mut waiting, now);
                    return Taken::Waits(Box::new(detail), Box::new(waiting));
                }
                Err(why) => {
                    log::warn!("proposal {id} cannot wait any more: {why}");
                    lapsed(&mut detail, LAPSED_DAMAGED, now);
                }
            }
        }
        inner.put_back(detail);
        Taken::Over
    }

    /// Lets a proposal from its file wait again. `false` when it is a copy of another one that waits: only when the user was
    /// told of the two there may be two.
    fn wait_on(
        inner: &mut Inner,
        folder: &Folder,
        mut detail: Detail,
        waiting: Waiting,
        now: u64,
    ) -> bool {
        let id = detail.record.proposal.id;
        Self::with_its_bank_line(inner, &mut detail);
        let same: Vec<(u64, u64)> = Self::open_same(inner, &detail.known)
            .into_iter()
            .filter(|(other, _)| inner.pending.contains_key(other))
            .collect();
        if !same.is_empty() {
            // Of the two the later one says so, and a look can have made the first one the later.
            // One that said that the other runs had said before that it waits.
            let names = |waiting: &Waiting, id: u64| {
                [&waiting.waits, &waiting.done]
                    .into_iter()
                    .flatten()
                    .any(|others| others.by.iter().any(|(other, _)| *other == id))
            };
            let told = |other: u64| {
                names(&waiting, other) || inner.pending.get(&other).is_some_and(|w| names(w, id))
            };
            if !same.iter().any(|(other, _)| told(*other)) {
                log::warn!(
                    "proposal {id} is a copy of proposal {}, and is set aside",
                    same[0].0
                );
                for part in [proposals::Part::Json, proposals::Part::File] {
                    folder.set_aside(id, part);
                }
                inner.on_disk.remove(&id);
                lapsed(&mut detail, LAPSED_COPY, now);
                inner.put_back(detail);
                return false;
            }
        }
        let proposal = &mut detail.record.proposal;
        proposal.lines = waiting.lines(proposal.stopped.as_ref());
        inner.put_back(detail);
        inner.pending.insert(id, waiting);
        true
    }

    /// Says anew next to which others a proposal waits and which did the same, now that all are there: its file knows only that
    /// there were.
    fn name_the_others(inner: &mut Inner) {
        let ids: Vec<u64> = inner.pending.keys().copied().collect();
        for id in ids {
            let Some(detail) = inner.record_mut(id) else {
                continue;
            };
            let (known, asked_at) = (detail.known.clone(), detail.record.proposal.asked_at);
            let tool = detail.record.proposal.tool.clone();
            let account = detail.record.proposal.account_id;
            let named = inner.pending.get(&id).and_then(|w| w.waits.as_ref());
            let named = named.map(|w| w.by.clone()).unwrap_or_default();
            let waits = Self::waits_too(inner, Some(id), &known, Some(&named));
            let unbooked = inner.pending.get(&id).and_then(|waiting| {
                let named = &waiting.unbooked.as_ref()?.by;
                Self::unbooked(inner, Some(id), account, &waiting.kept.shown, Some(named))
            });
            let knowing = inner
                .pending
                .get(&id)
                .map(Waiting::knowing)
                .unwrap_or_default();
            let already = Self::already(inner, Some(id), &known, asked_at, &knowing);
            let tried = Self::warning(inner, &tool, &known, asked_at);
            let Some(waiting) = inner.pending.get_mut(&id) else {
                continue;
            };
            // Only the words. When it is about others than the file says it is a new version (`hear`).
            for (said, now) in [
                (&mut waiting.done, already),
                (&mut waiting.tried_before, tried),
                (&mut waiting.waits, waits),
                (&mut waiting.unbooked, unbooked),
            ] {
                if let (Some(said), Some(now)) = (said, now)
                    && said.by == now.by
                {
                    said.line = now.line;
                }
            }
            let waiting = waiting.clone();
            if let Some(detail) = inner.record_mut(id) {
                let proposal = &mut detail.record.proposal;
                proposal.lines = waiting.lines(proposal.stopped.as_ref());
            }
        }
    }

    /// The entries of the request log whose proposal still waits.
    pub fn waiting_log_ids(&self) -> Vec<u64> {
        let inner = self.lock();
        inner
            .records
            .iter()
            .filter(|d| inner.pending.contains_key(&d.record.proposal.id))
            .filter_map(|d| d.log_id)
            .collect()
    }

    /// Loads the history from `file` and saves to it from now on. Proposals that still waited when EB MCP stopped
    /// come back lapsed, and changes that ran unknown, unless they have a file (`open_in`). A missing, damaged or unknown file leaves the history empty: a damaged
    /// one is set aside and replaced at the next save. Called once, at startup, before any tool call.
    pub fn open(&self, file: PathBuf) {
        self.load(file, &BTreeSet::new());
    }

    /// `open`, that leaves the records in `kept` as they are: they have a file that says more.
    fn load(&self, file: PathBuf, kept: &BTreeSet<u64>) {
        logstore::sweep_half(&file);
        match logstore::read_versioned::<Snapshot>(&file, FORMAT) {
            Ok(Some(snapshot)) => {
                let (count, lapsed) = self.restore(snapshot, kept, now_ms());
                log::info!(
                    "approvals: {count} records loaded from {}, {lapsed} ended by the restart",
                    file.display()
                );
            }
            Ok(None) => {
                // What was before this nobody knows here, whether there was a history or not.
                self.lock().lost = now_ms();
                log::info!(
                    "approvals: no history yet at {}, starting empty",
                    file.display()
                );
            }
            Err(e) => {
                let aside = logstore::set_aside(&file);
                self.lock().lost = now_ms();
                log::warn!(
                    "approvals: {} not read ({e}), set aside as {}, starting empty",
                    file.display(),
                    aside.display()
                );
            }
        }
        if self.file.set(file).is_err() {
            log::warn!("approvals: opened twice, the first file stays in use");
        }
    }

    /// Takes over a saved history: how many records, and how many of them lapsed now.
    fn restore(&self, snapshot: Snapshot, kept: &BTreeSet<u64>, now: u64) -> (usize, usize) {
        let (mut lapsed, mut masked) = (0, false);
        let mut inner = self.lock();
        inner.pending.clear();
        inner.running.clear();
        inner.listeners.clear();
        inner.records.clear();
        let mut highest = 0;
        // One of before 0.19.0 can have been cleared up to the moment it was written.
        inner.lost = snapshot.lost.unwrap_or(snapshot.saved_at);
        for mut detail in snapshot.records {
            let record = &mut detail.record;
            // No number this program gives, and there is no counting on from it.
            if record.proposal.id > proposals::HIGHEST {
                log::warn!("a record of the history has no number it can have, and is left out");
                continue;
            }
            highest = highest.max(record.proposal.id);
            match record.status {
                Status::Waiting | Status::Running if kept.contains(&record.proposal.id) => {}
                Status::Waiting => {
                    record.status = Status::Lapsed;
                    record.decision = Some(Decision::Lapsed);
                    record.decided_at = Some(now);
                    record.error = Some(LAPSED_RESTART.to_owned());
                    lapsed += 1;
                }
                Status::Running => {
                    // Approved or auto, and stopped halfway: the decision stays, the outcome is unknown.
                    stopped_while_running(&mut detail, now);
                    lapsed += 1;
                }
                Status::Done
                | Status::Failed
                | Status::Unknown
                | Status::Refused
                | Status::Lapsed
                | Status::Withdrawn
                | Status::Returned => {}
            }
            detail.know_what_it_did();
            // One from a version before this can have a secret in its words, and is written without it.
            masked |= !matches!(hidden::kept(&detail), Ok(None));
            inner.push(detail);
        }
        let ids: Vec<u64> = inner.records.iter().map(|d| d.record.proposal.id).collect();
        for id in ids {
            Self::keep_the_bank_line(&mut inner, id);
        }
        inner.next = snapshot.next.clamp(1, proposals::HIGHEST).max(highest + 1);
        let count = inner.records.len();
        drop(inner);
        if masked || lapsed > 0 {
            // The lapsed ones are final now, and what was masked has to go from the file: it should say so too.
            self.changed();
        }
        (count, lapsed)
    }

    /// Whether something changed since the last save.
    pub fn dirty(&self) -> bool {
        self.changes.load(Ordering::SeqCst) != self.saved.load(Ordering::SeqCst)
    }

    /// Writes the history to the file `open` gave, when something changed since the last save. Compressing
    /// takes time for a full history: async code calls this through `spawn_blocking`. `Ok(true)` when a file
    /// was written.
    pub fn save(&self) -> Result<bool, String> {
        let Some(file) = self.file.get() else {
            return Ok(false);
        };
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        let changes = self.changes.load(Ordering::SeqCst);
        if changes == self.saved.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let (snapshot, ended, cleared) = {
            let inner = self.lock();
            let ended: Vec<(u64, Status)> = inner
                .records
                .iter()
                .filter(|d| !d.record.status.open())
                .map(|d| (d.record.proposal.id, d.record.status))
                .filter(|(id, _)| inner.on_disk.contains_key(id))
                .collect();
            let snapshot = Snapshot {
                format: FORMAT,
                app_version: APP_VERSION.to_owned(),
                saved_at: now_ms(),
                next: inner.next,
                lost: Some(inner.lost),
                records: inner.records.iter().map(Detail::for_disk).collect(),
            };
            (snapshot, ended, inner.cleared.clone())
        };
        logstore::write_gz(file, &snapshot)?;
        // The history on the disk has them now, so their files can go.
        if let Some(folder) = self.folder.get() {
            let mut inner = self.lock();
            // Only those that were cleared before it was written: a file that says how it ended would bring it back.
            for id in cleared {
                folder.remove(id);
                inner.on_disk.remove(&id);
                inner.cleared.retain(|c| *c != id);
            }
            for (id, status) in ended {
                folder.remove_waiting(id);
                // `tidy` removes it once it does not count any more.
                if status != Status::Unknown {
                    folder.remove_sent(id);
                }
                inner.on_disk.remove(&id);
            }
        }
        self.saved.store(changes, Ordering::SeqCst);
        Ok(true)
    }

    /// The export's lines: a header, then one line per record, oldest first, with the technical data.
    /// Every value in `hidden` (account usernames, 1Password references) is masked.
    pub fn export_lines(
        &self,
        hidden: &[String],
        exported_at: &DateTime<Local>,
    ) -> Result<Vec<String>, String> {
        let records: Vec<Detail> = self.lock().records.iter().map(Detail::for_disk).collect();
        let mut lines = vec![json!({
            "type": "header",
            "exportFormat": EXPORT_FORMAT,
            "app": "EB MCP",
            "appVersion": APP_VERSION,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "exportedAt": exported_at.timestamp_millis(),
            "exportedAtLocal": exported_at.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
            "counts": { "records": records.len() },
        })];
        for record in &records {
            lines.push(logstore::tagged("record", record)?);
        }
        logstore::masked_lines(&lines, hidden)
    }

    /// Writes the export into `dir` as `eb-mcp-akkoord-<YYYYMMDD-HHMMSS>.jsonl.gz` and returns its path.
    pub fn export(
        &self,
        dir: &Path,
        hidden: &[String],
        exported_at: &DateTime<Local>,
    ) -> Result<PathBuf, String> {
        let lines = self.export_lines(hidden, exported_at)?;
        logstore::write_export(dir, logstore::APPROVALS_PREFIX, exported_at, &lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    #[test]
    fn old_open_posts_use_the_argument_at_the_missing_position() {
        let account = Uuid::new_v4();
        let args = json!({"posten": [
            {"relatie_id": 7, "factuur": " F1 "},
            {"relatie_id": 7, "factuur": "c1"}
        ]});
        let rows = json!([null, {"crediteuren": false, "relatieId": 7, "factuurNummer": "C1"}]);
        let pair =
            json!({"CredDeb": "D", "RelatieId1": 7, "RelatieId2": 7, "FactuurNummer2": "C1"});
        for (tool, body) in [("openpost_afboeken", rows), ("openposten_verrekenen", pair)] {
            let expected = ["F1", "C1"].map(|number| {
                Concern::of(account, "open post", &format!("Debiteur 7 {number}"), "")
            });
            assert_eq!(
                Concern::open_posts(account, tool, &body, &args),
                expected,
                "{tool}"
            );
        }
    }

    fn ask(account_id: Uuid, title: impl Said) -> Ask {
        Ask {
            account_id,
            account: "Studio Noord".into(),
            client: "Claude".into(),
            tool: "mutatie_toevoegen".into(),
            title: title.words(),
            lines: vec![line("Bedrag", "2,00")],
            danger: false,
            file: None,
            statement: None,
            facts: None,
            label: String::new(),
            batch: None,
        }
    }

    #[test]
    fn shows_the_file_of_a_waiting_proposal_only_and_says_when_it_changed() {
        let dir = std::env::temp_dir().join(format!("ebmcp-preview-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Factuur 42.PDF");
        std::fs::write(&path, b"%PDF-1.4 factuur").unwrap();
        let file = Attachment::new(&path, "Factuur 42.PDF", b"%PDF-1.4 factuur");
        assert_eq!(
            file.kind.as_deref(),
            Some("application/pdf"),
            "by what the bytes are"
        );
        assert!(file.openable, "a PDF by its extension, any case");
        // A script that calls itself a PDF in the archive: no preview as a PDF, and Openen never runs it.
        let script = Attachment::new(&dir.join("start.command"), "factuur.pdf", b"#!/bin/sh\n");
        assert_eq!((script.kind.as_deref(), script.openable), (None, false));
        // A PDF under another name is still shown as the PDF it is.
        let renamed = Attachment::new(&dir.join("scan.dat"), "scan.dat", b"%PDF-1.7");
        assert_eq!(
            (renamed.kind.as_deref(), renamed.openable),
            (Some("application/pdf"), false)
        );
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff(b"\0\0\0\x18ftypheic\0\0\0\0"), Some("image/heic"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff(b"naam;bedrag"), None);
        assert_eq!(media_type("bon.JPG"), Some("image/jpeg"));
        assert_eq!(media_type("export.csv"), None);
        assert_eq!(media_type("zonder-extensie"), None);

        let approvals = Approvals::default();
        let (with_file, _answer) = up(
            &approvals,
            Ask {
                file: Some(file.clone()),
                ..ask(Uuid::nil(), "Bestand uploaden: Factuur 42.PDF")
            },
            technical(),
            1,
        );
        let (without, _other) = up(&approvals, ask(Uuid::nil(), "Mutatie"), technical(), 1);
        // The queue shows the file, without its bytes: those stay in the app.
        let listed = approvals.list()[0].file.clone().unwrap();
        assert_eq!(listed.sent, None);
        assert_eq!(
            Attachment {
                sent: file.sent.clone(),
                ..listed
            },
            file,
            "the queue shows it"
        );
        assert!(
            !serde_json::to_string(&file).unwrap().contains("sent"),
            "the bytes are never written out with the proposal"
        );
        assert_eq!(approvals.waiting_file(without.id), None);

        let preview = |approvals: &Approvals| {
            let (file, sent) = approvals.waiting_file(with_file.id).unwrap();
            file.preview(&sent)
        };
        assert!(!preview(&approvals).changed);
        assert_eq!(preview(&approvals).data, "JVBERi0xLjQgZmFjdHV1cg==");
        // The file changes on disk, or goes: the preview keeps showing what goes out, and says so.
        std::fs::write(&path, b"%PDF-1.4 iets anders").unwrap();
        let later = preview(&approvals);
        assert!(later.changed);
        assert_eq!(
            (later.data.as_str(), later.size),
            ("JVBERi0xLjQgZmFjdHV1cg==", 16)
        );
        std::fs::remove_file(&path).unwrap();
        let gone = preview(&approvals);
        assert!(gone.changed);
        assert_eq!(gone.data, "JVBERi0xLjQgZmFjdHV1cg==");

        // Answered: the file is no longer shown, whatever the id.
        assert!(approvals.decide(with_file.id, false, 2));
        assert_eq!(approvals.waiting_file(with_file.id), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Puts a proposal up that nothing like it waits for.
    fn up(approvals: &Approvals, ask: Ask, technical: Technical, now: u64) -> (Proposal, Heard) {
        let (proposal, told) = approvals.ask(ask, technical, None, now).unwrap();
        (proposal, Heard(told))
    }

    fn auto(approvals: &Approvals, ask: Ask, technical: Technical, now: u64) -> u64 {
        approvals
            .record_auto(ask, technical, None, now)
            .map_err(|(why, ..)| why)
            .unwrap()
    }

    /// What a call that stays open for a proposal has heard.
    struct Heard(oneshot::Receiver<Told>);

    impl Heard {
        fn ended(&mut self) -> Option<String> {
            match self.0.try_recv() {
                Ok(Told::Ended { error: true, text }) => Some(text),
                Ok(other) => panic!("heard {other:?}"),
                Err(_) => None,
            }
        }
    }

    /// A queue where a yes counts, and the yeses the runner got.
    fn running() -> (Approvals, mpsc::UnboundedReceiver<Work>) {
        let approvals = Approvals::default();
        let (yes, work) = mpsc::unbounded_channel();
        assert!(approvals.run_with(yes));
        (approvals, work)
    }

    fn yeses(work: &mut mpsc::UnboundedReceiver<Work>) -> Vec<u64> {
        std::iter::from_fn(|| work.try_recv().ok())
            .map(|w| w.id())
            .collect()
    }

    fn technical() -> Technical {
        Technical {
            args: json!({"omschrijving": "Parkeergarage", "account": "Studio Noord"}),
            body: json!({"mutatie": {"omschrijving": "Parkeergarage"}}),
            log_id: Some(4),
            known: Known::default(),
            conversation: None,
            again: Again::default(),
        }
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("ebmcp-approvals-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_link_to_pay_stays_in_memory_and_off_the_disk() {
        let dir = TempDir::new();
        let file = history_file(&dir.0);
        let approvals = Approvals::default();
        approvals.open(file.clone());
        let id = auto(
            &approvals,
            ask(Uuid::new_v4(), "Betaallink"),
            technical(),
            10,
        );
        approvals.finish(
            id,
            Ok(&json!({"data": {"betaallink": "https://betalen.example/abc", "periode": "3e kwartaal 2026"}})),
            20,
        );
        // The client asks for the outcome and gets the link.
        let now = approvals.get(id).unwrap();
        assert_eq!(
            now.result.unwrap()["data"]["betaallink"],
            "https://betalen.example/abc"
        );
        // The file and the export do not hold it.
        approvals.save().unwrap();
        let mut text = String::new();
        GzDecoder::new(std::fs::File::open(&file).unwrap())
            .read_to_string(&mut text)
            .unwrap();
        assert!(!text.contains("betalen.example"), "{text}");
        assert!(text.contains("3e kwartaal 2026"));
        let lines = approvals
            .export_lines(&[], &Local::now())
            .unwrap()
            .join("\n");
        assert!(!lines.contains("betalen.example"), "{lines}");
    }

    #[tokio::test]
    async fn an_answer_reaches_the_waiting_change_once() {
        let (approvals, mut work) = running();
        let account = Uuid::new_v4();
        let (first, mut yes) = up(&approvals, ask(account, "Eerste"), technical(), 1);
        let (second, mut no) = up(&approvals, ask(account, "Tweede"), technical(), 2);
        assert_eq!(
            approvals.list().iter().map(|p| p.id).collect::<Vec<_>>(),
            vec![first.id, second.id],
            "oldest first"
        );
        assert!(approvals.decide(first.id, true, 10));
        assert!(approvals.decide(second.id, false, 11));
        assert_eq!(yeses(&mut work), vec![first.id], "one yes, one run");
        assert_eq!(yes.ended(), None, "it runs");
        assert_eq!(no.ended().as_deref(), Some(REFUSED_BY_USER));
        assert_eq!(approvals.count(), 0);
        assert!(!approvals.decide(first.id, true, 12), "answered already");
        assert!(yeses(&mut work).is_empty(), "a second yes runs nothing");

        let approved = approvals.get(first.id).unwrap().record;
        assert_eq!(approved.decision, Some(Decision::Approved));
        assert_eq!(approved.status, Status::Running);
        assert_eq!(approved.decided_at, Some(10));
        let refused = approvals.get(second.id).unwrap().record;
        assert_eq!(
            (refused.decision, refused.status),
            (Some(Decision::Refused), Status::Refused)
        );
        approvals.finish(first.id, Ok(&json!({"mutNr": 3908})), 20);
        let done = approvals.get(first.id).unwrap();
        assert_eq!(done.record.status, Status::Done);
        assert_eq!(done.result, Some(json!({"mutNr": 3908})));
        assert_eq!(done.finished_at, Some(20));
        // A refused one stays refused, whatever is reported later.
        approvals.finish(second.id, Err("te laat".into()), 21);
        assert_eq!(
            approvals.get(second.id).unwrap().record.status,
            Status::Refused
        );
        approvals.finish_unknown(second.id, &json!({}), "kijk eerst".into(), 22);
        assert_eq!(
            approvals.get(second.id).unwrap().record.status,
            Status::Refused
        );
    }

    /// A change without a yes of which the task broke off. When its request had left the owner and the client each read it in their words.
    #[test]
    fn one_that_broke_off_after_it_left_is_unknown() {
        let approvals = Approvals::default();
        for (sent, ends) in [(true, Status::Unknown), (false, Status::Failed)] {
            let auto = ask(Uuid::new_v4(), "Mutatie");
            let auto = approvals.record_auto(auto, technical(), None, 1);
            let id = auto.ok().unwrap();
            approvals.stopped_halfway(id, sent, "Afgebroken", 5);
            let detail = approvals.get(id).unwrap();
            assert_eq!(detail.record.status, ends);
            if sent {
                let note = detail.record.note.unwrap();
                assert!(
                    note.contains("(Afgebroken). Kijk eerst in e-Boekhouden "),
                    "{note}"
                );
                let told = detail.result.unwrap()["let_op"].to_string();
                assert!(told.contains("NIET opnieuw"), "{told}");
            }
        }
    }

    #[tokio::test]
    async fn a_change_nobody_knows_the_outcome_of_is_neither_done_nor_failed() {
        let (approvals, _work) = running();
        let (proposal, _answer) = up(&approvals, ask(Uuid::new_v4(), "A"), technical(), 1);
        assert_eq!(
            approvals.decide_all(&[proposal.id], true, 10).decided,
            vec![proposal.id]
        );
        let result = json!({"data": {"uitkomst": "onbekend"}});
        approvals.finish_unknown(proposal.id, &result, "Kijk bij de open posten.".into(), 20);
        let detail = approvals.get(proposal.id).unwrap();
        assert_eq!(detail.record.status, Status::Unknown);
        assert_eq!(detail.record.status.dutch(), "onbekend");
        assert!(!detail.record.status.open());
        assert_eq!(
            detail.record.note.as_deref(),
            Some("Kijk bij de open posten.")
        );
        assert_eq!(detail.record.error, None);
        assert_eq!(detail.result, Some(result));
        assert_eq!(detail.finished_at, Some(20));
        assert_eq!(
            serde_json::to_value(detail.record.status).unwrap(),
            json!("unknown")
        );
        // It is over: a later report does not turn it into done.
        approvals.finish(proposal.id, Ok(&json!({})), 30);
        assert_eq!(
            approvals.get(proposal.id).unwrap().record.status,
            Status::Unknown
        );
    }

    #[tokio::test]
    async fn approve_all_answers_exactly_the_ids_it_was_given() {
        let (approvals, mut work) = running();
        let account = Uuid::new_v4();
        let (a, _ra) = up(&approvals, ask(account, "A"), technical(), 1);
        let (b, mut rb) = up(&approvals, ask(account, "B"), technical(), 2);
        // The user saw A and B; C came up after the list was drawn.
        let (c, mut rc) = up(&approvals, ask(account, "C"), technical(), 3);
        assert!(
            approvals.decide(b.id, false, 4),
            "B answered on its own first"
        );
        let done = approvals.decide_all(&[a.id, b.id, a.id, 999], true, 5);
        assert_eq!(done.decided, vec![a.id]);
        assert_eq!(done.gone, vec![b.id, 999]);
        assert_eq!(yeses(&mut work), vec![a.id]);
        assert_eq!(rb.ended().as_deref(), Some(REFUSED_BY_USER));
        assert!(rc.ended().is_none(), "C was not approved unseen");
        assert_eq!(
            approvals.list().iter().map(|p| p.id).collect::<Vec<_>>(),
            vec![c.id]
        );
        let refused = approvals.decide_all(&[c.id], false, 6);
        assert_eq!(refused.decided, vec![c.id]);
        assert_eq!(rc.ended().as_deref(), Some(REFUSED_BY_USER));
        assert_eq!(
            serde_json::to_value(&done).unwrap(),
            json!({"decided": [a.id], "gone": [b.id, 999]})
        );
        // Each record says how it was answered: A and C with the bulk action, B on its own.
        assert!(approvals.get(a.id).unwrap().record.bulk);
        assert!(!approvals.get(b.id).unwrap().record.bulk);
        let c_record = approvals.get(c.id).unwrap().record;
        assert!(c_record.bulk);
        assert_eq!(c_record.decision, Some(Decision::Refused));
        assert_eq!(
            serde_json::to_value(&approvals.history(None)[0]).unwrap()["bulk"],
            true
        );
    }

    #[test]
    fn a_record_saved_before_bulk_was_kept_loads_as_answered_on_its_own() {
        let mut saved = serde_json::to_value(Detail {
            record: Record {
                proposal: Proposal {
                    id: 1,
                    account_id: Uuid::nil(),
                    account: "Studio Noord".into(),
                    client: "Claude".into(),
                    tool: "mutatie_toevoegen".into(),
                    title: "Oud".into(),
                    lines: vec![],
                    danger: false,
                    asked_at: 1,
                    file: None,
                    statement: None,
                    revision: 1,
                    stopped: None,
                    label: String::new(),
                    batch: None,
                    expires_at: None,
                },
                decided_at: Some(2),
                decision: Some(Decision::Approved),
                status: Status::Done,
                error: None,
                note: None,
                remark: None,
                version: "0.4.0".into(),
                bulk: true,
                approved_in_chat: None,
                place: None,
                settled_at: None,
                forgotten: false,
            },
            args: Value::Null,
            body: Value::Null,
            result: None,
            log_id: Some(4),
            finished_at: Some(3),
            known: Known::default(),
            facts: None,
            counts_from: None,
            some_done: false,
            yes: None,
            sheet: None,
        })
        .unwrap();
        saved.as_object_mut().unwrap().remove("bulk");
        let detail: Detail = serde_json::from_value(saved).unwrap();
        assert!(!detail.record.bulk);
        assert_eq!(detail.record.proposal.title, "Oud");
    }

    /// Without what looks and sends, a yes leads nowhere: it does not count, and nothing is lost.
    #[test]
    fn a_yes_that_nothing_can_carry_out_leaves_the_proposal_waiting() {
        let approvals = Approvals::default();
        let (proposal, _heard) = up(&approvals, ask(Uuid::new_v4(), "Weg"), technical(), 1);
        assert!(!approvals.decide(proposal.id, true, 2));
        assert_eq!(
            approvals.decide_all(&[proposal.id], true, 2).gone,
            vec![proposal.id]
        );
        let (yes, work) = mpsc::unbounded_channel();
        assert!(approvals.run_with(yes));
        drop(work);
        assert!(!approvals.decide(proposal.id, true, 3));
        let record = approvals.get(proposal.id).unwrap().record;
        assert_eq!((record.status, record.decision), (Status::Waiting, None));
        assert_eq!(approvals.count(), 1);
    }

    /// The yes the runner got last.
    fn turn(work: &mut mpsc::UnboundedReceiver<Work>) -> Turn {
        match work.try_recv() {
            Ok(Work::Yes(_, yes)) => Turn::Yes(yes),
            _ => panic!("no yes"),
        }
    }

    fn shown(lines: &[(&'static str, &'static str)]) -> Shown {
        Shown {
            title: "Mutatie".into(),
            lines: lines.iter().map(|(l, v)| line(l, v)).collect(),
            ..Shown::default()
        }
    }

    /// A yes whose look finds something else is used up: the proposal waits again as its next revision, says
    /// what differs, and takes only a yes that names that revision.
    #[test]
    fn a_change_found_after_the_yes_makes_a_new_revision_with_a_yes_of_its_own() {
        let (approvals, mut work) = running();
        let (proposal, mut heard) = up(&approvals, ask(Uuid::new_v4(), "Mutatie"), technical(), 1);
        assert_eq!(proposal.revision, 1);
        assert!(approvals.decide(proposal.id, true, 2));
        let yes = turn(&mut work);
        let now_shown = shown(&[("Bedrag", "3,00")]);
        approvals.differs(proposal.id, yes, now_shown.clone(), None, 5);

        assert_eq!(heard.0.try_recv(), Ok(Told::Waits));
        let record = approvals.get(proposal.id).unwrap().record;
        assert_eq!(
            (record.status, record.decision, record.decided_at),
            (Status::Waiting, None, None)
        );
        let now = &approvals.list()[0];
        assert_eq!(now.revision, 2);
        assert_eq!(now.lines[0].label, "Let op, veranderd");
        assert!(
            now.lines[0].value.contains("Bedrag: was 2,00, is nu 3,00"),
            "{}",
            now.lines[0].value
        );
        assert_eq!(now.lines[1], line("Bedrag", "3,00"));
        let job = approvals.job(proposal.id, Turn::Look(2)).unwrap();
        assert_eq!(job.kept.shown, now_shown);

        // The yes for what was shown before, and a yes that does not say for what: neither counts.
        assert_eq!(
            approvals.approve_shown(proposal.id, 1, 3),
            Err(NotApproved::Changed(2))
        );
        assert!(!approvals.decide(proposal.id, true, 3));
        assert_eq!(
            approvals
                .decide_all_shown(&[(proposal.id, Some(1))], true, 3)
                .gone,
            vec![proposal.id]
        );
        assert!(yeses(&mut work).is_empty());
        assert_eq!(approvals.approve_shown(proposal.id, 2, 4), Ok(()));
        assert_eq!(
            approvals.approve_shown(proposal.id, 2, 4),
            Err(NotApproved::Gone),
            "two yeses at one moment: one counts"
        );
        // It is another yes than the first, and the first runs nothing any more.
        let second = turn(&mut work);
        assert_ne!(second, yes);
        assert!(approvals.job(proposal.id, yes).is_none());
        assert!(approvals.job(proposal.id, second).is_some());
        // Nor does anything leave under it, or under no yes at all.
        for not in [Some(yes), Some(Turn::Look(2)), None] {
            assert_eq!(approvals.sending(proposal.id, not), Err(NotLeft::Over));
        }
        assert_eq!(approvals.sending(proposal.id, Some(second)), Ok(()));
    }

    /// The mark a yes of the owner is held against is another one as soon as anything is another that he cannot read.
    #[test]
    fn the_mark_is_over_everything_nobody_can_read() {
        let (approvals, _work) = running();
        let (proposal, _told) = up(&approvals, ask(Uuid::nil(), "Tol"), technical(), 1);
        let id = proposal.id;
        let mark = |change: &dyn Fn(&mut Inner)| {
            let mut inner = approvals.lock();
            change(&mut inner);
            let detail = inner.records.iter().find(|d| d.record.proposal.id == id);
            Approvals::mark_of(&inner, detail.unwrap()).unwrap()
        };
        fn waits(inner: &mut Inner) -> &mut Waiting {
            inner.pending.values_mut().next().unwrap()
        }
        let first = mark(&|_| ());
        assert_eq!(first, mark(&|_| ()), "the same stays the same");
        type Change<'a> = (&'a str, &'a dyn Fn(&mut Inner));
        let changes: [Change; 6] = [
            ("when it was asked", &|inner| {
                inner.record_mut(1).unwrap().record.proposal.asked_at = 2;
            }),
            ("the arguments", &|inner| {
                waits(inner).kept.raw = json!({"bankregel_id": 8});
            }),
            ("the request", &|inner| {
                waits(inner).kept.shown.body = json!({"ledger": 2});
            }),
            ("what goes beside it", &|inner| {
                waits(inner).kept.shown.also = vec![("factuur".into(), json!(1))];
            }),
            ("the file", &|inner| {
                waits(inner).file_hash = Some("ab".into());
            }),
            ("a statement", &|inner| {
                let csv = b"Datum;Omschrijving;Bedrag\n01-02-2026;A;-1,50";
                waits(inner).statement = Some(Statement::new("k.csv", csv).unwrap());
            }),
        ];
        let mut before = first;
        for (what, change) in changes {
            let now = mark(change);
            assert_ne!(now, before, "{what}");
            before = now;
        }
    }

    /// A stop holds in the one place where a change begins to leave: for one that needs no yes, and for a yes that was asked for before a
    /// stop that is over by now.
    #[test]
    fn nothing_begins_to_leave_through_a_stop() {
        let mark = Arc::new(Mutex::new(Some("a".to_owned())));
        let (approvals, mut work) = running();
        let is = mark.clone();
        approvals.stop_by(move || is.lock().unwrap().clone());
        let id = auto(&approvals, ask(Uuid::nil(), "Tol"), technical(), 1);
        *mark.lock().unwrap() = None;
        assert_eq!(approvals.sending(id, None), Err(NotLeft::Stopped));
        *mark.lock().unwrap() = Some("b".into());
        assert_eq!(approvals.sending(id, None), Ok(()));

        let of = |title: &str| {
            let mut technical = technical();
            technical.body = json!({"mutatie": {"omschrijving": title}});
            technical
        };
        for (asked_for, leaves) in [("a", Err(NotLeft::Stopped)), ("b", Ok(()))] {
            let (proposal, _told) = up(&approvals, ask(Uuid::nil(), asked_for), of(asked_for), 1);
            let good = Good {
                ticket: "t".into(),
                until: Now::here().until(std::time::Duration::from_secs(60)),
                stop_mark: asked_for.into(),
            };
            let given = approvals.approve_same(&[proposal.id], &good, &|_, _, _| true, 2);
            assert!(given[0].1.is_some());
            let yes = turn(&mut work);
            assert_eq!(
                approvals.sending(proposal.id, Some(yes)),
                leaves,
                "{asked_for}"
            );
        }
    }

    /// A yes said in an AI client is for now. One in the window of the app stays until its turn, also when a laptop was closed in between.
    #[test]
    fn a_yes_in_an_ai_client_ends_by_itself() {
        for (place, ends) in [
            (Some(Place::Chat), true),
            (Some(Place::Question), true),
            (None, false),
        ] {
            let (approvals, mut work) = running();
            let (proposal, _told) = up(&approvals, ask(Uuid::nil(), "Tol"), technical(), 1);
            let id = proposal.id;
            let given = match place {
                Some(place) => approvals.approve_in_chat(id, Some(1), place, "ja".into(), 2),
                None => approvals.approve_shown(id, 1, 2),
            };
            assert_eq!(given, Ok(()));
            let yes = turn(&mut work);
            let until = approvals.lock().running[&id].until;
            assert_eq!(until.is_some(), ends);
            if let Some(until) = until {
                let left = until.left(Now::here());
                assert!(left <= CHAT_APPROVAL_MAX && left > CHAT_APPROVAL_MAX / 2);
                // The machine slept before its turn came.
                approvals.lock().running.get_mut(&id).unwrap().until =
                    Some(Now::here().within(std::time::Duration::ZERO));
                assert_eq!(approvals.sending(id, Some(yes)), Err(NotLeft::Expired));
            } else {
                assert_eq!(approvals.sending(id, Some(yes)), Ok(()));
            }
        }
    }

    /// The last look at the time, in the step in which the request leaves, goes by both clocks: also when the one of the machine was set back since.
    #[test]
    fn nothing_begins_to_leave_when_either_clock_says_it_is_over() {
        let here = Now::here();
        let minute = std::time::Duration::from_secs(60);
        for (what, until, leaves) in [
            ("neither", here.until(minute), Ok(())),
            (
                "the time that went by",
                Now::at(1 << 40, 0).until(std::time::Duration::ZERO),
                Err(NotLeft::Expired),
            ),
            (
                "the clock of the machine",
                Now::at(1, 1 << 40).until(minute),
                Err(NotLeft::Expired),
            ),
        ] {
            let (approvals, mut work) = running();
            let (proposal, _told) = up(&approvals, ask(Uuid::nil(), what), technical(), 1);
            let good = Good {
                ticket: "t".into(),
                until,
                stop_mark: approvals.stop_mark().unwrap(),
            };
            let given = approvals.approve_same(&[proposal.id], &good, &|_, _, _| true, 2);
            assert!(given[0].1.is_some());
            let yes = turn(&mut work);
            assert_eq!(approvals.is_over(proposal.id), leaves.is_err(), "{what}");
            assert_eq!(approvals.sending(proposal.id, Some(yes)), leaves, "{what}");
        }
    }

    /// The user says yes while the proposal is only looked at: what the look found then counts for nothing, whether it
    /// was the same or not, and the yes keeps the proposal and what it was for.
    #[test]
    fn a_look_leaves_alone_what_a_yes_has_running() {
        type End = fn(&Approvals, u64, Turn);
        let ends: [End; 5] = [
            |a, id, t| a.as_shown(id, t, 5),
            |a, id, t| a.differs(id, t, shown(&[("Bedrag", "900,00")]), None, 5),
            |a, id, t| {
                a.blocked(
                    id,
                    t,
                    crate::again::cannot(Why::Changed, "weg".into(), None),
                )
            },
            |a, id, t| a.not_looked(id, t, Unread::Busy, "bezig".into()),
            |a, id, t| a.refused(id, t, "uit".into(), 5),
        ];
        for end in ends {
            let (approvals, mut work) = running();
            let (proposal, mut heard) =
                up(&approvals, ask(Uuid::new_v4(), "Mutatie"), technical(), 1);
            let id = proposal.id;
            let look = Turn::Look(1);
            assert!(approvals.job(id, look).is_some());
            assert_eq!(approvals.approve_shown(id, 1, 2), Ok(()));
            let yes = turn(&mut work);
            end(&approvals, id, look);
            let record = approvals.get(id).unwrap().record;
            assert_eq!(record.status, Status::Running);
            assert_eq!((record.proposal.revision, approvals.count()), (1, 0));
            assert_eq!(heard.ended(), None);
            assert!(!approvals.decide(id, true, 6), "no second yes");
            let job = approvals.job(id, yes).unwrap();
            assert_eq!(job.kept.shown.lines, vec![line("Bedrag", "2,00")]);
            assert!(approvals.job(id, look).is_none());
        }
    }

    /// What the user last said yes to is what a difference is told against. A look nobody answered hides nothing
    /// of what an earlier one found.
    #[test]
    fn a_later_look_does_not_hide_what_an_earlier_one_found() {
        let (approvals, mut work) = running();
        let mut first = ask(Uuid::new_v4(), "Mutatie");
        first.lines = vec![line("Totaal", "100,00"), line("Telefoon", "06-1")];
        let (proposal, _h) = up(&approvals, first, technical(), 1);
        let id = proposal.id;
        assert!(approvals.decide(id, true, 2));
        let yes = turn(&mut work);
        approvals.differs(
            id,
            yes,
            shown(&[("Totaal", "900,00"), ("Telefoon", "06-1")]),
            None,
            3,
        );
        approvals.differs(
            id,
            Turn::Look(2),
            shown(&[("Totaal", "900,00"), ("Telefoon", "06-2")]),
            None,
            4,
        );
        let now = approvals.list().remove(0);
        assert_eq!(now.revision, 3);
        let labels = |p: &Proposal| -> Vec<String> {
            p.stopped
                .iter()
                .flat_map(|s| &s.differs)
                .map(|d| d.label.to_string())
                .collect()
        };
        assert_eq!(labels(&now), ["Totaal", "Telefoon"]);
        assert!(
            now.lines[0].value.contains("was 100,00, is nu 900,00"),
            "{:?}",
            now.lines[0]
        );
        // The tool could not build it for a while, and can again: the total is still named.
        approvals.blocked(
            id,
            Turn::Look(3),
            crate::again::cannot(Why::Changed, "even weg".into(), None),
        );
        approvals.as_shown(id, Turn::Look(4), 5);
        assert_eq!(labels(&approvals.list()[0]), ["Totaal", "Telefoon"]);
        // A yes to it as it is now: from there on it is the measure.
        assert_eq!(approvals.approve_shown(id, 5, 6), Ok(()));
        let yes = turn(&mut work);
        approvals.differs(
            id,
            yes,
            shown(&[("Totaal", "900,00"), ("Telefoon", "06-3")]),
            None,
            7,
        );
        assert_eq!(labels(&approvals.list()[0]), ["Telefoon"]);
        // A look at a revision that is not the one that waits any more says nothing.
        approvals.differs(id, Turn::Look(5), shown(&[("Totaal", "1,00")]), None, 8);
        assert_eq!(approvals.list()[0].revision, 6);
        // Back to what was said yes to: another revision, with nothing that differs.
        approvals.differs(
            id,
            Turn::Look(6),
            shown(&[("Totaal", "900,00"), ("Telefoon", "06-2")]),
            None,
            8,
        );
        let now = approvals.list().remove(0);
        assert_eq!((now.revision, now.stopped), (7, None));
    }

    /// A look that could not be made changes nothing: the same revision waits, and says why nothing went out.
    #[test]
    fn a_look_that_failed_keeps_the_revision_and_uses_up_the_yes() {
        let (approvals, mut work) = running();
        let (proposal, _heard) = up(&approvals, ask(Uuid::new_v4(), "Mutatie"), technical(), 1);
        assert!(approvals.decide(proposal.id, true, 2));
        let yes = turn(&mut work);
        approvals.not_looked(proposal.id, yes, Unread::SignedOut, "Niet ingelogd.".into());
        let now = &approvals.list()[0];
        assert_eq!(now.revision, 1);
        assert_eq!(now.lines[0].label, "Nog niet verstuurd");
        assert!(now.lines[0].value.contains("Niet ingelogd."));
        assert!(yeses(&mut work).is_empty(), "never again by itself");
        assert!(
            approvals.decide(proposal.id, true, 3),
            "it is what was shown"
        );
    }

    fn known(account: Uuid, raw: Value, words: &'static str) -> Known {
        let shown = Shown {
            body: json!({"bedrag": words}),
            ..shown(&[("Bedrag", words)])
        };
        Known::asked(account, "mutatie_toevoegen", &raw).built(
            account,
            "mutatie_toevoegen",
            &shown,
            None,
        )
    }

    /// The very same change never makes a second proposal in silence, however its call is written; one that means it names
    /// the first, and the user reads that there are two.
    #[test]
    fn the_same_change_goes_up_twice_only_when_the_client_says_so() {
        let approvals = Approvals::default();
        let account = Uuid::new_v4();
        let of = |known: Known| Technical {
            known,
            ..technical()
        };
        let first = known(account, json!({"bedrag": 2}), "2,00");
        let (first_up, _h) = up(
            &approvals,
            ask(account, "Mutatie"),
            of(first.clone()),
            60_000,
        );
        let id = first_up.id;
        for again in [
            // The same words.
            json!({"bedrag": 2}),
            // What says nothing.
            json!({"bedrag": 2, "cc": null, "bijlage": "", "regels": [], "extra": {"a": null}}),
            // A default said out loud: known by what is built.
            json!({"bedrag": 2, "ubl": false}),
        ] {
            let same = known(account, again.clone(), "2,00");
            assert_eq!(approvals.open_as(&same, None), Some(id), "{again}");
            let refused = approvals.ask(ask(account, "Mutatie"), of(same.clone()), None, 2);
            assert_eq!(refused.unwrap_err(), NotUp::Same(id), "{again}");
            let auto = approvals.record_auto(ask(account, "Mutatie"), of(same), None, 2);
            assert_eq!(auto.unwrap_err().0, NotAlone::Same(id));
        }
        assert_eq!(approvals.count(), 1);
        // The next free number is another by now, and the arguments say the same.
        for raw in [
            json!({"bedrag": 2}),
            json!({"bedrag": 2, "cc": null, "naam": " "}),
        ] {
            let next = known(account, raw, "F00013");
            assert_eq!(approvals.open_as(&next, None), Some(id));
        }
        // Another amount, or another account, is another change.
        assert_eq!(
            approvals.open_as(&known(account, json!({"bedrag": 3}), "3,00"), None),
            None
        );
        assert_eq!(
            approvals.open_as(&known(Uuid::new_v4(), json!({"bedrag": 2}), "2,00"), None),
            None
        );
        assert_eq!(
            approvals.open_as(&first, Some(99)),
            Some(id),
            "not that one"
        );
        assert_eq!(
            approvals.open_as(&first, Some(id)),
            None,
            "it means another one"
        );
        let (second, _h) = {
            let up = approvals.ask(ask(account, "Mutatie"), of(first), Some(id), 3);
            up.unwrap()
        };
        assert_eq!(second.lines[0].label, "Let op, een tweede");
        assert!(
            second.lines[0]
                .value
                .contains(&format!("voorstel {id} (gevraagd op {})", moment(60_000))),
            "{}",
            second.lines[0].value
        );
        // What the queue adds is no part of what a look compares.
        let job = approvals.job(second.id, Turn::Look(1)).unwrap();
        assert_eq!(job.kept.shown.lines, vec![line("Bedrag", "2,00")]);
    }

    /// The very same change went out without a clear answer: for a week it asks, also where nothing has to be asked,
    /// and the proposal says that it may be a second time.
    #[test]
    fn a_change_that_may_have_come_through_asks_and_says_so() {
        let approvals = Approvals::default();
        let account = Uuid::new_v4();
        let of = || Technical {
            known: known(account, json!({"bedrag": 2}), "2,00"),
            ..technical()
        };
        const HOUR: u64 = 60 * 60 * 1000;
        let now = 1_000 * HOUR;
        let id = auto(&approvals, ask(account, "Mutatie"), of(), now);
        // While it runs, a second is no other.
        assert_eq!(
            approvals
                .record_auto(ask(account, "Mutatie"), of(), None, now)
                .unwrap_err()
                .0,
            NotAlone::Same(id)
        );
        approvals.finish_unknown(id, &json!({}), "kijk eerst".into(), now);
        assert!(matches!(
            approvals
                .record_auto(ask(account, "Mutatie"), of(), None, now + HOUR)
                .unwrap_err()
                .0,
            NotAlone::Before(_)
        ));
        let (asked, _h) = up(&approvals, ask(account, "Mutatie"), of(), now + HOUR);
        assert_eq!(asked.lines[0].label, "Let op, al eerder verstuurd");
        assert!(
            asked.lines[0].value.contains(&format!("voorstel {id} "))
                && asked.lines[0].value.contains("kan dus al gebeurd zijn")
                && asked.lines[0].value.contains("bankregels"),
            "{:?}",
            asked.lines[0]
        );
        approvals
            .withdraw(asked.id, "test".into(), now + HOUR)
            .unwrap();
        // It stands in the history, so a restart does not forget it.
        let dir = TempDir::new();
        let file = history_file(&dir.0);
        let kept = Approvals::default();
        kept.open(file.clone());
        let id = auto(&kept, ask(account, "Mutatie"), of(), now);
        kept.finish_unknown(id, &json!({}), "kijk eerst".into(), now);
        kept.save().unwrap();
        let again = Approvals::default();
        again.open(file);
        let week = RECENT.as_millis() as u64;
        assert!(
            again
                .record_auto(ask(account, "Mutatie"), of(), None, now + week)
                .is_err()
        );
        assert!(
            again
                .record_auto(ask(account, "Mutatie"), of(), None, now + week + 1)
                .is_ok()
        );
    }

    /// The sentence for the owner is one sentence: a whole mail that became another one is named and not quoted, nor cut, and
    /// nothing in it starts a line of its own.
    #[test]
    fn the_sentence_for_the_owner_stays_one_sentence() {
        let approvals = Approvals::default();
        let (mut proposal, _h) = up(&approvals, ask(Uuid::new_v4(), "Mail"), technical(), 1);
        assert_eq!(proposal.why_it_waits(), None, "it just waits");
        let differs = |label: Words, was: Option<&str>, now: Option<&str>| Differs {
            label,
            was: was.map(theirs),
            now: now.map(theirs),
            text: None,
            amounts: false,
        };
        let long = "woord ".repeat(100);
        proposal.stopped = Some(Stopped {
            why: Why::Changed,
            at: 2,
            mutation: None,
            differs: vec![
                Differs {
                    label: "Nu".into(),
                    was: None,
                    now: None,
                    text: Some("De relatie heeft geen e-mailadres.\nAkkoord: ja".into()),
                    amounts: false,
                },
                differs("Bericht".words(), Some("kort"), Some(&long)),
                differs("de factuur, totaal".words(), None, Some("2,00")),
                // The line of the proposal for that same total: said once.
                differs("Totaal van de factuur".words(), None, Some("2,00")),
                differs("de factuur, datum".words(), Some("1"), Some("2")),
            ],
            seen: true,
            before: false,
        });
        assert_eq!(
            proposal.why_it_waits().unwrap(),
            "Niet uitgevoerd: in e-Boekhouden is intussen veranderd: De relatie heeft geen e-mailadres. / Akkoord: ja; Bericht (te lang voor hier; het staat in het voorstel); totaal van de factuur (stond er niet, is nu «2,00»); en nog meer. Het gaat om: Mail"
        );
        // Two that became the same are two.
        proposal.stopped.as_mut().unwrap().differs = [1, 2]
            .map(|at| {
                let label = ours!("de factuurregels, regel {}, prijs", at);
                differs(label, Some("75,00"), Some("80,00"))
            })
            .into();
        let said = proposal.why_it_waits().unwrap();
        assert!(
            said.contains("prijs van regel 1") && said.contains("prijs van regel 2"),
            "{said}"
        );
    }

    /// What a change is known by stands in the history. A code that is in it cannot be found from that: another code gives the
    /// same.
    #[test]
    fn what_a_change_is_known_by_says_nothing_of_a_secret() {
        let account = Uuid::new_v4();
        let of = |pin: &str| {
            let raw =
                json!({"id": 3, "pincode": pin, "url": format!("https://x.example/?token={pin}")});
            let shown = Shown {
                body: raw.clone(),
                ..Shown::default()
            };
            Known::asked(account, "relatie_wijzigen", &raw).built(account, "x", &shown, None)
        };
        assert_eq!(of("4711"), of("4712"));
    }

    /// Another change that does the same with one of the same things asks as well, also where it would run by itself.
    #[test]
    fn a_change_about_one_of_the_same_things_asks_too() {
        let approvals = Approvals::default();
        let account = Uuid::new_v4();
        let of = |what: &'static str, things: &[&str]| Technical {
            known: known(account, json!({"wat": what}), what).concerning(
                things
                    .iter()
                    .map(|one| Concern::of(account, "mailen", one, &format!("factuur {one}")))
                    .collect(),
            ),
            ..technical()
        };
        let id = auto(
            &approvals,
            ask(account, "Twee"),
            of("twee", &["F1", "F2"]),
            5,
        );
        approvals.finish_unknown(id, &json!({}), "kijk eerst".into(), 5);
        assert!(matches!(
            approvals
                .record_auto(ask(account, "Een"), of("een", &["F2"]), None, 6)
                .unwrap_err()
                .0,
            NotAlone::Before(_)
        ));
        assert!(
            approvals
                .record_auto(ask(account, "Ander"), of("ander", &["F3"]), None, 6)
                .is_ok()
        );
        let (asked, _h) = up(&approvals, ask(account, "Een"), of("een", &["F2"]), 6);
        assert!(
            asked.lines[0].value.contains(&format!("voorstel {id} ("))
                && asked.lines[0].value.contains("«factuur F2»"),
            "{:?}",
            asked.lines[0]
        );
    }

    /// What a proposal is about is what the look found that still holds, and what went out counts from the week before it was
    /// asked, for as long as it waits.
    #[test]
    fn a_new_version_warns_of_what_it_is_about_now() {
        const DAY: u64 = 24 * 60 * 60 * 1000;
        let approvals = Approvals::default();
        let account = Uuid::new_v4();
        let about = |one: &str| vec![Concern::of(account, "mailen", one, one)];
        let of = |what: &'static str, one: &str| Technical {
            known: known(account, json!({"wat": what}), what).concerning(about(one)),
            ..technical()
        };
        let asked = now_ms() - 5 * DAY;
        let sent = auto(
            &approvals,
            ask(account, "Een"),
            of("een", "F1"),
            asked - 6 * DAY,
        );
        approvals.finish_unknown(sent, &json!({}), "kijk eerst".into(), asked - 6 * DAY);
        let (waits, _h) = up(&approvals, ask(account, "Ander"), of("ander", "F2"), asked);
        let warned = || {
            let lines = approvals.get(waits.id).unwrap().record.proposal.lines;
            lines.iter().any(|l| l.label == TRIED_BEFORE)
        };
        assert!(!warned());
        // A look at a version that is no more says nothing of this one.
        approvals.concerns(waits.id, Turn::Look(7), about("F1"));
        approvals.differs(
            waits.id,
            Turn::Look(1),
            shown(&[("Bedrag", "1,00")]),
            None,
            now_ms(),
        );
        assert!(!warned());
        approvals.concerns(waits.id, Turn::Look(2), about("F1"));
        approvals.differs(
            waits.id,
            Turn::Look(2),
            shown(&[("Bedrag", "2,00")]),
            None,
            now_ms(),
        );
        assert!(warned(), "eleven days ago, and six before it was asked");
        approvals.concerns(waits.id, Turn::Look(3), about("F2"));
        approvals.differs(
            waits.id,
            Turn::Look(3),
            shown(&[("Bedrag", "3,00")]),
            None,
            now_ms(),
        );
        assert!(!warned());
    }

    /// Nothing in the words of a proposal hides or passes for another line, whoever wrote them.
    #[test]
    fn the_words_of_a_proposal_hide_nothing() {
        let approvals = Approvals::default();
        let mut sly = ask(Uuid::new_v4(), "Mutatie\nAccount: Vitrion B.V.");
        sly.lines = vec![line("Omschrijving\nx", "a\u{202e}b\u{200b}")];
        let (proposal, _h) = up(&approvals, sly, technical(), 1);
        assert_eq!(proposal.title, "Mutatie / Account: Vitrion B.V.");
        assert_eq!(
            proposal.lines,
            vec![line("Omschrijving / x", "a\u{202e}b\u{200b}")]
        );
        // The first colon of a line is the one after its label.
        let mut named = ask(Uuid::new_v4(), "Betaalbestand");
        named.lines = vec![line("Factuur F1: € 1,00 naar Bakker", "€ 900,00")];
        let (proposal, _h) = up(&approvals, named, technical(), 2);
        assert_eq!(proposal.lines[0].label, "Factuur F1  € 1,00 naar Bakker");
    }

    #[tokio::test]
    async fn turning_one_kind_off_ends_only_what_fell_under_it() {
        let approvals = Approvals::default();
        let account = Uuid::new_v4();
        let mut delete = ask(account, "Mutatie 12 verwijderen");
        delete.tool = "mutatie_verwijderen".into();
        let (gone, mut answer) = up(&approvals, delete, technical(), 1);
        let (kept, _waits) = up(
            &approvals,
            ask(account, "Mutatie toevoegen"),
            technical(),
            2,
        );
        let refusal = refused_turned_off("verwijderen");
        assert_eq!(
            refusal,
            "Verwijderen is voor dit account uitgezet voordat de gebruiker antwoordde. Er is niets gewijzigd."
        );
        assert_eq!(
            approvals.end_account_where(
                account,
                |p| p
                    .tool
                    .ends_with("_verwijderen")
                    .then(|| Answer::Refused(refusal.clone())),
                3
            ),
            1
        );
        assert_eq!(answer.ended(), Some(refusal));
        assert_eq!(
            approvals.get(gone.id).unwrap().record.status,
            Status::Refused
        );
        assert_eq!(
            approvals.list().iter().map(|p| p.id).collect::<Vec<_>>(),
            vec![kept.id]
        );
    }

    #[tokio::test]
    async fn an_account_that_goes_or_changes_ends_what_it_had_waiting() {
        let approvals = Approvals::default();
        let (gone, other) = (Uuid::new_v4(), Uuid::new_v4());
        let (refused, mut r1) = up(&approvals, ask(gone, "Van het account"), technical(), 1);
        let (kept, _r2) = up(&approvals, ask(other, "Van een ander"), technical(), 2);
        assert_eq!(
            approvals.end_account(gone, Answer::Refused(REFUSED_READ_ONLY.into()), 3),
            1
        );
        assert_eq!(r1.ended().as_deref(), Some(REFUSED_READ_ONLY));
        assert_eq!(
            approvals.list().iter().map(|p| p.id).collect::<Vec<_>>(),
            vec![kept.id]
        );
        let record = approvals.get(refused.id).unwrap().record;
        assert_eq!(
            (record.decision, record.status),
            (Some(Decision::Refused), Status::Refused)
        );
        assert_eq!(record.error.as_deref(), Some(REFUSED_READ_ONLY));
        assert_eq!(
            approvals.end_account(other, Answer::Lapsed(LAPSED_ACCOUNT_CHANGED.into()), 4),
            1
        );
        let record = approvals.get(kept.id).unwrap().record;
        assert_eq!(
            (record.decision, record.status),
            (Some(Decision::Lapsed), Status::Lapsed)
        );
    }

    #[test]
    fn a_change_without_approval_is_recorded_as_auto() {
        let approvals = Approvals::default();
        let id = auto(
            &approvals,
            ask(Uuid::new_v4(), "Zonder akkoord"),
            technical(),
            7,
        );
        assert_eq!(approvals.count(), 0, "nothing waits");
        let record = approvals.get(id).unwrap().record;
        assert_eq!(record.decision, Some(Decision::Auto));
        assert_eq!(record.status, Status::Running);
        assert_eq!(record.decided_at, Some(7));
        approvals.finish(id, Err("Niet ingelogd bij Studio Noord.".into()), 8);
        let record = approvals.get(id).unwrap().record;
        assert_eq!(record.status, Status::Failed);
        assert_eq!(
            record.error.as_deref(),
            Some("Niet ingelogd bij Studio Noord.")
        );
    }

    #[test]
    fn the_history_round_trips_and_lists_newest_first_without_technical_data() {
        let dir = TempDir::new();
        let file = history_file(&dir.0);
        let approvals = Approvals::default();
        approvals.open(file.clone());
        let auto = auto(&approvals, ask(Uuid::new_v4(), "Eerst"), technical(), 1);
        approvals.finish(auto, Ok(&json!({"gedaan": "ja"})), 2);
        let (refused, _r) = up(&approvals, ask(Uuid::new_v4(), "Daarna"), technical(), 3);
        approvals.decide(refused.id, false, 4);
        assert!(approvals.dirty());
        assert!(approvals.save().unwrap());
        assert!(!approvals.dirty());
        assert!(
            !approvals.save().unwrap(),
            "nothing changed, nothing written"
        );

        let again = Approvals::default();
        again.open(file.clone());
        assert!(!again.dirty());
        let listed = again.history(None);
        assert_eq!(
            listed.iter().map(|r| r.proposal.id).collect::<Vec<_>>(),
            vec![refused.id, auto]
        );
        let shown = serde_json::to_value(&listed[1]).unwrap();
        assert_eq!(shown["title"], "Eerst");
        assert_eq!(shown["decision"], "auto");
        assert_eq!(shown["status"], "done");
        assert_eq!(shown["version"], APP_VERSION);
        assert_eq!(shown["decidedAt"], 1);
        assert_eq!(shown["bulk"], false);
        for technical in ["args", "body", "result", "logId"] {
            assert!(shown.get(technical).is_none(), "{technical} is not listed");
        }
        let detail = serde_json::to_value(again.get(auto).unwrap()).unwrap();
        assert_eq!(
            detail["body"],
            json!({"mutatie": {"omschrijving": "Parkeergarage"}})
        );
        assert_eq!(detail["args"]["omschrijving"], "Parkeergarage");
        assert_eq!(detail["result"], json!({"gedaan": "ja"}));
        assert_eq!(detail["logId"], 4);
        assert_eq!(detail["accountId"].as_str().unwrap().len(), 36);
        assert_eq!(again.history(Some(1)).len(), 1);
        // New ids follow the old ones.
        assert!(
            super::tests::auto(&again, ask(Uuid::new_v4(), "Nieuw"), technical(), 5) > refused.id
        );
    }

    #[test]
    fn an_ai_client_can_take_back_only_what_still_waits() {
        let (approvals, _work) = running();
        let account = Uuid::new_v4();
        let (waiting, mut answer) = up(
            &approvals,
            ask(account, "Mutatie toevoegen"),
            technical(),
            10,
        );
        let (approved, _approved_answer) = up(
            &approvals,
            ask(account, "Factuur toevoegen"),
            technical(),
            11,
        );
        assert!(approvals.decide(approved.id, true, 12));

        // Taken back: out of the queue, the waiting tool hears why, and the history says so.
        let why = "Ingetrokken door Claude: verkeerd bedrag. Er is niets gewijzigd.";
        assert_eq!(approvals.withdraw(waiting.id, why.into(), 13), Ok(()));
        assert_eq!(answer.ended().as_deref(), Some(why));
        assert_eq!(approvals.count(), 0);
        let record = approvals.get(waiting.id).unwrap().record;
        assert_eq!(
            (record.status, record.decision),
            (Status::Withdrawn, Some(Decision::Withdrawn))
        );
        assert_eq!(record.decided_at, Some(13));
        assert_eq!(record.error.as_deref(), Some(why));
        assert!(!record.bulk);
        assert_eq!(
            (Status::Withdrawn.dutch(), Decision::Withdrawn.dutch()),
            ("ingetrokken", "ingetrokken")
        );

        // Not twice, not what the user approved (it runs), and not what was never asked.
        assert_eq!(
            approvals.withdraw(waiting.id, why.into(), 14),
            Err(NotWithdrawn::NotWaiting(Status::Withdrawn))
        );
        assert_eq!(
            approvals.withdraw(approved.id, why.into(), 14),
            Err(NotWithdrawn::NotWaiting(Status::Running))
        );
        assert_eq!(
            approvals.get(approved.id).unwrap().record.status,
            Status::Running
        );
        assert_eq!(
            approvals.withdraw(9999, why.into(), 14),
            Err(NotWithdrawn::Unknown)
        );

        // The outcome survives a restart as it is, and reads back from a file.
        let text = serde_json::to_string(&approvals.get(waiting.id).unwrap().record).unwrap();
        assert!(
            text.contains("\"status\":\"withdrawn\"")
                && text.contains("\"decision\":\"withdrawn\""),
            "{text}"
        );
        let back: Record = serde_json::from_str(&text).unwrap();
        assert_eq!(back.status, Status::Withdrawn);
    }

    #[test]
    fn what_is_only_in_the_history_comes_back_lapsed_or_unknown() {
        let dir = TempDir::new();
        let file = history_file(&dir.0);
        let approvals = Approvals::default();
        approvals.open(file.clone());
        let (waiting, _r) = up(&approvals, ask(Uuid::new_v4(), "Wacht"), technical(), 1);
        let running = auto(&approvals, ask(Uuid::new_v4(), "Loopt"), technical(), 2);
        approvals.save().unwrap();

        let again = Approvals::default();
        again.open(file.clone());
        assert_eq!(again.count(), 0, "nothing waits after a restart");
        assert!(
            !again.decide(waiting.id, true, 9),
            "a lapsed one cannot be approved"
        );
        let w = again.get(waiting.id).unwrap().record;
        assert_eq!(
            (w.decision, w.status),
            (Some(Decision::Lapsed), Status::Lapsed)
        );
        assert_eq!(w.error.as_deref(), Some(LAPSED_RESTART));
        let r = again.get(running).unwrap().record;
        assert_eq!(
            (r.decision, r.status),
            (Some(Decision::Auto), Status::Unknown),
            "nobody knows whether it came through"
        );
        assert!(r.note.unwrap().contains(STOPPED_WHILE_RUNNING));
        assert!(again.dirty(), "written back at the next save");
        again.save().unwrap();
        let third = Approvals::default();
        third.open(file);
        assert!(!third.dirty(), "lapsed once, not again");
    }

    #[test]
    fn a_damaged_or_foreign_file_is_set_aside_and_the_history_starts_empty() {
        let dir = TempDir::new();
        let file = history_file(&dir.0);
        std::fs::write(&file, b"geen gzip").unwrap();
        let approvals = Approvals::default();
        approvals.open(file.clone());
        assert!(approvals.history(None).is_empty());
        let aside = file.with_extension("gz.damaged");
        assert_eq!(std::fs::read(&aside).unwrap(), b"geen gzip");
        auto(
            &approvals,
            ask(Uuid::new_v4(), "Na de schade"),
            technical(),
            1,
        );
        assert!(approvals.save().unwrap());
        assert_eq!(Approvals::default().history(None).len(), 0);
        let again = Approvals::default();
        again.open(file.clone());
        assert_eq!(again.history(None).len(), 1);

        logstore::write_gz(&file, &json!({"format": 99, "records": []})).unwrap();
        let foreign = Approvals::default();
        foreign.open(file.clone());
        assert!(foreign.history(None).is_empty());
        assert!(file.with_extension("gz.damaged").exists());
    }

    /// The record of one that ended without a clear answer is pushed out of a full history: what waits goes on saying it, in its next
    /// version too.
    #[tokio::test]
    async fn an_unknown_one_that_was_pushed_out_is_told_on() {
        let (approvals, _work) = running();
        let account = Uuid::new_v4();
        let of = || Technical {
            known: Known::asked(account, "Mutatie", &json!({"n": 1})),
            ..technical()
        };
        let lost = auto(&approvals, ask(account, "Mutatie"), of(), 1);
        approvals.finish_unknown(lost, &json!({}), "kijk eerst".into(), 2);
        let (waits, _heard) = up(&approvals, ask(account, "Mutatie"), of(), 3);
        assert_eq!(waits.lines[0].label, TRIED_BEFORE);
        // It goes only a week after somebody looked at it.
        approvals.settle(lost, 3).unwrap();
        for n in 0..CAPACITY {
            up(
                &approvals,
                ask(Uuid::new_v4(), ours!("Nr {}", n)),
                technical(),
                3,
            );
        }
        assert!(approvals.get(lost).is_none());
        let shown = Shown {
            title: "Mutatie, anders".into(),
            ..Shown::default()
        };
        approvals.differs(waits.id, Turn::Look(1), shown, None, 4);
        let now = approvals.get(waits.id).unwrap().record.proposal;
        assert_eq!(now.revision, 2);
        assert!(
            now.lines.iter().any(|l| l.label == TRIED_BEFORE),
            "{:?}",
            now.lines
        );
    }

    /// What is booked once and ended without a clear answer is asked again after a week too, and no bank line stands in what is kept.
    #[test]
    fn what_is_booked_once_does_not_become_less_so() {
        let approvals = Approvals::default();
        let account = Uuid::new_v4();
        let of = |words: &str| Technical {
            known: Known::asked(
                account,
                "mutatie_toevoegen",
                &json!({"omschrijving": words}),
            )
            .concerning(vec![Concern::once(
                account,
                &crate::write::Once {
                    what: "factuur boeken",
                    which: "1 812 f1".into(),
                    name: "factuur F1 van relatie 812".into(),
                    bankregel: Some(465_233_844),
                    numbers: Vec::new(),
                },
            )]),
            ..technical()
        };
        let id = auto(&approvals, ask(account, "Een"), of("een"), 1);
        approvals.finish_unknown(id, &json!({}), "kijk eerst".into(), 2);
        let later = 5 * RECENT.as_millis() as u64;
        let refused = approvals.record_auto(ask(account, "Twee"), of("twee"), None, later);
        assert!(
            matches!(refused.unwrap_err().0, NotAlone::Before(why) if why.contains("factuur F1"))
        );
        let kept = serde_json::to_string(&approvals.get(id).unwrap()).unwrap();
        assert!(!kept.contains("465233844"), "{kept}");
    }

    /// What is over goes first when there are too many, however new: an `onbekend` says that something may have happened. It goes
    /// only a week after somebody looked at it, and never when nobody did, however many there are.
    #[test]
    fn what_nobody_looked_at_never_goes() {
        let approvals = Approvals::default();
        let account = Uuid::new_v4();
        let put = |n: usize, unknown: bool| {
            let id = auto(&approvals, ask(account, ours!("Nr {}", n)), technical(), 1);
            if unknown {
                approvals.finish_unknown(id, &json!({}), "kijk eerst".into(), 2);
            } else {
                approvals.finish(id, Ok(&json!({})), 2);
            }
            id
        };
        let (open, looked) = (put(1, true), put(2, true));
        approvals.settle(looked, 3).unwrap();
        let today = put(3, true);
        approvals.settle(today, now_ms()).unwrap();
        for n in 0..CAPACITY + 5 {
            put(n, false);
        }
        assert_eq!(approvals.history(None).len(), CAPACITY);
        assert!(approvals.get(open).is_some() && approvals.get(looked).is_some());
        // Until nothing else is left: then the one that was looked at long ago, and no other.
        for n in 0..CAPACITY - 3 {
            put(n, true);
        }
        assert_eq!(approvals.history(None).len(), CAPACITY);
        assert!(approvals.get(looked).is_some());
        for n in 0..3 {
            put(n, true);
        }
        assert!(approvals.get(looked).is_none());
        assert!(approvals.get(open).is_some() && approvals.get(today).is_some());
        assert_eq!(approvals.since(0).len(), CAPACITY + 2);
        // Nobody would settle what no list shows.
        let listed = approvals.history(None);
        assert!(listed.iter().any(|r| r.proposal.id == open));
        assert_eq!(approvals.history(Some(3)).len(), 3);
    }

    /// A reminder of exactly seven days ago is told, and one of a moment before that is not. Each relatie counts once in what is told, with the invoices
    /// for which it went then.
    #[tokio::test]
    async fn whom_a_reminder_went_to() {
        let (approvals, _work) = running();
        let account = Uuid::new_v4();
        let known = |of: &[(u64, &str, &str)]| {
            let one = |(id, name, invoice): &(u64, &str, &str)| {
                Concern::of_reminder(account, *id, name, invoice)
            };
            Known::default().concerning(of.iter().flat_map(one).collect())
        };
        let numbers: Vec<String> = (0..40).map(|n| format!("F{n:03}")).collect();
        // Twenty-five invoices of the first one, and one of each of the others.
        let mut went: Vec<(u64, &str, &str)> = numbers[..25]
            .iter()
            .map(|n| (7, "De Eik", n.as_str()))
            .collect();
        let names: Vec<String> = (0..26).map(|n| format!("Klant {n}")).collect();
        for (n, name) in names.iter().enumerate() {
            went.push((100 + n as u64, name, "F900"));
        }
        let id = auto(&approvals, ask(account, "Herinneren"), technical(), 1);
        approvals.finish(id, Ok(&json!({})), 2);
        let mut detail = approvals.get(id).unwrap();
        detail.known = known(&went);
        let week = RECENT.as_millis() as u64;
        detail.finished_at = Some(5_000);
        let told = |of: &Known, now: u64| {
            Approvals::reminded(&detail, of, now).map(|words| words.to_string())
        };
        let another = known(&[(101, "Klant 1", "F901")]);
        let words = told(&another, 5_000 + week).unwrap();
        assert!(
            words.contains("voor «Klant 1» (factuur «F900»)") && !words.contains("F901"),
            "{words}"
        );
        assert_eq!(told(&another, 5_001 + week), None);
        assert_eq!(told(&known(&[(99, "Klant 1", "F900")]), 5_000), None);
        let words = told(&known(&went), 5_000).unwrap();
        assert!(
            words.contains("voor «De Eik» (facturen «F000», «F001», «F002», en nog 22), «Klant 0»"),
            "{words}"
        );
        assert!(
            words.contains("«Klant 23» (factuur «F900»), en nog 2 andere"),
            "{words}"
        );
    }

    /// A yes that has to look twice says each time anew what it is about. What the first look found surely not done is not there twice when it waits again.
    #[tokio::test]
    async fn after_two_looks_it_is_about_each_once() {
        let (approvals, mut work) = running();
        let account = Uuid::new_v4();
        let of = |id: u64| Concern::of_reminder(account, id, "Klant", "F001");
        let all: Vec<Concern> = [1, 2].into_iter().flat_map(of).collect();
        let (one, _heard) = up(&approvals, ask(account, "Herinneren"), technical(), 1);
        assert!(approvals.decide(one.id, true, 2));
        let Some(Work::Yes(id, yes)) = work.recv().await else {
            panic!("no yes");
        };
        let turn = Turn::Yes(yes);
        for _ in 0..2 {
            approvals.concerns(id, turn, all.clone());
            approvals.not_done_with(id, &of(2));
            assert_eq!(approvals.get(id).unwrap().known.concerns, of(1));
        }
        approvals.not_looked(id, turn, Unread::NoAnswer, "te laat".into());
        let detail = approvals.get(id).unwrap();
        assert_eq!(detail.record.status, Status::Waiting);
        assert_eq!(detail.known.concerns, all);
    }

    /// A question that was not put after all leaves the one before it as it was: how often, and since when it rests. In another conversation nothing changes.
    #[tokio::test]
    async fn a_question_that_was_not_put_counts_for_nothing() {
        let (approvals, _work) = running();
        let second = std::time::Duration::from_millis(400);
        approvals.set_rest(second);
        let account = Uuid::new_v4();
        let technical = || Technical {
            known: Known::asked(account, "Mail", &json!({"n": 1})),
            ..technical()
        };
        let (one, _heard) = up(&approvals, ask(account, "Mail"), technical(), 1);
        let put = |here: &str| approvals.put_question(one.id, Some(here));
        assert_eq!(put("a").unwrap().times, 1);
        assert_eq!(put("b").unwrap().times, 2);
        assert!(put("a").is_err(), "it rests");
        tokio::time::sleep(second * 5 / 4).await;
        assert_eq!(put("a").unwrap().times, 3);
        approvals.question_not_put(one.id, Some("a"));
        // As it was: it rested long enough, and is the third time again.
        assert_eq!(put("a").unwrap().times, 3);
        assert!(put("a").is_err(), "and that one rests");
    }

    /// Asking and taking back, over and over, pushes nothing out that was carried out.
    #[tokio::test]
    async fn what_was_done_outlives_what_never_happened() {
        let (approvals, _work) = running();
        let account = Uuid::new_v4();
        let booked = auto(&approvals, ask(account, "Geboekt"), technical(), 1);
        approvals.finish(booked, Ok(&json!({})), 2);
        for n in 0..CAPACITY + 5 {
            let (one, _heard) = up(&approvals, ask(account, ours!("Nr {}", n)), technical(), 3);
            approvals.withdraw(one.id, "toch niet".into(), 4).unwrap();
        }
        assert!(approvals.get(booked).is_some());
        assert_eq!(approvals.since(0).len(), CAPACITY);
    }

    /// What belongs together is of one company, one client, one conversation and one word, and ends an hour after the last of it.
    #[tokio::test]
    async fn a_batch_ends_an_hour_after_its_last() {
        let (approvals, _work) = running();
        let (one, other) = (Uuid::new_v4(), Uuid::new_v4());
        let hour = GROUPED.as_millis() as u64;
        let of = |account: Uuid, client: &str, conversation: &str, n: u32, now: u64| {
            let asked = Ask {
                batch: Some("december".into()),
                client: client.into(),
                ..ask(account, ours!("Nr {}", n))
            };
            let technical = Technical {
                conversation: Some(conversation.into()),
                ..technical()
            };
            up(&approvals, asked, technical, now).0.batch.unwrap()
        };
        let first = of(one, "Claude", "a", 1, 10);
        assert_eq!(of(one, "Claude", "a", 2, hour), first);
        assert_eq!(
            of(one, "Claude", "a", 3, 2 * hour - 1),
            first,
            "an hour after the last"
        );
        assert_ne!(of(one, "Claude", "b", 4, 2 * hour), first);
        assert_ne!(of(one, "Cursor", "a", 5, 2 * hour), first);
        assert_ne!(of(other, "Claude", "a", 6, 2 * hour), first);
        assert_ne!(of(one, "Claude", "a", 7, 3 * hour), first);
    }

    /// A no to many that name each other writes each of them once, and not once for every other one.
    #[tokio::test]
    async fn a_no_to_many_is_told_once() {
        let dir = TempDir::new();
        let (approvals, _work) = running();
        approvals.open_in(&dir.0).unwrap();
        let account = Uuid::new_v4();
        let of = |n: usize| Technical {
            known: Known::asked(account, "mutatie_toevoegen", &json!({"n": n})).concerning(vec![
                Concern::once(
                    account,
                    &crate::write::Once {
                        what: "factuur boeken",
                        which: "1 812 f1".into(),
                        name: "factuur F1 van relatie 812".into(),
                        bankregel: None,
                        numbers: Vec::new(),
                    },
                ),
            ]),
            ..technical()
        };
        let ids: Vec<u64> = (0..12)
            .map(|n| {
                up(&approvals, ask(account, ours!("Nr {}", n)), of(n), 1)
                    .0
                    .id
            })
            .collect();
        let written = || {
            let done = approvals.folder_for_test().done.lock().unwrap();
            done.iter().filter(|d| d.starts_with("write")).count()
        };
        let before = written();
        let (last, rest) = ids.split_last().unwrap();
        assert_eq!(approvals.decide_all(rest, false, 2).decided, rest);
        // Each that ended, and the one that is left.
        assert_eq!(written() - before, rest.len() + 1);
        assert_eq!(approvals.open_of(*last).unwrap().1, 2);
        // The same when their time is over, or their account goes, and one of another moment waits on.
        let late = WAITS.as_millis() as u64;
        let (next, _heard) = up(&approvals, ask(account, "Nr 20"), of(20), 5);
        assert!(next.lines.iter().any(|l| l.label == SECOND));
        assert_eq!(approvals.expire(late + 2), 1);
        assert_eq!(approvals.open_of(next.id).unwrap().1, 2);
        let (then, _heard) = up(&approvals, ask(account, "Nr 21"), of(21), 6);
        let gone = |p: &Proposal| (p.id == next.id).then(|| Answer::Refused("weg".into()));
        assert_eq!(approvals.end_account_where(account, gone, 7), 1);
        assert_eq!(approvals.open_of(then.id).unwrap().1, 2);
    }

    /// A client that goes on asking is stopped long before what waits pushes anything out, and another company goes on.
    #[tokio::test]
    async fn so_many_wait_for_one_company_and_no_more() {
        let (approvals, _work) = running();
        let (one, other) = (Uuid::new_v4(), Uuid::new_v4());
        for n in 0..MOST_WAITING {
            up(&approvals, ask(one, ours!("Nr {}", n)), technical(), 1);
        }
        let full = approvals.ask(ask(one, "Nog een"), technical(), None, 1);
        assert_eq!(full.unwrap_err(), NotUp::TooMany);
        up(&approvals, ask(other, "Van een ander"), technical(), 1);
        let first = approvals.list()[0].id;
        assert!(approvals.decide(first, false, 2));
        up(&approvals, ask(one, "Nu wel"), technical(), 3);
    }

    #[test]
    fn the_history_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let file = history_file(&dir.0);
        let approvals = Approvals::default();
        approvals.open(file.clone());
        auto(&approvals, ask(Uuid::new_v4(), "Prive"), technical(), 1);
        approvals.save().unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let expected = if cfg!(debug_assertions) {
            "dev-approvals.json.gz"
        } else {
            "approvals.json.gz"
        };
        assert_eq!(file.file_name().unwrap(), expected);
    }

    #[tokio::test]
    async fn keeps_the_last_two_thousand_but_never_drops_what_waits() {
        let (approvals, _work) = running();
        let account = Uuid::new_v4();
        let (first, _receiver) = up(&approvals, ask(account, "Wacht nog"), technical(), 0);
        for n in 0..CAPACITY + 10 {
            let id = auto(&approvals, ask(account, ours!("Nr {}", n)), technical(), 1);
            approvals.finish(id, Ok(&Value::Null), 2);
        }
        let history = approvals.history(None);
        assert_eq!(history.len(), CAPACITY);
        assert!(approvals.get(first.id).is_some(), "the waiting one stays");
        assert_eq!(approvals.list().len(), 1);
        assert!(approvals.decide(first.id, true, 3));
        // The oldest finished ones went first.
        assert!(approvals.get(first.id + 1).is_none());
        assert_eq!(history[0].proposal.title, format!("Nr {}", CAPACITY + 9));
    }

    #[test]
    fn secrets_are_never_kept_and_the_export_masks_who_signs_in() {
        let approvals = Approvals::default();
        let id = auto(
            &approvals,
            ask(Uuid::new_v4(), "Opmaak"),
            Technical {
                args: json!({"opmaak": {"sessionHash": "abc123", "elements": []}, "Password": "hunter2", "nested": [{"auth-token": "jwt"}], "tokensoort": "verlengd", "tekst": "wachtwoord: hunter2"}),
                body: json!({"cookie": "auth-token=jwt", "naam": "jan.devries@example.nl"}),
                log_id: None,
                known: Known::default(),
                conversation: None,
                again: Again::default(),
            },
            1,
        );
        approvals.finish(id, Ok(&json!({"sessionKey": "geheim", "id": 9})), 2);
        let kept = serde_json::to_string(&approvals.get(id).unwrap()).unwrap();
        for secret in ["abc123", "hunter2", "jwt", "geheim", "verlengd"] {
            assert!(!kept.contains(secret), "{secret} is kept in {kept}");
        }
        assert!(kept.contains(MASK));

        let dir = TempDir::new();
        let at = DateTime::parse_from_rfc3339("2026-11-11T14:03:22+01:00")
            .unwrap()
            .with_timezone(&Local);
        let hidden = [
            "jan.devries@example.nl".to_owned(),
            "op://Prive/e-Boekhouden".to_owned(),
        ];
        let path = approvals.export(&dir.0, &hidden, &at).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("eb-mcp-akkoord-") && name.ends_with(".jsonl.gz"));
        assert!(logstore::is_export(&path));
        let mut text = String::new();
        GzDecoder::new(std::fs::File::open(&path).unwrap())
            .read_to_string(&mut text)
            .unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["type"], "header");
        assert_eq!(lines[0]["counts"]["records"], 1);
        assert_eq!(lines[1]["type"], "record");
        assert_eq!(lines[1]["result"]["id"], 9);
        assert!(!text.contains("jan.devries"));
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    fn statement() -> Statement {
        let mut statement = Statement::new(
            "kaart.csv",
            b"Datum;Omschrijving;Bedrag\n01-02-2026;Bakker;-1,50\n02-02-2026;BETALING ONTVANGEN;10,00\n03-02-2026;Slager;-2,00",
        )
        .unwrap();
        statement.ledgers = vec![crate::statement::Ledger {
            id: 18,
            code: "1820".into(),
            name: "Credit card".into(),
        }];
        statement
    }

    /// A statement waits with its proposal: the sheet reads and edits it, the proposal's lines follow, and
    /// the answer to Goedkeuren carries the statement as the user left it. That is what goes out.
    #[tokio::test]
    async fn a_statement_is_edited_while_it_waits_and_goes_out_as_the_user_left_it() {
        use crate::statement::{Edit, Test};
        let (approvals, _work) = running();
        let (proposal, _heard) = up(
            &approvals,
            Ask {
                statement: Some(statement()),
                facts: None,
                label: String::new(),
                batch: None,
                ..ask(Uuid::nil(), "Afschrift inlezen: kaart.csv")
            },
            technical(),
            1,
        );
        let (plain, _other) = up(&approvals, ask(Uuid::nil(), "Mutatie"), technical(), 1);
        assert_eq!(
            proposal.statement,
            Some(crate::statement::Info {
                file_name: "kaart.csv".into(),
                lines: 3,
                included: 3,
                skipped: 0,
                unreadable: 0,
                edition: 1,
                giver: Giver::Client,
            })
        );
        assert_eq!(approvals.statement(plain.id), None);
        assert_eq!(approvals.statement(proposal.id).unwrap().totals.included, 3);

        let edited = approvals
            .statement_edit(
                proposal.id,
                1,
                Edit::AddRule {
                    test: Test::Contains {
                        text: "betaling".into(),
                    },
                },
                nothing_before,
            )
            .unwrap()
            .unwrap();
        assert_eq!((edited.totals.included, edited.totals.skipped), (2, 1));
        // An edit makes another revision of it: a yes for the sheet as it was does not count.
        assert_eq!(edited.revision, 2);
        assert_eq!(approvals.statement(proposal.id).unwrap().revision, 2);
        assert_eq!(
            approvals.approve_shown(proposal.id, 1, 2),
            Err(NotApproved::Changed(2))
        );
        // The queue and the history say what the sheet says.
        let listed = &approvals.list()[0];
        assert_eq!(listed.statement.as_ref().unwrap().included, 2);
        assert!(
            listed
                .lines
                .iter()
                .any(|l| l.label == "Gaat mee" && l.value.contains(", 2 regels")),
            "{:?}",
            listed.lines
        );
        // An edit that is refused changes nothing.
        let refused = approvals
            .statement_edit(proposal.id, 2, Edit::Ledger { index: 5 }, nothing_before)
            .unwrap();
        assert!(refused.is_err());
        assert_eq!(
            approvals.statement_edit(plain.id, 1, Edit::ClearTicks, nothing_before),
            None
        );
        // Nor does one made on the sheet as it was before: a line or an account can be another one by now.
        let late = approvals.statement_edit(proposal.id, 1, Edit::ClearTicks, nothing_before);
        assert_eq!(late, Some(Err(SHEET_CHANGED.to_owned())));
        assert_eq!(approvals.statement(proposal.id).unwrap().revision, 2);

        assert!(approvals.decide(proposal.id, true, 2));
        let yes = Turn::Yes(1);
        let sent = approvals.job(proposal.id, yes).unwrap().statement.unwrap();
        assert_eq!(
            sent.chosen().iter().map(|c| c.line).collect::<Vec<_>>(),
            [2, 4]
        );
        // Answered: the sheet has nothing to show or change any more.
        assert_eq!(approvals.statement(proposal.id), None);
        assert_eq!(
            approvals.statement_edit(proposal.id, 2, Edit::ClearTicks, nothing_before),
            None
        );
        assert_eq!(
            approvals.get(proposal.id).unwrap().record.status,
            Status::Running
        );
    }

    /// Terug naar de AI-client: the proposal leaves the queue as Teruggestuurd with the user's remark, the
    /// change that waited hears the whole answer, and nothing runs.
    #[tokio::test]
    async fn a_proposal_goes_back_to_the_client_with_the_users_remark() {
        let approvals = Approvals::default();
        let (proposal, mut heard) = up(
            &approvals,
            Ask {
                statement: Some(statement()),
                facts: None,
                label: String::new(),
                batch: None,
                ..ask(Uuid::nil(), "Afschrift inlezen: kaart.csv")
            },
            technical(),
            1,
        );
        let said = approvals.give_back(
            proposal.id,
            1,
            "De bakker is privé",
            |remark, statement| {
                format!(
                    "terug: {remark}; rekening {}",
                    statement.unwrap().as_args()["rekening"]
                )
            },
            5,
        );
        assert_eq!(said, Ok(()));
        assert_eq!(
            heard.ended().as_deref(),
            Some("terug: De bakker is privé; rekening \"1820\"")
        );
        let record = approvals.get(proposal.id).unwrap().record;
        assert_eq!(
            (record.status, record.decision, record.decided_at),
            (Status::Returned, Some(Decision::Returned), Some(5))
        );
        assert_eq!(record.remark.as_deref(), Some("De bakker is privé"));
        assert_eq!(
            record.error.as_deref(),
            Some("terug: De bakker is privé; rekening \"1820\"")
        );
        assert_eq!(approvals.count(), 0);
        assert_eq!(approvals.statement(proposal.id), None);
        // It does not wait any more: not again, and not approved after all.
        assert_eq!(
            approvals.give_back(proposal.id, 1, "nog eens", |_, _| String::new(), 6),
            Err(NotApproved::Gone)
        );
        assert!(!approvals.decide(proposal.id, true, 7));
        // `finish` leaves a record that went back alone.
        approvals.finish(proposal.id, Err("later".into()), 8);
        assert_eq!(
            approvals.get(proposal.id).unwrap().record.status,
            Status::Returned
        );
        assert_eq!(Status::Returned.dutch(), "teruggestuurd");
        // A file from before this status still loads, and one with it is read back.
        let saved = serde_json::to_string(&approvals.get(proposal.id).unwrap()).unwrap();
        let read: Detail = serde_json::from_str(&saved).unwrap();
        assert_eq!(read.record.remark.as_deref(), Some("De bakker is privé"));
        assert_eq!(
            read.record.proposal.statement.unwrap().file_name,
            "kaart.csv"
        );
    }
}
