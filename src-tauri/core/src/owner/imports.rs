//! Reading a bank statement in, from a file the owner gives in Gideon or as an AI client proposes it: the calls and the shapes of
//! `contract/statement-import` in gideon-app.
//!
//! An import is a proposal like any other, and this adds no way to the books. What the owner gives goes by the tool `afschrift_inlezen`
//! up to where it waits (`EbMcp::run_for_owner`), and after his yes that tool runs again as for everything else. What is chosen is held by
//! the queue (`Approvals::statement_edit_shown`), so two screens and a phone see one.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use base64::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::api::{Answered, Id, Refused, answer, body, company_of, number, query, why_not_looked};
use super::shapes::{self, Ways, moment};
use crate::approvals::{AsShown, NotEdited, Status, Whole};
use crate::facts::Cents;
use crate::readable;
use crate::state::{AppEvent, AppState, now_ms};
use crate::statement::{
    By, Date, Edit, Giver, Guess, Info, Ledger, MAX_BYTES, Mapping, Out, Raw, Row, Rule, Sheet,
    Statement, Table, Test, amount, date, iso,
};
use crate::tools::{EbMcp, NotMade};

/// A file of 5 MB in base64, and what stands around it.
pub(super) const BODY: usize = 8 * 1024 * 1024;
/// How long that may take to come in.
pub(super) const COMES_IN: Duration = Duration::from_secs(60);

pub(super) fn has_a_file(path: &str) -> bool {
    matches!(path, "/api/v1/imports" | "/api/v1/imports/read")
}

/// How many lines of an import one answer has, and how many imports.
const LINES: usize = 100;
/// How many pages of lines of the bank are looked through at the most.
const MOST_PAGES: u32 = 50;
const IMPORTS: usize = 50;
/// How long what is searched for can be, in characters.
const SEARCH: usize = 200;
/// How long making one may take: it asks e-Boekhouden which accounts there are.
const MAKES: Duration = Duration::from_secs(40);

type Body = Result<Bytes, BytesRejection>;

/// The last look for the lines of one of which nobody knows what became.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    at: u64,
    there: usize,
    of: usize,
}

// What is given.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GivenFile {
    name: String,
    content: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Columns {
    day: usize,
    text: usize,
    amount: usize,
    start: usize,
}

impl Columns {
    fn mapping(self) -> Mapping {
        Mapping {
            date: self.day,
            description: self.text,
            amount: self.amount,
            start: self.start,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Make {
    company: String,
    ledger: String,
    columns: Columns,
    dedupe: bool,
    file: GivenFile,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum GivenTest {
    Until { day: String },
    From { day: String },
    Text { has: String },
    Column { column: usize, is: String },
    Amount { is: String },
    In,
    Out,
    Pair,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GivenRule {
    test: GivenTest,
    on: bool,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Ticks {
    Lines { on: Vec<usize>, off: Vec<usize> },
    None,
    ByRules,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    version: u64,
    shown: String,
    #[serde(default)]
    columns: Option<Columns>,
    #[serde(default)]
    ledger: Option<String>,
    #[serde(default)]
    dedupe: Option<bool>,
    #[serde(default)]
    rules: Option<Vec<GivenRule>>,
    #[serde(default)]
    ticks: Option<Ticks>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TryRules {
    version: u64,
    shown: String,
    rules: Vec<GivenRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shown {
    version: u64,
    shown: String,
}

/// A day in the one way the contract has it.
fn day(text: &str) -> Result<Date, Refused> {
    date(text)
        .filter(|day| iso(*day) == text)
        .ok_or_else(|| Refused::bad("Dat is geen datum."))
}

/// An amount in whole cents, as text and in the one way there is to write it.
fn cents(text: &str) -> Result<i64, Refused> {
    let read = text.parse::<i64>().ok();
    read.filter(|cents| cents.to_string() == text)
        .ok_or_else(|| Refused::bad("Dat is geen bedrag."))
}

fn test_of(given: GivenTest) -> Result<Test, Refused> {
    Ok(match given {
        GivenTest::Until { day: text } => Test::Until { date: day(&text)? },
        GivenTest::From { day: text } => Test::From { date: day(&text)? },
        GivenTest::Text { has } => Test::Contains {
            text: has.trim().to_owned(),
        },
        GivenTest::Column { column, is } => Test::Column {
            column,
            value: is.trim().to_owned(),
        },
        GivenTest::Amount { is } => Test::Amount { cents: cents(&is)? },
        GivenTest::In => Test::Incoming,
        GivenTest::Out => Test::Outgoing,
        GivenTest::Pair => Test::Cancelling,
    })
}

fn rules_of(given: Vec<GivenRule>) -> Result<Vec<(Test, bool)>, Refused> {
    let one = |one: GivenRule| Ok((test_of(one.test)?, one.on));
    given.into_iter().map(one).collect()
}

fn not_readable(reason: &'static str, message: impl Into<String>) -> Refused {
    Refused {
        reason: Some(reason),
        ..Refused::new(StatusCode::BAD_REQUEST, "not_readable", message)
    }
}

const NO_CSV: &str = "Dit bestand is geen CSV. Download het afschrift als CSV bij je bank of creditcardmaatschappij.";
const TOO_LARGE: &str =
    "Dit bestand is te groot. Meer dan 5 MB of 20.000 regels gaat niet in één keer.";
const NO_LINES: &str = "In de gekozen kolommen staat geen regel met een datum en een bedrag.";

/// The bytes of a file, and the table in it.
fn table_of(file: &GivenFile) -> Result<(Vec<u8>, Table), Refused> {
    if file.name.trim().is_empty() || file.name.chars().count() > 255 {
        return Err(Refused::bad("Dit bestand heeft geen bruikbare naam."));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&file.content)
        .map_err(|_| Refused::bad("Wat er in deze aanroep staat is niet wat hij neemt."))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(not_readable("too_large", TOO_LARGE));
    }
    if bytes.starts_with(b"%PDF") || bytes.starts_with(b"PK") || bytes.contains(&0) {
        return Err(not_readable("no_csv", NO_CSV));
    }
    let text = crate::statement::decode(&bytes);
    // As the reader has it, which counts only what has something on it.
    let table = Table::parse(&text).map_err(|_| match text.lines().count() {
        many if many > crate::statement::MAX_ROWS => not_readable("too_large", TOO_LARGE),
        _ => not_readable("no_csv", NO_CSV),
    })?;
    Ok((bytes, table))
}

// What is given back.

fn line(text: &str) -> String {
    readable::one_line(text)
}

fn ledger(one: &Ledger) -> Value {
    json!({"id": one.id.to_string(), "code": line(&one.code), "name": line(&one.name)})
}

/// As a spreadsheet calls a column: A, B, and AA after Z.
fn letter(mut column: usize) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push(b'A' + u8::try_from(column % 26).unwrap_or_default());
        match column / 26 {
            0 => break,
            more => column = more - 1,
        }
    }
    letters.reverse();
    String::from_utf8(letters).unwrap_or_default()
}

/// The columns of a file. `named`: its first line has their names.
fn columns(header: &[String], named: bool) -> Vec<Value> {
    let made_up = |at: usize| format!("Kolom {}", at + 1);
    let one = |(at, name): (usize, &String)| {
        let name = Some(name).filter(|name| named && **name != made_up(at));
        json!({"letter": letter(at), "name": name.map(|name| line(name))})
    };
    header.iter().enumerate().map(one).collect()
}

/// Lines of the file for beside its columns: five before where it starts, with the names of the columns among them, and ten from there.
fn sample(table: &Table, start: usize) -> Vec<Value> {
    let at = table.records.iter().position(|raw| raw.line >= start);
    let at = at.unwrap_or(table.records.len());
    let some = table.records.iter().skip(at.saturating_sub(5));
    some.take(at.min(5) + 10)
        .map(|raw| {
            let cells: Vec<String> = raw.cells.iter().map(|cell| line(cell)).collect();
            json!({"line": raw.line, "cells": cells})
        })
        .collect()
}

fn separator(table: &Table) -> &'static str {
    match table.delimiter {
        ';' => "semicolon",
        '\t' => "tab",
        _ => "comma",
    }
}

fn giver(giver: Giver) -> &'static str {
    match giver {
        Giver::Owner => "owner",
        Giver::Client => "agent",
    }
}

fn test(test: &Test) -> Value {
    match test {
        Test::Until { date } => json!({"kind": "until", "day": iso(*date)}),
        Test::From { date } => json!({"kind": "from", "day": iso(*date)}),
        Test::Contains { text } => json!({"kind": "text", "has": text}),
        Test::Column { column, value } => json!({"kind": "column", "column": column, "is": value}),
        Test::Amount { cents } => json!({"kind": "amount", "is": cents.to_string()}),
        Test::Incoming => json!({"kind": "in"}),
        Test::Outgoing => json!({"kind": "out"}),
        Test::Cancelling => json!({"kind": "pair"}),
    }
}

fn rule((rule, lines): &(Rule, usize)) -> Value {
    json!({
        "test": test(&rule.test),
        "on": rule.on,
        "by": giver(if rule.by == By::User { Giver::Owner } else { Giver::Client }),
        "why": rule.why.as_deref().map(line),
        "lines": lines,
    })
}

fn counts([all, chosen, left_out, unreadable]: [usize; 4]) -> Value {
    json!({"all": all, "chosen": chosen, "left_out": left_out, "unreadable": unreadable})
}

/// What a proposal says of it.
pub(super) fn told_short(info: &Info) -> Value {
    json!({
        "edition": info.edition.max(1),
        "from": giver(info.giver),
        "file_name": line(&info.file_name),
        "counts": counts([info.lines + info.unreadable, info.included, info.skipped, info.unreadable]),
    })
}

/// The statement of a proposal, as it waits or as it was: with the file while it is there.
struct Import {
    whole: Whole,
    sheet: Sheet,
    open: Option<Statement>,
    /// What came of it.
    result: Option<Value>,
}

fn no_import() -> Refused {
    Refused::new(
        StatusCode::NOT_FOUND,
        "no_proposal",
        "Dit afschrift is er niet (meer).",
    )
}

fn import_of(state: &AppState, id: u64) -> Result<Import, Refused> {
    let (whole, open, kept, result) = state.approvals.with_statement(id).ok_or_else(no_import)?;
    let sheet = match &open {
        Some(open) => open.sheet(),
        None => kept.ok_or_else(no_import)?,
    };
    Ok(Import {
        whole,
        sheet,
        open,
        result,
    })
}

impl Import {
    /// Whether it is still what was shown.
    fn is(&self, version: u64, shown: &str) -> bool {
        self.whole.record.proposal.revision == version && self.whole.word == shown
    }

    fn told(&self, state: &AppState) -> Value {
        let Self {
            whole,
            sheet,
            open,
            result,
        } = self;
        let record = &whole.record;
        let proposal = &record.proposal;
        let all = shapes::proposal(state, &Ways::of(state), whole);
        let waits = record.status == Status::Waiting;
        let card = sheet.card.as_ref().map(|(column, values)| {
            let values: Vec<String> = values.iter().map(|value| line(value)).collect();
            json!({"column": column, "values": values})
        });
        let sample = open.as_ref().filter(|_| waits);
        let sample = sample.map_or_else(Vec::new, sample_of);
        let found = state.found.lock().unwrap_or_else(|e| e.into_inner());
        let found = found.get(&proposal.id).filter(|_| record.to_settle());
        let found = found
            .map(|found| json!({"at": moment(found.at), "there": found.there, "of": found.of}));
        let account = sheet.account().map(ledger);
        json!({
            "id": all["id"],
            "version": all["version"],
            "shown": all["shown"],
            "edition": sheet.edition,
            "state": all["state"],
            "from": giver(sheet.giver),
            "client": (sheet.giver == Giver::Client).then(|| line(&proposal.client)),
            "company": {"id": all["company"]["id"], "name": all["company"]["name"]},
            "ledger": account,
            "ledgers": sheet.ledgers.iter().map(ledger).collect::<Vec<_>>(),
            "file": file(sheet),
            "columns": columns(&sheet.header, sheet.named),
            "chosen": {
                "day": sheet.mapping.date, "text": sheet.mapping.description, "amount": sheet.mapping.amount, "start": sheet.mapping.start
            },
            "sample": sample,
            "card": card,
            "dedupe": sheet.dedupe,
            "rules": sheet.rules.iter().map(rule).collect::<Vec<_>>(),
            "counts": counts(sheet.counts),
            "money_in": Cents(sheet.incoming),
            "money_out": Cents(sheet.outgoing),
            "first_day": sheet.first,
            "last_day": sheet.last,
            "warnings": all["warnings"],
            "ways": all["ways"],
            "made_at": all["made_at"],
            "expires_at": all["expires_at"],
            "ended_at": all["ended_at"],
            "place": record.place.map(shapes::place),
            "said": all["said"],
            "settled_at": all["settled_at"],
            "outcome": result.as_ref().and_then(outcome),
            "found": found,
        })
    }

    /// Its lines: all of a file that waits, and of one that ended those that went.
    fn lines(&self) -> Vec<Value> {
        let Some(open) = &self.open else {
            let one = |one: &crate::statement::SheetLine| {
                json!({
                    "line": one.line, "day": one.date, "text": readable::shown(&one.text), "amount": Cents(one.cents),
                    "card": one.card.as_deref().map(line), "is": "chosen", "why": null, "overruled": null, "before": one.before,
                })
            };
            return self.sheet.lines.iter().map(one).collect();
        };
        told_lines(open)
    }
}

fn sample_of(open: &Statement) -> Vec<Value> {
    sample(&open.table, open.mapping.start)
}

fn file(sheet: &Sheet) -> Value {
    json!({"name": line(&sheet.file_name), "bytes": sheet.bytes, "sha256": sheet.sha256})
}

/// Every line from the first that counts on, as the page shows it.
fn told_lines(open: &Statement) -> Vec<Value> {
    let card = open.card().map(|(column, _)| column);
    let rows = open.rows();
    let some = rows.iter().filter(|row| row.out != Some(Out::BeforeStart));
    some.map(|row| told_line(open, row, card)).collect()
}

fn told_line(open: &Statement, row: &Row, card: Option<usize>) -> Value {
    let (is, why) = match &row.out {
        None | Some(Out::BeforeStart) => ("chosen", Value::Null),
        Some(Out::User) => ("left_out", json!({"kind": "hand"})),
        Some(Out::Rule { rule }) => {
            let pairs = open.rules.get(*rule).map(|rule| &rule.test) == Some(&Test::Cancelling);
            let why = match row.pair.filter(|_| pairs) {
                Some(other) => json!({"kind": "pair", "rule": rule, "line": other}),
                None => json!({"kind": "rule", "rule": rule}),
            };
            ("left_out", why)
        }
        Some(Out::Unreadable { .. }) => {
            let kind = if row.date.is_none() {
                "no_day"
            } else {
                "no_amount"
            };
            ("unreadable", json!({"kind": kind}))
        }
    };
    let cell = card.and_then(|card| row.cells.get(card));
    json!({
        "line": row.line,
        "day": row.date,
        "text": readable::shown(&row.description),
        "amount": row.cents.map(Cents),
        "card": cell.map(|cell| line(cell.trim())),
        "is": is,
        "why": why,
        "overruled": row.overruled,
        "before": row.before,
    })
}

/// What the tool said came of it, in numbers. Nothing when it did not get that far.
fn outcome(result: &Value) -> Option<Value> {
    let data = &result["data"];
    let sent = data["regels_gestuurd"].as_u64()?;
    let count = |name: &str| data[name].as_u64();
    let booked = count("door_importregels_geboekt");
    Some(json!({
        "sent": sent,
        "read_in": count("ingelezen"),
        "double": count("dubbel_overgeslagen"),
        "maybe_double": count("mogelijk_dubbel"),
        "booked": booked,
        "open": count("onverwerkt"),
        "failed": match data.get("importregels_mislukt") {
            Some(failed) => failed.as_u64(),
            // It is only said when there are any.
            None => booked.map(|_| 0),
        },
    }))
}

/// What the owner signs, whole. It is made once more while the queue is held, so it asks the queue for nothing.
pub(super) fn signed(state: &AppState, whole: &Whole, mark: &str, open: &Statement) -> Value {
    let proposal = &whole.record.proposal;
    let sheet = open.sheet();
    let by_hand = open.rows();
    let by_hand = by_hand
        .iter()
        .filter(|row| row.out == Some(Out::User))
        .count();
    let [_, _, left_out, unreadable] = sheet.counts;
    let account = state.accounts.get(proposal.account_id);
    let administration = account.and_then(|account| account.administration);
    let warnings = whole.minds.iter();
    let warnings: Vec<Value> = warnings
        .map(|one| json!({"kind": one.kind, "text": one.text}))
        .collect();
    let lines = sheet.lines.iter().map(|one| {
        json!({"line": one.line, "day": one.date, "text": readable::shown(&one.text), "amount": Cents(one.cents)})
    });
    json!({
        "id": proposal.id.to_string(),
        "version": proposal.revision,
        "edition": sheet.edition,
        "from": giver(sheet.giver),
        "client": (sheet.giver == Giver::Client).then(|| line(&proposal.client)),
        "company": {
            "id": proposal.account_id,
            "name": line(&proposal.account),
            "administration": administration.as_deref().map(line),
        },
        "ledger": sheet.account().map(ledger),
        "file": file(&sheet),
        "dedupe": sheet.dedupe,
        "runs_rules": true,
        "for_good": true,
        "warnings": warnings,
        "lines": lines.collect::<Vec<_>>(),
        "money_in": Cents(sheet.incoming),
        "money_out": Cents(sheet.outgoing),
        "left_out": {"by_rules": left_out - by_hand, "by_hand": by_hand, "unreadable": unreadable},
        "mark": mark,
    })
}

// The calls.

fn changed(state: &AppState) {
    let _ = state.events.send(AppEvent::ApprovalsChanged);
}

fn told(state: &AppState, id: u64) -> Answered {
    Ok(json!({"import": import_of(state, id)?.told(state)}))
}

/// A refusal with the import as it is now.
fn with_import(state: &AppState, id: u64, refused: Refused) -> Refused {
    let import = import_of(state, id)
        .ok()
        .map(|import| Box::new(import.told(state)));
    Refused { import, ..refused }
}

fn already_there(state: &AppState, id: u64) -> Refused {
    let message = "Dit afschrift staat hier al klaar voor deze rekening, of het is niet zeker of het al is ingelezen.";
    with_import(
        state,
        id,
        Refused::new(StatusCode::CONFLICT, "already_there", message),
    )
}

fn doubles() -> Refused {
    Refused::new(
        StatusCode::CONFLICT,
        "doubles_stay_out",
        crate::approvals::DOUBLES,
    )
}

fn cannot_know() -> Refused {
    Refused {
        reason: Some("not_known"),
        ..Refused::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            crate::approvals::NOT_KNOWN,
        )
    }
}

/// What stands in a file. Nothing of it is kept.
pub(super) async fn read(
    State(state): State<Arc<AppState>>,
    RawQuery(given): RawQuery,
    bytes: Body,
) -> Response {
    let read = async {
        let [] = query(given.as_deref(), [])?;
        let file: GivenFile = body(bytes)?;
        let all = state.clone();
        let read = tokio::task::spawn_blocking(move || what_it_has(&all, &file)).await;
        read.unwrap_or_else(|_| Err(not_readable("no_csv", NO_CSV)))
    };
    answer(read.await)
}

fn what_it_has(state: &AppState, file: &GivenFile) -> Answered {
    let (bytes, table) = table_of(file)?;
    let guess = Guess::of(&table);
    // Any text with a comma in it has columns. Without a day and without an amount anywhere nothing can be read in of it, whatever is chosen.
    // Held against every line: a guess asks for most of a column, and a file can have a part without a day. A letter has no line with both.
    let has_both = |raw: &Raw| {
        let days: Vec<bool> = raw.cells.iter().map(|cell| date(cell).is_some()).collect();
        let mut others = raw.cells.iter().zip(&days).filter(|(_, is_day)| !**is_day);
        days.contains(&true) && others.any(|(cell, _)| amount(cell).is_some())
    };
    let has_any = || table.records.iter().any(has_both);
    if guess.date.is_none() && guess.amount.is_none() && !has_any() {
        return Err(not_readable("no_csv", NO_CSV));
    }
    let counted = table.records.iter().filter(|raw| raw.line >= guess.start);
    let days = guess.date.into_iter().flat_map(|column| {
        let cells = table.records.iter().filter(|raw| raw.line >= guess.start);
        cells.filter_map(move |raw| date(raw.cells.get(column)?))
    });
    let days: Vec<Date> = days.collect();
    let sha256 = crate::proposals::sha256(&bytes);
    let before: Vec<Value> = state
        .approvals
        .statements(Some(&sha256))
        .into_iter()
        .take(10)
        .filter_map(|(id, account, sheet)| {
            let whole = state.approvals.whole(id)?;
            let name = line(&whole.record.proposal.account);
            let all = shapes::shown(&whole);
            Some(json!({
                "id": all["id"],
                "company": {"id": account, "name": name},
                "ledger": sheet.account().map(ledger)?,
                "state": all["state"],
                "ended_at": whole.ended_at.map(moment),
            }))
        })
        .collect();
    Ok(json!({"read": {
        "file": {"name": line(&file.name), "bytes": bytes.len(), "sha256": sha256},
        "separator": separator(&table),
        "columns": columns(&table.header, table.header_line.is_some()),
        "guessed": {"day": guess.date, "text": guess.description, "amount": guess.amount},
        "start": guess.start,
        "lines": counted.count(),
        "first_day": days.iter().min().map(|day| iso(*day)),
        "last_day": days.iter().max().map(|day| iso(*day)),
        "sample": sample(&table, guess.start),
        "before": before,
    }}))
}

/// The accounts a statement can be read in on. It asks e-Boekhouden, and never signs in.
pub(super) async fn ledgers(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
) -> Response {
    let ledgers = async {
        let [] = query(given.as_deref(), [])?;
        let id = company_of(&state, id)?;
        let asked = asks(&state, id, "grootboekrekening/bankgiro", &[]).await?;
        let all = crate::tools::ledgers_of(&asked);
        Ok(json!({"ledgers": all.iter().map(ledger).collect::<Vec<_>>()}))
    };
    answer(ledgers.await)
}

/// A read at e-Boekhouden for the owner, that never signs in.
async fn asks(
    state: &Arc<AppState>,
    company: Uuid,
    path: &str,
    of: &[(String, String)],
) -> Result<Value, Refused> {
    use crate::ebapi::Unread;
    if state.signed_in(company) != crate::state::SignedIn::Yes {
        return Err(not_looked(Unread::SignedOut));
    }
    let call = state.api_get(company, path, of, None, "Gideon");
    let call = crate::state::without_signing_in(call);
    let call = tokio::time::timeout(state.look_wait(), call)
        .await
        .map_err(|_| not_looked(Unread::Busy))?;
    match (call.ok(), call.json) {
        (true, Some(json)) => Ok(json),
        _ if state.signed_in(company) != crate::state::SignedIn::Yes => {
            Err(not_looked(Unread::SignedOut))
        }
        _ => Err(not_looked(Unread::NoAnswer)),
    }
}

fn not_looked(why: crate::ebapi::Unread) -> Refused {
    let (reason, message) = why_not_looked(why);
    Refused {
        reason: Some(reason),
        ..Refused::new(StatusCode::CONFLICT, "not_looked", message)
    }
}

/// Puts a file up to be read in. It waits then.
pub(super) async fn make(
    State(state): State<Arc<AppState>>,
    RawQuery(given): RawQuery,
    bytes: Body,
) -> Response {
    let make = async {
        let [] = query(given.as_deref(), [])?;
        let Make {
            company,
            ledger,
            columns,
            dedupe,
            file,
        } = body(bytes)?;
        let company = company_of(&state, Ok(axum::extract::Path(company)))?;
        let asked = asks(&state, company, "grootboekrekening/bankgiro", &[]).await?;
        let all = crate::tools::ledgers_of(&asked);
        let to = all.iter().find(|one| one.id.to_string() == ledger);
        let to = to.ok_or_else(|| Refused::bad("Op die rekening kan geen afschrift."))?;
        // By its code the tool finds it, and two with one code would be a guess.
        if all
            .iter()
            .filter(|one| one.code.eq_ignore_ascii_case(&to.code))
            .count()
            > 1
        {
            return Err(Refused::bad("Er zijn twee rekeningen met die code."));
        }
        let (_, table) = table_of(&file)?;
        let chosen = columns.mapping();
        chosen.fits(&table).map_err(Refused::bad)?;
        // By number: a file can have two columns with one name.
        let args = json!({
            "naam": file.name,
            "inhoud_base64": file.content,
            "rekening": to.code,
            "kolomnummers": chosen,
            "ontdubbelen": dedupe,
        });
        let tools = EbMcp::new(state.clone());
        let made = async move {
            tools
                .run_for_owner(company, "afschrift_inlezen", args, crate::again::nobody())
                .await
        };
        // On a task of its own: a page that went away must not leave it halfway.
        let made = tokio::time::timeout(MAKES, tokio::spawn(made)).await;
        let made = made.map_err(|_| not_looked(crate::ebapi::Unread::Busy))?;
        let made =
            made.unwrap_or_else(|_| Err(NotMade::Cannot("Er ging iets mis in EB MCP.".into())));
        changed(&state);
        match made {
            Ok(id) => told(&state, id),
            Err(NotMade::SameFile(other)) => Err(already_there(&state, other)),
            Err(NotMade::NotLooked(why)) => Err(not_looked(why)),
            Err(NotMade::Doubles) => Err(doubles()),
            Err(NotMade::NotKnown) => Err(cannot_know()),
            Err(NotMade::NoLines) => Err(not_readable("no_lines", NO_LINES)),
            Err(NotMade::TooMany) => Err(Refused::new(
                StatusCode::CONFLICT,
                "too_many",
                "Voor dit bedrijf wacht er al te veel op akkoord. Handel daar eerst iets van af.",
            )),
            Err(NotMade::Cannot(why)) => Err(Refused::bad(line(&why))),
        }
    };
    answer(make.await)
}

/// What waits or runs, and what nobody knows the end of, the oldest first.
pub(super) async fn at_work(
    State(state): State<Arc<AppState>>,
    RawQuery(given): RawQuery,
) -> Response {
    let at_work = || {
        let [after] = query(given.as_deref(), ["after"])?;
        let after = after.map(|after| after.parse::<u64>());
        let after = after
            .transpose()
            .map_err(|_| Refused::bad("after is het nummer van een afschrift."))?;
        let (open, unsettled) = state.approvals.open_and_unsettled();
        let mut all: Vec<Whole> = open.into_iter().chain(unsettled).collect();
        all.sort_by_key(|one| one.record.proposal.id);
        let all = all
            .iter()
            .filter(|one| after.is_none_or(|after| one.record.proposal.id > after));
        let all = all.filter_map(|one| {
            let id = one.record.proposal.id;
            let import = import_of(&state, id).ok()?.told(&state);
            let name = |name: &str| import[name].clone();
            Some(json!({
                "id": name("id"), "edition": name("edition"), "state": name("state"), "from": name("from"), "company": name("company"),
                "ledger": name("ledger"), "file_name": import["file"]["name"], "counts": name("counts"), "made_at": name("made_at"),
            }))
        });
        let some: Vec<Value> = all.take(IMPORTS + 1).collect();
        let next = (some.len() > IMPORTS).then(|| some[IMPORTS - 1]["id"].clone());
        let some: Vec<Value> = some.into_iter().take(IMPORTS).collect();
        Ok(json!({"imports": some, "next": next}))
    };
    answer(at_work())
}

pub(super) async fn one(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
) -> Response {
    let one = || {
        let [] = query(given.as_deref(), [])?;
        let id = number(id)?;
        import_of(&state, id)?;
        // When it cannot be looked up what was read in, it is shown all the same. Nothing of it can be asked then.
        let _ = state.know_again(id);
        told(&state, id)
    };
    answer(one())
}

/// The lines of the version that was shown.
pub(super) async fn lines(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
) -> Response {
    let lines = || {
        let names = ["version", "shown", "which", "search", "after"];
        let [version, shown, which, search, after] = query(given.as_deref(), names)?;
        let id = number(id)?;
        let import = import_of(&state, id)?;
        let seen = version
            .and_then(|version| version.parse::<u64>().ok())
            .zip(shown);
        let (version, shown) = seen.ok_or_else(|| {
            Refused::bad("Deze aanroep noemt version en shown van wat er getoond is.")
        })?;
        if !import.is(version, &shown) {
            return Err(is_another(&state, id));
        }
        let which = which.as_deref().unwrap_or("all");
        if !["all", "chosen", "left_out", "unreadable"].contains(&which) {
            return Err(Refused::bad(
                "which is all, chosen, left_out of unreadable.",
            ));
        }
        let after = after.map_or(Ok(0), |after| after.parse::<u64>());
        let after = after.map_err(|_| Refused::bad("after is een regel uit het bestand."))?;
        let search = search.unwrap_or_default();
        if search.chars().count() > SEARCH {
            return Err(Refused::bad(format!(
                "search is hoogstens {SEARCH} tekens."
            )));
        }
        let words = search.to_lowercase();
        let words: Vec<&str> = words.split_whitespace().collect();
        let mut all = import.lines();
        all.retain(|one| {
            let text = one["text"].as_str().unwrap_or_default().to_lowercase();
            (which == "all" || one["is"] == which) && words.iter().all(|word| text.contains(word))
        });
        let of = all.len();
        all.retain(|one| one["line"].as_u64().is_some_and(|line| line > after));
        let next = (all.len() > LINES).then(|| all[LINES - 1]["line"].clone());
        all.truncate(LINES);
        Ok(json!({"lines": all, "next": next, "of": of}))
    };
    answer(lines())
}

fn is_another(state: &AppState, id: u64) -> Refused {
    let message = "Het afschrift is intussen gewijzigd. Bekijk de nieuwe versie.";
    with_import(
        state,
        id,
        Refused::new(StatusCode::CONFLICT, "changed", message),
    )
}

/// Why a call did nothing to an import, with how it is now.
fn not_done(state: &AppState, id: u64, why: crate::approvals::NotAnswered) -> Refused {
    match why {
        crate::approvals::NotAnswered::Changed => is_another(state, id),
        why => with_import(state, id, Refused::of(why, state, id)),
    }
}

pub(super) async fn change(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
    bytes: Body,
) -> Response {
    let change = || {
        let [] = query(given.as_deref(), [])?;
        let id = number(id)?;
        let Change {
            version,
            shown,
            columns,
            ledger,
            dedupe,
            rules,
            ticks,
        } = body(bytes)?;
        let import = import_of(&state, id)?;
        let mut edits = Vec::new();
        if let Some(columns) = columns {
            let mapping = columns.mapping();
            edits.push(Edit::Mapping { mapping });
        }
        // First the double lines, or an account where they were read in before could not be chosen together with leaving them out.
        edits.extend(dedupe.map(|on| Edit::Dedupe { on }));
        if let Some(ledger) = ledger {
            let all = &import.sheet.ledgers;
            let index = all.iter().position(|one| one.id.to_string() == ledger);
            let index =
                index.ok_or_else(|| Refused::bad("Die rekening staat niet in de lijst."))?;
            edits.push(Edit::Ledger { index });
        }
        if let Some(rules) = rules {
            let rules = rules_of(rules)?;
            edits.push(Edit::Rules { rules });
        }
        match ticks {
            Some(Ticks::ByRules) => edits.push(Edit::ClearTicks),
            Some(Ticks::None) => edits.push(Edit::TickNone),
            Some(Ticks::Lines { on, off }) => {
                if on.iter().any(|line| off.contains(line)) {
                    return Err(Refused::bad("Een regel gaat mee of niet, en niet allebei."));
                }
                for (lines, included) in [(on, true), (off, false)] {
                    edits.push(Edit::Tick { lines, included });
                }
            }
            None => {}
        }
        if edits.is_empty() {
            return Err(Refused::bad("Er is niets gewijzigd."));
        }
        let seen = AsShown {
            revision: version,
            word: &shown,
        };
        let known =
            |statement: &_, went: crate::approvals::Went<'_>| state.read_before(statement, went);
        let edited = state.approvals.statement_edit_shown(id, seen, edits, known);
        edited.map_err(|why| match why {
            NotEdited::Not(why) => not_done(&state, id, why),
            NotEdited::Cannot(why) => Refused::bad(why),
            NotEdited::SameFile(other) => already_there(&state, other),
            NotEdited::Doubles => doubles(),
            NotEdited::NotKnown(_) => cannot_know(),
        })?;
        changed(&state);
        told(&state, id)
    };
    answer(change())
}

/// What these rules would leave out.
pub(super) async fn try_rules(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
    bytes: Body,
) -> Response {
    let tried = || {
        let [] = query(given.as_deref(), [])?;
        let id = number(id)?;
        let TryRules {
            version,
            shown,
            rules,
        } = body(bytes)?;
        let import = import_of(&state, id)?;
        if !import.is(version, &shown) {
            return Err(is_another(&state, id));
        }
        let open = import
            .open
            .ok_or_else(|| not_done(&state, id, crate::approvals::NotAnswered::Ended))?;
        let with = open.with_rules(rules_of(rules)?).map_err(Refused::bad)?;
        let mut out = told_lines(&with);
        out.retain(|one| one["is"] == "left_out");
        let left_out = out.len();
        out.truncate(5);
        Ok(json!({"left_out": left_out, "first": out}))
    };
    answer(tried())
}

/// Whether a yes can be given to an import as it was shown. From then on a change makes another edition of it.
pub(super) fn can_be_asked(
    state: &Arc<AppState>,
    id: u64,
    seen: AsShown<'_>,
) -> Result<(), Refused> {
    let import = import_of(state, id)?;
    // First this: what was read in meanwhile makes it another version.
    state.know_again(id).map_err(|_| cannot_know())?;
    if import.sheet.lines.is_empty() && import.whole.record.status == Status::Waiting {
        return Err(Refused::new(
            StatusCode::CONFLICT,
            "nothing_chosen",
            "Vink minstens één regel aan om je iPhone om akkoord te vragen.",
        ));
    }
    if let Some(other) = state.approvals.in_the_way(id) {
        return Err(already_there(state, other));
    }
    let given = state.approvals.give_out(id, seen);
    given.map_err(|why| not_done(state, id, why))
}

/// Gideon is about to ask the phone for a yes.
pub(super) async fn hand_out(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
    bytes: Body,
) -> Response {
    let hand_out = || {
        let [] = query(given.as_deref(), [])?;
        let id = number(id)?;
        let Shown { version, shown } = body(bytes)?;
        let seen = AsShown {
            revision: version,
            word: &shown,
        };
        can_be_asked(&state, id, seen)?;
        let import = import_of(&state, id)?;
        // It can have been changed since. Then the phone is not asked for what nobody looked at.
        if !import.is(version, &shown) {
            return Err(is_another(&state, id));
        }
        // What does not fit in a statement gets none, and that is said before the phone is asked.
        let fits = import.open.as_ref().is_some_and(|open| {
            let all = signed(&state, &import.whole, &"0".repeat(64), open);
            all.to_string().len() + 1024 <= crate::yes::MOST
        });
        if !fits {
            return Err(Refused {
                reason: Some("too_large"),
                ..Refused::new(
                    StatusCode::FORBIDDEN,
                    "not_allowed",
                    "Dit zijn te veel regels voor één akkoord. Kies er minder, en lees de rest daarna in.",
                )
            });
        }
        Ok(json!({"import": import.told(&state)}))
    };
    answer(hand_out())
}

/// Looks whether the lines of one of which nobody knows what became stand at the lines of the bank. It stays what it is: when they do not stand
/// there a rule can have booked them.
pub(super) async fn look(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
) -> Response {
    let look = async {
        let [] = query(given.as_deref(), [])?;
        let id = number(id)?;
        let import = import_of(&state, id)?;
        if !import.whole.record.to_settle() {
            return Err(not_done(&state, id, crate::approvals::NotAnswered::Ended));
        }
        let company = import.whole.record.proposal.account_id;
        let account = import.sheet.account().map_or(0, |one| one.id);
        let mut left: HashMap<u64, usize> = HashMap::new();
        let mut anywhere: HashMap<u64, usize> = HashMap::new();
        let mut unread = 0;
        const PAGE: u64 = 2000;
        let mut offset = 0;
        for nth in 1.. {
            let of = [("offset", offset), ("limit", PAGE)];
            let mut of: Vec<(String, String)> = of
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.to_string()))
                .collect();
            of.extend(["orderBy", "sortDirection"].map(|name| (name.to_owned(), String::new())));
            let page = asks(&state, company, "import/gridtable", &of).await?;
            let page = crate::tools::bank_lines(&page, account);
            let page = page.ok_or_else(|| not_looked(crate::ebapi::Unread::NoAnswer))?;
            unread += page.unread;
            for key in page.here {
                *left.entry(key).or_default() += 1;
            }
            for key in page.anywhere {
                *anywhere.entry(key).or_default() += 1;
            }
            offset += page.rows;
            // Without a number of all, a page that is not full is the last one.
            let is_last = page.total.map_or(page.rows < PAGE, |total| offset >= total);
            if is_last {
                break;
            }
            // It says that there are more and gives none, or the same page again and again.
            if page.rows == 0 || nth == MOST_PAGES {
                return Err(not_looked(crate::ebapi::Unread::NoAnswer));
            }
        }
        let take = |from: &mut HashMap<u64, usize>, key: u64| {
            let times = from.get_mut(&key).filter(|times| **times > 0);
            times.map(|times| *times -= 1).is_some()
        };
        let lines = &import.sheet.lines;
        let mut there = 0;
        for one in lines {
            let key =
                date(&one.date).map(|day| crate::statement::key_of(day, &one.text, one.cents));
            let Some(key) = key else { continue };
            if take(&mut left, key) {
                there += 1;
            } else if take(&mut anywhere, key) {
                // One just like it stands there without its account. Whether that is this one nobody can tell, so no number is given.
                return Err(not_looked(crate::ebapi::Unread::NoAnswer));
            }
        }
        if unread > 0 && there < lines.len() {
            return Err(not_looked(crate::ebapi::Unread::NoAnswer));
        }
        let found = Found {
            at: now_ms(),
            there,
            of: lines.len(),
        };
        let mut all = state.found.lock().unwrap_or_else(|e| e.into_inner());
        all.insert(id, found);
        drop(all);
        told(&state, id)
    };
    answer(look.await)
}

/// What surely went out through this program in a time, for the dashboard of Gideon: invoices by mail and reminders. Null when it cannot be
/// told, since the history does not go back that far or one of them has an end that nobody knows.
pub(super) async fn sent(
    State(state): State<Arc<AppState>>,
    RawQuery(given): RawQuery,
) -> Response {
    let sent = || {
        let [since, until] = query(given.as_deref(), ["since", "until"])?;
        let at = |text: Option<String>| {
            let text = text.ok_or_else(|| Refused::bad("Deze aanroep noemt since en until."))?;
            let at = chrono::DateTime::parse_from_rfc3339(&text).ok();
            at.and_then(|at| u64::try_from(at.timestamp_millis()).ok())
                .ok_or_else(|| Refused::bad("since en until zijn momenten in RFC 3339."))
        };
        let (since, until) = (at(since)?, at(until)?);
        let (invoices, reminders) = state.approvals.sent_between(since, until);
        Ok(json!({"invoices_mailed": invoices, "reminders_sent": reminders}))
    };
    answer(sent())
}
