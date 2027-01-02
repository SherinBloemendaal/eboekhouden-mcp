//! The shapes Gideon gets, in its words: `docs/BOOKS.md` and `contract/books` of gideon-app. The only file here that knows them.
//!
//! One way, from what the queue has. A word or a name somebody else wrote is made readable as in the windows, so nothing in it hides.
//! Money is whole cents as text, a moment is RFC 3339 in UTC, and what is not known is null and never left out.

use serde_json::{Value, json};

use super::imports;
use crate::accounts::{Account, Kind, Level};
use crate::approvals::{
    Decision, Detail, Differs, Place, Put, Record, Status, Stopped, Whole, Why,
};
use crate::readable;
use crate::reqlog::FailedReads;
use crate::state::{AppState, ClientApproval, SignedIn, now_ms};
use crate::words::{Words, bare};

/// A moment in whole seconds.
pub fn moment(ms: u64) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

pub fn right(kind: Kind) -> &'static str {
    match kind {
        Kind::Change => "change",
        Kind::Delete => "remove",
        Kind::Send => "send",
        Kind::Heavy => "heavy",
    }
}

/// How far agents may go, in the word of the contract.
pub fn freedom(level: Level) -> &'static str {
    match level {
        Level::Off => "off",
        Level::Ask => "asks",
        Level::Auto => "self",
    }
}

/// One company, with its rights and its sign-in.
pub fn company(state: &AppState, account: &Account) -> Value {
    let (is, said) = match state.signed_in(account.id) {
        SignedIn::Yes => ("signed_in", None),
        SignedIn::Busy => ("busy", None),
        SignedIn::Expired => ("expired", None),
        SignedIn::Failed(said) => ("failed", Some(readable::one_line(&said))),
        SignedIn::No => ("signed_out", None),
    };
    let rights: serde_json::Map<String, Value> = Kind::ALL
        .iter()
        .map(|kind| {
            (
                right(*kind).to_owned(),
                json!(freedom(account.rights.level(*kind))),
            )
        })
        .collect();
    // Not while one is being tried: that can have its session already, and is not signed in yet.
    let holds = (is == "signed_in")
        .then(|| state.holds(account.id))
        .flatten();
    json!({
        "id": account.id,
        "name": readable::one_line(&account.label),
        "administration": account.administration.as_deref().map(readable::one_line),
        "sign_in": {
            "state": is,
            "since": state.signins.since(account.id).map(moment),
            "said": said.filter(|said| !said.is_empty()),
            "until": holds.and_then(|holds| holds.until).map(moment),
            "kept": holds.is_some_and(|holds| holds.kept),
            "used_at": holds.map(|holds| moment(holds.used_at)),
        },
        "rights": rights,
    })
}

fn state(status: Status) -> &'static str {
    match status {
        Status::Waiting => "waiting",
        Status::Running => "running",
        Status::Done => "done",
        Status::Failed => "failed",
        Status::Unknown => "unknown",
        Status::Refused => "refused",
        Status::Lapsed => "lapsed",
        Status::Withdrawn => "withdrawn",
        Status::Returned => "returned",
    }
}

/// How a yes can be given on this server now, to whatever takes one.
#[derive(Clone, Copy, Debug)]
pub struct Ways {
    client: ClientApproval,
    chat: bool,
    gideon: bool,
    /// The owner told it to stop.
    stopped: bool,
    now: u64,
}

impl Ways {
    pub fn of(state: &AppState) -> Self {
        Self {
            client: state.client_approval(),
            chat: state.chat_approval(),
            gideon: state.yeses().is_some_and(|yeses| yeses.on()),
            stopped: state.stop_mark().is_none(),
            now: now_ms(),
        }
    }

    /// Those that are open for something.
    pub fn all(self) -> Vec<&'static str> {
        Self::named(self.client != ClientApproval::Off, self.chat, self.gideon)
    }

    /// Those that are open for this one.
    fn for_one(self, whole: &Whole) -> Vec<&'static str> {
        let proposal = &whole.record.proposal;
        if whole.record.status != Status::Waiting || whole.before || self.stopped {
            return Vec::new();
        }
        let until = proposal.asked_at + crate::tools::CHAT_APPROVAL_MAX.as_millis() as u64;
        let in_time = self.now <= until && !whole.too_late_in_chat;
        // What the owner gave in Gideon gets his yes there, and by no program of an AI client.
        if proposal.is_of_the_owner() {
            return Self::named(false, false, self.gideon);
        }
        let chat = self.chat && !proposal.danger && !whole.by_question && in_time;
        // One that is too long for a question is not put as one (`question::too_long`). With the most that can stand above it, for how
        // often it will have been put by then is not known.
        let most = Put {
            times: u32::MAX,
            elsewhere: true,
            gideon: false,
            at: self.now,
        };
        let fits = || crate::question::parts(proposal, most, self.now).is_some();
        let client = self.client.covers(proposal.danger) && fits();
        Self::named(client, chat, self.gideon)
    }

    /// Whether nobody can say yes to this one that waits: it is too long for a question, and in Gideon none is taken, or nothing is `seen` there. Not while
    /// there is a stop, for that goes by.
    pub fn nobody(self, whole: &Whole, seen: bool) -> bool {
        let gideon = self.gideon && seen;
        let waits = whole.record.status == Status::Waiting && !whole.before && !self.stopped;
        let asks = self.client.covers(whole.record.proposal.danger);
        waits && asks && Self { gideon, ..self }.for_one(whole).is_empty()
    }

    /// Whether the AI client can put this one to the user, including after its card.
    pub fn by_client(self, whole: &Whole) -> bool {
        self.for_one(whole).contains(&"client")
    }

    fn named(client: bool, chat: bool, gideon: bool) -> Vec<&'static str> {
        let ways = [("client", client), ("chat", chat), ("gideon", gideon)];
        ways.iter()
            .filter(|(_, open)| *open)
            .map(|(way, _)| *way)
            .collect()
    }
}

/// A ledger with its number and its name.
pub fn ledger(one: &crate::facts::Ledger) -> Value {
    json!({"code": readable::one_line(&one.code), "name": readable::one_line(&one.name)})
}

/// One proposal, with everything there is of it.
pub fn proposal(state: &AppState, ways: &Ways, whole: &Whole) -> Value {
    let mut all = shown(whole);
    all["ways"] = json!(ways.for_one(whole));
    all["before"] = state.pasts.of(whole);
    let record = &whole.record;
    all["ended_at"] = json!(whole.ended_at.map(moment));
    all["said"] = json!(said(record));
    // As e-Boekhouden calls it, beside the name in EB MCP. Null before the first sign-in. It is not in what is shown and held against.
    let account = state.accounts.get(record.proposal.account_id);
    let administration = account.and_then(|account| account.administration);
    all["company"]["administration"] = json!(administration.as_deref().map(readable::one_line));
    all["settled_at"] = json!(record.settled_at.map(moment));
    all["mutation"] = json!(whole.mutation);
    all["by"] = json!(by(record));
    all["place"] = json!(record.place.map(place));
    // Of one without a place nobody answered, or nobody wrote down that somebody did: it is the end of it then.
    let answered = record.decided_at.filter(|_| record.place.is_some());
    all["answered_at"] = json!(answered.map(moment));
    all["remark"] = json!(record.remark);
    // A statement has a page of its own, with all its lines. They are not told every time somebody looks what waits.
    if let Some(info) = &record.proposal.statement {
        all["import"] = imports::told_short(info);
        if let Some(words) = all["words"].as_array_mut() {
            words.retain(|one| one["label"] != crate::statement::ALONG);
        }
    }
    all
}

/// The same without what is only so at this moment on this server.
pub fn shown(whole: &Whole) -> Value {
    let proposal = &whole.record.proposal;
    let kind = Kind::of(&proposal.tool, proposal.danger);
    let facts = whole.facts.as_ref();
    let title = readable::one_line(&proposal.title);
    let words = |lines: &[crate::approvals::Line]| -> Vec<Value> {
        let word = |l: &crate::approvals::Line| json!({"label": l.label, "value": l.value});
        lines.iter().map(word).collect()
    };
    let warnings: Vec<Value> = whole
        .minds
        .iter()
        .map(|one| {
            let proposals: Vec<String> = one.proposals.iter().map(u64::to_string).collect();
            json!({"kind": one.kind, "text": one.text, "proposals": proposals, "mutation": one.mutation})
        })
        .collect();
    let paper = whole.paper.as_ref().map(|paper| {
        json!({
            "name": paper.name, "bytes": paper.bytes, "content_type": paper.content_type, "sha256": paper.sha256
        })
    });
    json!({
        "id": proposal.id.to_string(),
        "version": proposal.revision,
        "shown": whole.word,
        "state": state(whole.record.status),
        "company": {"id": proposal.account_id, "name": readable::one_line(&proposal.account)},
        "right": right(kind),
        "about": known(facts.and_then(|f| f.about.as_ref())).unwrap_or_else(|| bare(&title)),
        "what": known(facts.and_then(|f| f.what.as_ref())).unwrap_or_else(|| title.clone()),
        "total": facts.and_then(|f| f.total),
        "client": readable::one_line(&proposal.client),
        "label": readable::one_line(&proposal.label),
        "made_at": moment(proposal.asked_at),
        "expires_at": proposal.expires_at.map(moment),
        "batch": proposal.batch,
        // What the words of a question say of it as well (question.rs).
        "for_good": kind != Kind::Change,
        "warnings": warnings,
        "words": words(&proposal.lines),
        "booking": facts.and_then(|f| f.booking.as_ref()).map(told),
        "mail": facts.and_then(|f| f.mail.as_ref()).map(told),
        "paper": paper,
        "stopped": proposal.stopped.as_ref().map(|stopped| self::stopped(stopped, whole.before)),
    })
}

/// Why it did not go, or where to look. That the owner said no himself needs no words.
pub(super) fn said(record: &Record) -> Option<String> {
    let said = match record.status {
        Status::Refused if record.place.is_some() => None,
        Status::Refused | Status::Failed | Status::Lapsed => record.error.as_ref(),
        Status::Done | Status::Unknown => record.note.as_ref(),
        _ => None,
    };
    said.map(|said| readable::one_line(said))
}

/// What a proposal is about, or what is done, when a tool says it. Else its title takes the place of both: in `about` without the signs, as every
/// name there. Gideon says a title once, and knows it by that: `what` without its signs is `about` then.
fn known(text: Option<&String>) -> Option<String> {
    let text = text.map(|text| readable::one_line(text));
    text.filter(|text| !text.is_empty())
}

/// Where the answer was given.
pub(super) fn place(place: Place) -> &'static str {
    match place {
        Place::Window => "window",
        Place::Question => "question",
        Place::Chat => "chat",
        Place::Gideon => "gideon",
    }
}

/// Who decided. Nobody's when EB MCP refused it by itself, and not known of what an older one wrote.
fn by(record: &Record) -> Option<&'static str> {
    match (record.decision, record.place) {
        (Some(Decision::Auto), _) => Some("nobody"),
        (Some(Decision::Withdrawn), _) => Some("agent"),
        (Some(Decision::Approved | Decision::Returned), _) => Some("owner"),
        (Some(Decision::Refused), Some(_)) => Some("owner"),
        _ => None,
    }
}

/// One change that ended, as a line of the history.
pub fn change(detail: &Detail) -> Value {
    let record = &detail.record;
    let proposal = &record.proposal;
    let facts = detail.facts.as_ref();
    let line = |text: &str| readable::one_line(text);
    let title = line(&proposal.title);
    let place = record.place.map(place);
    let mutation = (record.status == Status::Done).then(|| detail.mutation());
    json!({
        "id": proposal.id.to_string(),
        "batch": proposal.batch,
        "right": right(Kind::of(&proposal.tool, proposal.danger)),
        "company": {"id": proposal.account_id, "name": line(&proposal.account)},
        "outcome": state(record.status),
        "by": by(record),
        "place": place,
        "about": if record.forgotten { String::new() } else { known(facts.and_then(|f| f.about.as_ref())).unwrap_or_else(|| bare(&title)) },
        "what": known(facts.and_then(|f| f.what.as_ref())).unwrap_or_else(|| title.clone()),
        "total": facts.and_then(|f| f.total),
        "client": line(&proposal.client),
        "ended_at": moment(detail.ended_at()),
        "said": said(record),
        "mutation": mutation.flatten(),
        "settled_at": record.settled_at.map(moment),
        "forgotten": record.forgotten,
    })
}

/// Everything somebody can look for in a change that ended: what the line of the history shows, and its words.
pub fn holds(detail: &Detail, words: &[String]) -> bool {
    let proposal = &detail.record.proposal;
    let facts = detail.facts.as_ref();
    let mut text = vec![proposal.id.to_string(), proposal.title.to_string()];
    text.extend([&proposal.account, &proposal.client, &proposal.label].map(String::clone));
    text.extend(facts.and_then(|f| f.about.clone()));
    text.extend(facts.and_then(|f| f.what.clone()));
    text.extend(proposal.lines.iter().map(|l| l.value.to_string()));
    let text = readable::plain(&text.join("\n")).to_lowercase();
    words.iter().all(|word| text.contains(word))
}

/// Calls of agents that got no answer. `None` for a company that is not in the list any more.
pub fn failed(one: &FailedReads, accounts: &[Account]) -> Option<Value> {
    let account = accounts.iter().find(|a| a.label == one.account)?;
    Some(json!({
        "company": {"id": account.id, "name": readable::one_line(&account.label)},
        "count": one.count,
        "said": readable::one_line(&one.said),
        "last_at": moment(one.last_at),
        "sign_in": one.sign_in,
    }))
}

/// Facts have the shapes of the contract already, but for the numbers of a relatie and a bank line, that are text there.
pub fn told(facts: &impl serde::Serialize) -> Value {
    fn walk(value: Value) -> Value {
        match value {
            Value::Object(map) => map
                .into_iter()
                .map(|(name, value)| match value {
                    Value::Number(id) if name == "id" => (name, json!(id.to_string())),
                    value => (name, walk(value)),
                })
                .collect(),
            Value::Array(all) => all.into_iter().map(walk).collect(),
            Value::String(text) => json!(readable::shown(&text)),
            other => other,
        }
    }
    walk(serde_json::to_value(facts).unwrap_or_default())
}

fn stopped(stopped: &Stopped, before: bool) -> Value {
    let why = match (stopped.why, &stopped.mutation) {
        (Why::AlreadyBooked, Some(_)) => "already_booked",
        (Why::AlreadyBooked, None) => "gone",
        (Why::Changed, _) => "changed",
    };
    let mutation = stopped
        .mutation
        .as_ref()
        .map(|m| json!({"number": m.number, "day": m.day, "total": m.total}));
    json!({
        "why": why,
        "found_at": moment(stopped.at),
        "after_yes": stopped.seen,
        "shows": if before { "before" } else { "now" },
        "mutation": mutation,
        "differs": stopped.differs.iter().map(differs).collect::<Vec<_>>(),
    })
}

fn differs(one: &Differs) -> Value {
    // Both, or neither: half of it as cents would not be read right.
    let cents = |text: &Option<Words>| match text {
        Some(text) => cents(text).map(Some),
        None => Some(None),
    };
    let amounts = one.amounts.then(|| cents(&one.was).zip(cents(&one.now)));
    let text = |text: &Option<Words>| text.as_ref().map(|text| text.alone().to_owned());
    let (was, now, amounts) = match amounts.flatten() {
        Some((was, now)) => (json!(was), json!(now), true),
        None => (json!(text(&one.was)), json!(text(&one.now)), false),
    };
    json!({
        "field": field(&one.label),
        "label": called(&one.label),
        "was": was,
        "now": now,
        "amounts": amounts,
        "text": text(&one.text),
    })
}

/// "1.284,29", as this program writes an amount (`statement::euro`), as whole cents. `None` for anything it would not write.
fn cents(text: &str) -> Option<String> {
    let cents: i64 = text.replace(['.', ','], "").parse().ok()?;
    (crate::statement::euro(cents) == text).then(|| cents.to_string())
}

/// Which part of an invoice or a booking a difference is about: by the name of the line or of the field at e-Boekhouden, that this
/// program gives it itself, and never by what stands in it.
fn field(label: &str) -> &'static str {
    let numbered = |name: &str| {
        name.strip_prefix("Regel ")
            .is_some_and(|nth| !nth.is_empty() && nth.bytes().all(|b| b.is_ascii_digit()))
    };
    match label {
        "Aan" => "to",
        "Onderwerp" => "subject",
        "Bericht" => "text",
        "Btw" => "vat",
        "Totaal" | "Totaal van de factuur" => "total",
        "de factuur, totaal" | "de factuur, totaalIncl" => "total",
        "de factuur, totaalExcl" => "total_without_vat",
        "de factuur, totaalBtw" => "vat",
        line if numbered(line) || line.starts_with("de factuurregels, regel ") => "line",
        _ => "other",
    }
}

/// "de factuurregels, regel 2, prijsExcl" from the inside out: "PrijsExcl van regel 2 van de factuurregels".
fn called(label: &Words) -> String {
    let name = label.from_the_inside_out();
    let mut letters = name.chars();
    letters.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_is_read_back_only_as_it_was_written() {
        for cents_ in [0, 1, -1, 99, 100, 128_429, -178_429, 100_000_000] {
            let text = crate::statement::euro(cents_);
            assert_eq!(cents(&text), Some(cents_.to_string()), "{text}");
        }
        for other in [
            "", "121", "1284,29", "1.28,429", "12,3", "€ 1,00", "1,00 ", "--1,00",
        ] {
            assert_eq!(cents(other), None, "{other}");
        }
    }

    #[test]
    fn a_difference_says_what_it_is_about() {
        for (label, is) in [
            ("Regel 2", "line"),
            ("de factuurregels, regel 1, prijsExcl", "line"),
            ("de factuur, totaalIncl", "total"),
            ("Regel van iemand", "other"),
            ("Regel ", "other"),
            ("de factuur, kenmerk", "other"),
        ] {
            assert_eq!(field(label), is, "{label}");
        }
        assert_eq!(
            called(&"de factuurregels, regel 2, prijsExcl".into()),
            "PrijsExcl van regel 2 van de factuurregels"
        );
        let one = |was: &str, now: Option<&str>| Differs {
            label: "de factuur, totaal".into(),
            was: Some(crate::words::figures(was.to_owned())),
            now: now.map(|now| crate::words::figures(now.to_owned())),
            text: None,
            amounts: true,
        };
        let told = differs(&one("1.284,29", None));
        assert_eq!(
            (&told["was"], &told["now"], &told["amounts"]),
            (&json!("128429"), &Value::Null, &json!(true))
        );
        // One that is no amount after all: both as text.
        let told = differs(&one("1.284,29", Some("veel")));
        assert_eq!(
            (&told["was"], &told["amounts"]),
            (&json!("1.284,29"), &json!(false))
        );
    }

    #[test]
    fn a_moment_is_in_utc_and_whole_seconds() {
        assert_eq!(moment(1_766_493_060_999), "2025-12-23T12:31:00Z");
    }
}
