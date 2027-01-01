//! The yes to one or more proposals: what it says (`booking`, `contract/yes`), and what is done on it.
//!
//! What is done is the road of every yes: the tool of the proposal runs again, and only what is still the very same goes out (again.rs).
//! So nothing here sends anything. One that changed is left out and the others go.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{RawQuery, State};
use axum::response::Response;
use serde_json::{Value, json};

use super::api::{Refused, answer, body, query};
use super::tries::{How, NOT_LOOKED, Part, Tries, Try, how_it_stands};
use super::{imports, shapes, yeses};
use crate::approvals::{AsShown, Good, Status, Told, Whole};
use crate::ebapi::Unread;
use crate::state::{AppEvent, AppState, now_ms};
use crate::statement::Statement;
use crate::yes::{CHANGED, EXPIRED, Ended, Form, STOPPED, Says, Taken};

pub const BOOKING: Form = Form {
    action: "booking",
    form: 1,
};

/// One bank statement that is read in, with the lines that go along. The same right of the phone, and another thing to draw.
pub const IMPORT: Form = Form {
    action: "booking",
    form: 2,
};

/// The most proposals in one yes: each takes about five calls, there are sixty a minute, and a statement lives five minutes.
const MOST: usize = 10;

/// What this yes is about, as a ticket has it.
const THING: &str = "proposals";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Prepare {
    #[serde(default)]
    draws: Option<Vec<String>>,
    proposals: Vec<Shown>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Shown {
    id: String,
    version: u64,
    shown: String,
}

/// All that has to be seen of one proposal before a yes to it. Its words say everything there is, but for the lines of an invoice that
/// is mailed: those stand beside them.
fn one(
    state: &AppState,
    form: Form,
    whole: &Whole,
    mark: &str,
    statement: Option<&Statement>,
) -> Option<Value> {
    if form == IMPORT {
        return Some(imports::signed(state, whole, mark, statement?));
    }
    let all = shapes::shown(whole);
    // Only what a person reads of them: what they lead to is for a screen, and can become another without the proposal changing.
    let warnings: Vec<Value> = whole
        .minds
        .iter()
        .map(|one| json!({"kind": one.kind, "text": one.text}))
        .collect();
    let account = state.accounts.get(whole.record.proposal.account_id);
    let administration = account.and_then(|account| account.administration);
    let mail = &all["mail"]["invoice"];
    Some(json!({
        "id": all["id"],
        "version": all["version"],
        "company": {
            "id": all["company"]["id"],
            "name": all["company"]["name"],
            // As e-Boekhouden calls it. Null before the first sign-in.
            "administration": administration.as_deref().map(crate::readable::one_line),
        },
        "kind": all["right"],
        "about": all["about"],
        "what": all["what"],
        "total": all["total"],
        "for_good": all["for_good"],
        "warnings": warnings,
        "words": all["words"],
        "invoice": mail,
        "file": all["paper"],
        "mark": mark,
    }))
}

fn says(form: Form, mut proposals: Vec<Value>) -> Says {
    Says {
        form,
        about: match form == IMPORT {
            true => json!({"import": proposals.pop()}),
            false => json!({"proposals": proposals}),
        },
        // Each has its own.
        mark: None,
    }
}

/// The statement of all the owner has to see before a yes to these proposals. It reads nothing at e-Boekhouden: that is looked at after
/// the yes, and nothing goes out that is something else by then.
pub(super) async fn prepare(
    State(state): State<Arc<AppState>>,
    RawQuery(given): RawQuery,
    bytes: Result<Bytes, BytesRejection>,
) -> Response {
    let prepare = async {
        let [] = query(given.as_deref(), [])?;
        let Prepare { draws, proposals } = body(bytes)?;
        // A statement that is read in has a form of its own, and a finger of its own.
        let is_import = |one: &Shown| {
            let detail = state.approvals.get(one.id.parse().ok()?)?;
            detail.record.proposal.statement
        };
        let imports = proposals.iter().filter_map(is_import).count();
        if imports > 0 && proposals.len() > 1 {
            return Err(Refused::new(
                axum::http::StatusCode::FORBIDDEN,
                "not_allowed",
                "Een afschrift vraagt een akkoord van zichzelf.",
            ));
        }
        let forms: &[Form] = if imports > 0 { &[IMPORT] } else { &[BOOKING] };
        let form = yeses::prepares_with(&state, forms, draws).await?;
        if !(1..=MOST).contains(&proposals.len()) {
            return Err(Refused::bad(format!(
                "Een akkoord is voor 1 tot {MOST} voorstellen."
            )));
        }
        let mut shown = Vec::new();
        for one in &proposals {
            let id: u64 = one.id.parse().map_err(|_| Refused::no_proposal())?;
            if one.id != id.to_string() {
                return Err(Refused::no_proposal());
            }
            if shown.iter().any(|(other, _)| *other == id) {
                return Err(Refused::bad("Een voorstel staat er twee keer in."));
            }
            let seen = AsShown {
                revision: one.version,
                word: &one.shown,
            };
            shown.push((id, seen));
        }
        // A fixed order, so two statements of the same are the same.
        shown.sort_by_key(|(id, _)| *id);
        if form == IMPORT {
            for (id, seen) in &shown {
                imports::can_be_asked(&state, *id, *seen)?;
            }
        }
        let whole = state.approvals.whole_marked(&shown);
        let whole = whole.map_err(|(id, why)| Refused::of(why, &state, id))?;
        let all = whole
            .iter()
            .map(|(whole, mark, open)| one(&state, form, whole, mark, open.as_ref()))
            .collect::<Option<Vec<_>>>();
        let all = all.ok_or_else(Refused::no_proposal)?;
        yeses::statement(&state, THING, says(form, all)).await
    };
    answer(prepare.await)
}

pub(super) async fn confirm(
    State(state): State<Arc<AppState>>,
    given: Result<Bytes, BytesRejection>,
) -> Response {
    let ended = yeses::on_yes(&state, BOOKING, THING, given, carry_out).await;
    answer(ended.map(|ended| ended.unwrap_or_else(|| Ended::NOT_KNOWN.body())))
}

/// Gives each proposal its yes, hears what comes of it, and writes that down.
async fn carry_out(state: Arc<AppState>, taken: Taken) -> Value {
    let form = taken.form();
    let agreed = match form == IMPORT {
        true => vec![taken.about()["import"].clone()],
        false => taken.about()["proposals"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
    };
    let id_of = |one: &Value| one["id"].as_str().and_then(|id| id.parse::<u64>().ok());
    let ids: Vec<u64> = agreed.iter().filter_map(id_of).collect();
    let versions: Vec<u64> = agreed
        .iter()
        .filter(|one| id_of(one).is_some())
        .map(|one| one["version"].as_u64().unwrap_or_default())
        .collect();
    let shown: Vec<(u64, u64)> = ids.iter().copied().zip(versions.iter().copied()).collect();
    // On the disk before anything can leave.
    let begins = Try {
        ticket: taken.ticket.clone(),
        action: BOOKING.action.to_owned(),
        device: taken.device.clone(),
        at: now_ms() / 1000,
        since: None,
        ids: ids.clone(),
        versions,
        ended: None,
    };
    let Some(tries) = state.tries().cloned() else {
        return could_not_begin(&state, &shown).await;
    };
    let (begun, all) = (tries.clone(), state.clone());
    let begun = tokio::task::spawn_blocking(move || begun.begin(begins, all.believed_s())).await;
    if let Err(why) = begun.unwrap_or_else(|e| Err(e.to_string())) {
        log::error!("a yes was not carried out, since it could not be written down: {why}");
        return could_not_begin(&state, &shown).await;
    }
    let good = Good {
        until: taken.until,
        stop_mark: taken.mark.clone(),
        ticket: taken.ticket.clone(),
    };
    // It writes to the disk for each of them.
    let (all, to) = (state.clone(), ids.clone());
    let given = tokio::task::spawn_blocking(move || {
        let same = |whole: &Whole, mark: &str, open: Option<&Statement>| {
            let id = whole.record.proposal.id;
            let now = one(&all, form, whole, mark, open);
            agreed
                .iter()
                .any(|one| id_of(one) == Some(id) && now.as_ref() == Some(one))
        };
        all.approvals.approve_same(&to, &good, &same, now_ms())
    })
    .await;
    // It broke off: which of them got their yes nobody knows.
    let Ok(given) = given else {
        let unknown = ids.iter().map(|id| Part::new(*id, Ended::NOT_KNOWN));
        let how = How::of(unknown.collect());
        ends(tries, taken.ticket, how.clone()).await;
        return how.body();
    };
    let _ = state.events.send(AppEvent::ApprovalsChanged);
    let mut parts = Vec::new();
    for (id, told) in given {
        let ended = match told {
            None => {
                let version = shown
                    .iter()
                    .find(|(one, _)| *one == id)
                    .map(|(_, seen)| *seen);
                came_of_another(&state, id, version, CHANGED).await
            }
            Some(told) => came_of(&state, id, told).await,
        };
        parts.push(Part::new(id, ended));
    }
    let how = How::of(parts);
    ends(tries, taken.ticket, how.clone()).await;
    how.body()
}

/// This yes could not start, but the same proposal may already have gone ahead through the chat.
async fn could_not_begin(state: &AppState, shown: &[(u64, u64)]) -> Value {
    let mut parts = Vec::new();
    for &(id, version) in shown {
        let ended = came_of_another(state, id, Some(version), "other").await;
        parts.push(Part::new(id, ended));
    }
    How::of(parts).body()
}

/// Writes down how a yes ended, before it is answered.
pub(super) async fn ends(tries: Arc<Tries>, ticket: String, how: How) {
    let _ = tokio::task::spawn_blocking(move || tries.end(&ticket, how)).await;
}

/// What came of the yes to one proposal.
async fn came_of(state: &AppState, id: u64, told: tokio::sync::oneshot::Receiver<Told>) -> Ended {
    match told.await {
        Ok(Told::Waits) => Ended::not_done(match state.approvals.why_not_sent(id) {
            Some(Unread::Stopped) => STOPPED,
            Some(Unread::Expired) => EXPIRED,
            // The contract has no word of its own for it. The proposal says it, and that is on the screen after this.
            Some(Unread::InvoiceFirst) => "other",
            Some(_) => NOT_LOOKED,
            None => CHANGED,
        }),
        Ok(Told::Ended { .. }) => match state.approvals.get(id).map(|d| d.record.status) {
            Some(Status::Waiting | Status::Running) | None => Ended::NOT_KNOWN,
            _ => how_it_stands(&state.approvals, id),
        },
        Err(_) => Ended::NOT_KNOWN,
    }
}

/// What there is to say of a proposal that this yes did nothing with: it is another by now, or a yes in the chat was first. What came of that one counts, and it
/// is waited for. `not_done` is said only when surely nothing went, of no version of it. `version`: the one this yes was for.
async fn came_of_another(
    state: &AppState,
    id: u64,
    version: Option<u64>,
    waiting: &'static str,
) -> Ended {
    if let Some(told) = state.approvals.hears_of_another(id) {
        let _ = told.await;
    }
    let detail = state.approvals.get(id);
    let is_now = detail.map(|detail| detail.record.proposal.revision);
    match how_it_stands(&state.approvals, id) {
        // It was done as another than was said yes to here.
        ended if ended == Ended::DONE && is_now != version => Ended::NOT_KNOWN,
        // It goes on waiting, and that is no word on whether it could be looked at.
        ended if ended == Ended::not_done(NOT_LOOKED) => Ended::not_done(waiting),
        ended => ended,
    }
}

/// What came of the yeses to proposals, beside the list of those.
pub(super) fn last_tries(state: &AppState) -> Option<Vec<Value>> {
    let tries = state
        .tries()
        .map(|tries| tries.last(&[BOOKING.action], state.believed_s()));
    tries.unwrap_or_else(|| Some(Vec::new()))
}
