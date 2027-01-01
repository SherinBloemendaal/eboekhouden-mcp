//! What happens after a yes: the change is looked at anew, and goes out only when it is still what was shown.
//!
//! A proposal can wait for days, and e-Boekhouden goes on meanwhile: an invoice is edited, a bank line is
//! booked by somebody else, the next free number is taken. So a yes does not send what was built back then. The
//! runner here runs the tool of the proposal again from the arguments it was called with, through the same
//! router as a call of an AI client (`Redo` travels along in the call's context). The tool reads and builds as
//! it did the first time, up to `EbMcp::approve` (tools.rs), and there, in one place for every tool, what it built is
//! compared with what was shown (`differs`):
//!
//! - the same: `approve` lets it go on, and it sends its change. Unless something was done since, or may have been, of which the proposal says nothing
//!   (`Approvals::did_not_say`): then nothing goes out, and it goes on waiting as its next revision, that says it;
//! - something else: nothing goes out. The proposal goes on waiting as its next revision, with what differs;
//! - it could not look (nobody signed in, no answer, too busy): nothing goes out, and the proposal goes on
//!   waiting as it is. That yes is used up.
//!
//! A payment of an invoice that was a proposal itself is not looked at before that one is a booking: it waits again then as well.
//!
//! What a tool reads that is in neither its words nor its request, but decides what happens, it names itself
//! (`Run::also`): the invoice a mail takes along, the lines of what is deleted.
//!
//! One company at a time: the changes of one account run one after the other, in the order of their yeses, so
//! two invoices that would take the same number do not both find it free.
//!
//! The gap that stays is the one between the last read and the request itself: comparing, and the way to
//! e-Boekhouden. When its turn under the rate limit takes longer than `FRESH`, the change does not leave and
//! is looked at once more. e-Boekhouden's requests carry nothing that makes them refuse when something changed
//! in between, as far as this program knows them, so this gap cannot be closed from here.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rmcp::RoleServer;
use rmcp::service::Peer;
use serde_json::Value;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::approvals::{Booked, Differs, Job, Looked, Shown, Stopped, Turn, Why, Work};
use crate::ebapi::{TOO_LATE, Unread};
use crate::facts::Facts;
use crate::state::{AppEvent, AppState, now_ms};
use crate::statement::Statement;
use crate::tools::EbMcp;
use crate::words::{self, Said, Words, figures, theirs};

/// How long after its look a change may leave at the latest.
pub const FRESH: Duration = Duration::from_secs(10);

/// How much of a line of the proposal is told where it differs, in characters: the whole of it stands below it.
const VALUE_MAX: usize = 200;

/// One run of a tool for a proposal that is there already. It travels in the context of the call.
pub(crate) struct Redo {
    pub job: Job,
    /// The first request of the change was let go.
    pub sent: AtomicBool,
    pub report: Mutex<Option<Report>>,
}

/// How such a run ended.
#[derive(Debug)]
pub(crate) enum Report {
    /// It went out, or it needed nothing sent: how it ended is in the history already.
    Ended { error: bool, text: String },
    /// It is what was shown. Nothing was sent, since this was only a look, or since the proposal has something to say first.
    Same,
    /// It is something else now. With the statement this run made, for a proposal that has one.
    Differs(Box<Shown>, Option<Box<Statement>>),
    /// The tool cannot build it any more.
    Blocked(Stopped),
    /// EB MCP could not look, or could not send right after it. Nothing was sent.
    NotLooked(Unread, String),
    /// The account does not allow it any more. Nothing was sent.
    Refused(String),
}

impl Redo {
    /// The user said yes: when it is still what was shown, it goes out. Otherwise this run only looks.
    pub fn send(&self) -> bool {
        matches!(self.job.turn, Turn::Yes(_))
    }

    pub fn report(&self, report: Report) {
        *self.report.lock().unwrap_or_else(|e| e.into_inner()) = Some(report);
    }

    fn take(&self) -> Option<Report> {
        self.report.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// Starts what looks and sends after a yes, on the runtime of the caller. Once per state; again does nothing.
pub fn start(state: &Arc<AppState>) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let (yes, mut work) = mpsc::unbounded_channel::<Work>();
    if !state.approvals.run_with(yes) {
        return;
    }
    let state = Arc::downgrade(state);
    runtime.spawn(async move {
        let peer = nobody();
        let mut lanes: HashMap<Uuid, mpsc::UnboundedSender<Work>> = HashMap::new();
        while let Some(next) = work.recv().await {
            let Some(app) = state.upgrade() else { break };
            let Some((account, _)) = app.approvals.open_of(next.id()) else {
                continue;
            };
            let lane = lanes.entry(account).or_insert_with(|| {
                let (sender, receiver) = mpsc::unbounded_channel();
                tokio::spawn(lane(state.clone(), peer.clone(), receiver));
                sender
            });
            let _ = lane.send(next);
        }
    });
}

/// The work of one account, one after the other.
async fn lane(
    state: Weak<AppState>,
    peer: Peer<RoleServer>,
    mut work: mpsc::UnboundedReceiver<Work>,
) {
    while let Some(next) = work.recv().await {
        let Some(state) = state.upgrade() else { break };
        // Each with the turn it was given: a yes runs only while it is that yes that has the proposal running, and a
        // look says something only about the revision it looked at.
        match next {
            Work::Yes(id, yes) => {
                one(&state, &peer, id, Turn::Yes(yes), true).await;
            }
            Work::Look(look) => {
                let looked = match state.approvals.open_of(look.id) {
                    // Nobody waits for it any more, and before it began there is nothing to finish: what comes after it goes first.
                    _ if look.done.is_closed() => Looked::Done,
                    Some((_, revision)) => {
                        one(&state, &peer, look.id, Turn::Look(revision), look.sign_in).await
                    }
                    None => Looked::Done,
                };
                // It is over before whoever asked for it hears that, so he can ask for the next one.
                drop(look.going);
                let _ = look.done.send(looked);
            }
        }
        let _ = state.events.send(AppEvent::ApprovalsChanged);
        let _ = state.events.send(AppEvent::LogChanged);
    }
}

/// Runs the tool of one proposal again and brings what came of it to the queue. `sign_in`: whether it may sign in again for that.
async fn one(
    state: &Arc<AppState>,
    peer: &Peer<RoleServer>,
    id: u64,
    turn: Turn,
    sign_in: bool,
) -> Looked {
    let send = matches!(turn, Turn::Yes(_));
    if state.approvals.waits_for_its_invoice(id, turn) {
        log::info!("proposal {id} pays an invoice that is no booking; nothing was sent");
        return Looked::Not(Unread::InvoiceFirst);
    }
    // A second look only when the change could not leave right after the first.
    for last in [false, true] {
        // What decides has to be read within ten seconds, so not with a wait for the next minute in the middle of it.
        if send && let Some((account, _)) = state.approvals.open_of(id) {
            let calls = state.approvals.calls_of(id);
            state.room_for(account, calls).await;
        }
        let Some(job) = state.approvals.job(id, turn) else {
            return Looked::Done;
        };
        let log_id = job.log_id;
        if send && let Some(entry) = log_id {
            state.log.resume_mcp(entry);
            let _ = state.events.send(AppEvent::LogChanged);
        }
        let redo = Arc::new(Redo {
            job,
            sent: AtomicBool::new(false),
            report: Mutex::new(None),
        });
        let tools = EbMcp::new(state.clone());
        // In a task of its own: a tool that panics takes neither the queue nor the runner with it.
        let run = tokio::spawn({
            let (redo, peer) = (redo.clone(), peer.clone());
            async move {
                let run = tools.run_again(redo, peer);
                match sign_in {
                    true => run.await,
                    false => crate::state::without_signing_in(run).await,
                }
            }
        });
        let ran = run.await;
        let sent = redo.sent.load(Ordering::SeqCst);
        let approvals = &state.approvals;
        let mut looked = Looked::Done;
        match (redo.take(), ran) {
            (Some(Report::Ended { error, text }), _) => approvals.ended(id, error, text),
            (Some(Report::Same), _) => approvals.as_shown(id, turn, now_ms()),
            (Some(Report::Differs(shown, made)), _) => {
                log::info!("proposal {id} is not what was shown any more; nothing was sent");
                approvals.differs(id, turn, *shown, made.as_deref(), now_ms());
            }
            (Some(Report::Blocked(stopped)), _) => {
                log::info!("proposal {id} cannot be made any more; nothing was sent");
                approvals.blocked(id, turn, stopped);
            }
            (Some(Report::NotLooked(what, why)), _) => {
                if why == TOO_LATE && !last {
                    continue;
                }
                looked = Looked::Not(what);
                approvals.not_looked(id, turn, what, why);
            }
            (Some(Report::Refused(why)), _) => approvals.refused(id, turn, why, now_ms()),
            // It stopped halfway after its request was let go.
            (None, _) if sent => EbMcp::new(state.clone()).cut_off(id, log_id),
            (None, ran) => {
                log::error!("proposal {id}: the look at it did not end: {ran:?}");
                looked = Looked::Not(Unread::NoAnswer);
                approvals.not_looked(
                    id,
                    turn,
                    Unread::NoAnswer,
                    "het nakijken brak af door een fout in EB MCP".into(),
                );
            }
        }
        return looked;
    }
    Looked::Done
}

/// A look at a waiting proposal as it is now, before its question is put again. `false` when it does not wait.
pub(crate) async fn look(state: &AppState, id: u64) -> bool {
    match state.approvals.look(id) {
        Some(looked) => looked.await.is_ok(),
        None => false,
    }
}

/// The other side of a call nobody made: a run for a proposal has no AI client to talk to.
pub(crate) fn nobody() -> Peer<RoleServer> {
    struct Silent;
    impl rmcp::ServerHandler for Silent {}
    let (ours, _) = tokio::io::duplex(1);
    let (read, write) = tokio::io::split(ours);
    rmcp::service::serve_directly::<RoleServer, _, _, std::io::Error, _>(
        Silent,
        (read, write),
        None,
    )
    .peer()
    .clone()
}

/// One thing that differs, with was and now whole.
fn changed(label: &Words, was: Option<Words>, now: Option<Words>) -> Differs {
    Differs {
        label: label.clone(),
        was,
        now,
        text: None,
        amounts: false,
    }
}

/// A line of the proposal that is another: the part around the place where it differs, since all of it as it is now
/// stands in the proposal.
fn changed_line(label: &Words, was: &Words, now: &Words) -> Differs {
    // Only a piece of the line stands here, and a secret is known by the word before it, that can be left out of the piece.
    let secret = |line: &Words| crate::hidden::has(&Value::from(line.to_string()));
    if secret(was) || secret(now) {
        let text = ours!(
            "{} is veranderd. Er staat een wachtwoord, token of code in, dus wat er anders is staat hier niet; hoe het nu is staat in het voorstel",
            label
        );
        return Differs {
            text: Some(text),
            ..changed(label, None, None)
        };
    }
    let (was, now) = words::around_the_difference(was, now, VALUE_MAX);
    changed(label, Some(was), Some(now))
}

/// What `now` is that `was` was not: nothing only when the two are the very same change.
pub(crate) fn differs(was: &Shown, now: &Shown) -> Vec<Differs> {
    let mut found = Vec::new();
    if was.title != now.title {
        let (was, now) = (was.title.clone(), now.title.clone());
        found.push(changed(&"Wijziging".words(), Some(was), Some(now)));
    }
    if was.danger != now.danger {
        let word = |danger| {
            if danger {
                "ingrijpend"
            } else {
                "boeken en wijzigen"
            }
        };
        found.push(changed(
            &"Soort".words(),
            Some(word(was.danger).words()),
            Some(word(now.danger).words()),
        ));
    }
    // Lines are paired by their label, and by their place among the lines with that label.
    fn numbered(lines: &[crate::approvals::Line]) -> Vec<((&Words, usize), &Words)> {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        lines
            .iter()
            .map(|l| {
                let nth = seen.entry(&l.label).or_default();
                *nth += 1;
                ((&l.label, *nth), &l.value)
            })
            .collect()
    }
    let (before, after) = (numbered(&was.lines), numbered(&now.lines));
    for (key, value) in &before {
        match after.iter().find(|(k, _)| k == key) {
            Some((_, new)) if new == value => {}
            Some((_, new)) => found.push(changed_line(key.0, value, new)),
            None => found.push(changed(key.0, Some((*value).clone()), None)),
        }
    }
    for (key, value) in &after {
        if !before.iter().any(|(k, _)| k == key) {
            found.push(changed(key.0, None, Some((*value).clone())));
        }
    }
    let mut names: Vec<&str> = was.also.iter().map(|(name, _)| name.as_str()).collect();
    for (name, _) in &now.also {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    for name in names {
        let of = |shown: &Shown| {
            shown
                .also
                .iter()
                .find(|(n, _)| n == name)
                .map_or(Value::Null, |(_, v)| v.clone())
        };
        let name = words::name_of(name);
        leaves(&name, &of(was), &of(now), &mut found);
    }
    // The request itself, when nothing above says what is different in it.
    if found.is_empty() {
        leaves(&"Het verzoek".words(), &was.body, &now.body, &mut found);
    }
    // The facts, which are made of the same: only what an app draws of them. One from before there were any has none to differ from. The
    // other way round there is no tool that gives fewer than it did, so what an app would draw then is of something else. A payment that
    // waits from before a version that calls it otherwise is still the same one.
    if found.is_empty()
        && let Some(was) = &was.facts
    {
        let value = |facts: &Facts| serde_json::to_value(facts).unwrap_or_default();
        let (was, now) = match &now.facts {
            Some(facts) => (
                crate::write::in_words_of_now(was, facts, &now.body),
                value(facts),
            ),
            None => (was.clone(), Value::Null),
        };
        leaves(&"De gegevens".words(), &value(&was), &now, &mut found);
    }
    // The order of the lines is all that is left.
    let but_the_facts = |shown: &Shown| Shown {
        facts: None,
        ..shown.clone()
    };
    if found.is_empty() && but_the_facts(was) != but_the_facts(now) {
        found.push(Differs {
            label: "Volgorde".into(),
            was: None,
            now: None,
            text: Some("de regels staan in een andere volgorde".into()),
            amounts: false,
        });
    }
    found
}

/// Every value in which two answers of e-Boekhouden differ, named by the way to it: "de factuur, regel 2, prijs".
fn leaves(name: &Words, was: &Value, now: &Value, found: &mut Vec<Differs>) {
    if was == now {
        return;
    }
    match (was, now) {
        (Value::Object(a), Value::Object(b)) => {
            for (key, value) in a {
                leaves(
                    &ours!("{}, {}", name, words::field(key)),
                    value,
                    b.get(key).unwrap_or(&Value::Null),
                    found,
                );
            }
            for (key, value) in b {
                if !a.contains_key(key) {
                    leaves(
                        &ours!("{}, {}", name, words::field(key)),
                        &Value::Null,
                        value,
                        found,
                    );
                }
            }
            // A field that is null on one side and not there on the other: something, and no value to show.
            if !found.iter().any(|d| d.label.starts_with(name.as_str())) {
                found.push(Differs {
                    label: name.clone(),
                    was: None,
                    now: None,
                    text: Some(ours!("{}: andere velden", name)),
                    amounts: false,
                });
            }
        }
        // Things with an id of their own are paired by it, so one that came or went does not make all after it differ.
        (Value::Array(a), Value::Array(b)) if by_id(a) && by_id(b) => {
            let before = found.len();
            for (at, one) in a.iter().enumerate() {
                let now = b.iter().find(|o| o["id"] == one["id"]);
                let label = ours!("{}, regel {}", name, at + 1);
                leaves(&label, one, now.unwrap_or(&Value::Null), found);
            }
            for (at, one) in b.iter().enumerate() {
                if !a.iter().any(|o| o["id"] == one["id"]) {
                    leaves(
                        &ours!("{}, regel {}", name, at + 1),
                        &Value::Null,
                        one,
                        found,
                    );
                }
            }
            // The same things in another order.
            if found.len() == before {
                found.push(Differs {
                    label: name.clone(),
                    was: None,
                    now: None,
                    text: Some(ours!("{}: een andere volgorde", name)),
                    amounts: false,
                });
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for at in 0..a.len().max(b.len()) {
                leaves(
                    &ours!("{}, regel {}", name, at + 1),
                    a.get(at).unwrap_or(&Value::Null),
                    b.get(at).unwrap_or(&Value::Null),
                    found,
                );
            }
        }
        _ => {
            // What is hidden in it is said to be another one, and never what stands for it (hidden.rs).
            let (seen, is) = (crate::hidden::plain(was), crate::hidden::plain(now));
            if seen == is {
                found.push(Differs {
                    label: name.clone(),
                    was: None,
                    now: None,
                    text: Some(ours!(
                        "{}: hierin staat iets dat EB MCP verbergt (een wachtwoord, token of code), en dat is veranderd of na een herstart van EB MCP niet meer te vergelijken",
                        name
                    )),
                    amounts: false,
                });
                return;
            }
            let field = name.rsplit(", ").next().unwrap_or(name);
            let word = |v: &Value| match v {
                Value::Null => None,
                Value::String(text) => Some(theirs(text)),
                // An amount, as the user writes it: 108,90. A quantity is none: 1,5.
                Value::Number(n) => Some(match crate::cents::of(v) {
                    Some(cents) if is_money(field) => crate::statement::euro(cents),
                    _ => figures(n.to_string().trim_end_matches(".0").replace('.', ",")),
                }),
                other => Some(theirs(other.to_string())),
            };
            let money = |v: &Value| {
                v.is_null() || (v.is_number() && is_money(field) && crate::cents::of(v).is_some())
            };
            found.push(Differs {
                amounts: money(&seen) && money(&is),
                ..changed(name, word(&seen), word(&is))
            });
        }
    }
}

/// Whether a field of e-Boekhouden with this name holds an amount: the sort of its number does not say it, since 121,00 comes as 121 and a
/// quantity as 1.5.
fn is_money(field: &str) -> bool {
    let field = field.to_lowercase();
    ["bedrag", "prijs", "totaal", "tarief", "openstaand"]
        .iter()
        .any(|name| field.contains(name))
}

/// Whether each thing in a list has an id, and no two the same.
fn by_id(list: &[Value]) -> bool {
    list.iter().enumerate().all(|(at, one)| {
        one.get("id")
            .is_some_and(|id| !id.is_null() && !list[..at].iter().any(|o| o.get("id") == Some(id)))
    })
}

/// The mutation in `rows` (a day's list of mutaties) that seems to be the booking of a bank line: the only one with its
/// amount that moves money the same way. With two of them, or none, or a list that does not say of what kind each is, there is
/// nothing to say.
pub(crate) fn booked(rows: &[Value], day: &str, amount: &Value) -> Option<Booked> {
    let cents = crate::cents::of(amount)?;
    let mut fits = rows.iter().filter(|row| {
        let money = row
            .get("soortValue")
            .and_then(Value::as_u64)
            .is_some_and(|soort| crate::write::moves_money(soort, cents > 0));
        money
            && row
                .get("bedrag")
                .and_then(crate::cents::of)
                .is_some_and(|c| c.unsigned_abs() == cents.unsigned_abs())
    });
    let (Some(row), None) = (fits.next(), fits.next()) else {
        return None;
    };
    Some(Booked {
        number: row.get("mutatieNr")?.as_u64()?,
        day: day.to_owned(),
        total: crate::cents::of(row.get("bedrag")?)?.to_string(),
    })
}

/// A stop because the tool cannot build it any more, with the tool's own words.
pub(crate) fn cannot(why: Why, said: String, mutation: Option<Booked>) -> Stopped {
    Stopped {
        why,
        at: now_ms(),
        mutation,
        differs: vec![Differs {
            label: "e-Boekhouden".into(),
            was: None,
            now: None,
            // The tool's own words, whole: they say what to do.
            text: Some(words::message(&said)),
            amounts: false,
        }],
        seen: false,
        before: false,
    }
}

#[cfg(test)]
mod tests;
