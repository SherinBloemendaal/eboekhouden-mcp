//! The yes to more for agents in one company: what it says (`right`, `contract/yes`), and what is done on it. For all the kinds in it or for
//! none.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, RawQuery, State};
use axum::response::Response;
use serde_json::{Value, json};
use uuid::Uuid;

use super::api::{Refused, SetRights, answer, body, company_now, company_of, query};
use super::tries::{How, Try};
use super::{shapes, yeses};
use crate::accounts::{Account, Kind, Level, Rights};
use crate::readable;
use crate::state::{AppEvent, AppState, now_ms};
use crate::yes::{Ended, Form, Says, Taken};

pub const RIGHT: Form = Form {
    action: "right",
    form: 1,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Prepare {
    #[serde(default)]
    draws: Option<Vec<String>>,
    rights: SetRights,
}

type Id = Result<Path<String>, PathRejection>;

/// What a yes to these levels says of this account as it is now: each kind with what agents may do and what they get.
fn says(form: Form, account: &Account, to: &[(Kind, Level)]) -> Says {
    let rights: Vec<Value> = to
        .iter()
        .map(|(kind, to)| {
            let from = shapes::freedom(account.rights.level(*kind));
            json!({"kind": shapes::right(*kind), "from": from, "to": shapes::freedom(*to)})
        })
        .collect();
    let mark = json!([account.id, account.less]).to_string();
    Says {
        form,
        about: json!({
            "company": {
                "id": account.id,
                "name": readable::one_line(&account.label),
                "administration": account.administration.as_deref().map(readable::one_line),
            },
            "rights": rights,
        }),
        mark: Some(crate::proposals::sha256(mark.as_bytes())),
    }
}

/// The levels a statement is about.
fn levels(about: &Value) -> Vec<(Kind, Level)> {
    let rights = about["rights"].as_array().map_or(&[][..], Vec::as_slice);
    let of = |one: &Value| {
        let kind = Kind::ALL
            .into_iter()
            .find(|kind| one["kind"] == shapes::right(*kind))?;
        let all = [Level::Off, Level::Ask, Level::Auto];
        let to = all
            .into_iter()
            .find(|level| one["to"] == shapes::freedom(*level))?;
        Some((kind, to))
    };
    rights.iter().filter_map(of).collect()
}

pub(super) async fn prepare(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
    bytes: Result<Bytes, BytesRejection>,
) -> Response {
    let prepare = async {
        let [] = query(given.as_deref(), [])?;
        let Prepare { draws, rights } = body(bytes)?;
        let form = yeses::prepares_with(&state, &[RIGHT], draws).await?;
        let id = company_of(&state, id)?;
        // Of this moment, whoever changed it last: else the yes would be to something that is not so any more.
        let reads = state.clone();
        let read = tokio::task::spawn_blocking(move || reads.read_accounts_again()).await;
        if let Err(why) = read.unwrap_or_else(|e| Err(e.to_string())) {
            log::error!("the list of accounts could not be read again: {why}");
            return Err(Refused::new(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "EB MCP kan de lijst met bedrijven niet lezen.",
            ));
        }
        let account = state.accounts.get(id).ok_or_else(super::api::no_company)?;
        let to: Vec<(Kind, Level)> = rights
            .levels()
            .into_iter()
            .filter_map(|(kind, to)| Some((kind, to?.level())))
            .collect();
        // What leaves e-Boekhouden or reaches far is always asked.
        if to.is_empty() || to.iter().any(|(kind, to)| *to > kind.most()) {
            return Err(Refused::bad(
                "Een akkoord is voor rechten die omhoog gaan. Versturen en ingrijpend blijven altijd met akkoord.",
            ));
        }
        // It is so already, or it goes down, and that needs no yes.
        if to
            .iter()
            .any(|(kind, to)| *to <= account.rights.level(*kind))
        {
            return Err(Refused::new(
                axum::http::StatusCode::CONFLICT,
                "not_more",
                "Agents mogen dit hier al. Voor minder is geen akkoord nodig.",
            ));
        }
        yeses::statement(&state, &id.to_string(), says(form, &account, &to)).await
    };
    answer(prepare.await)
}

pub(super) async fn confirm(
    State(state): State<Arc<AppState>>,
    id: Id,
    given: Result<Bytes, BytesRejection>,
) -> Response {
    let confirm = async {
        // Without a checker no yes is taken, before anything that was given is looked at.
        yeses::takes(&state, RIGHT).await?;
        let id = company_of(&state, id)?;
        let raise = move |state, taken| carry_out(state, id, taken);
        let ended = yeses::on_yes(&state, RIGHT, &id.to_string(), given, raise).await?;
        let mut body = ended.unwrap_or_else(|| Ended::NOT_KNOWN.body());
        body["company"] =
            company_now(&state, id).map_or(Value::Null, |mut now| now["company"].take());
        Ok(body)
    };
    answer(confirm.await)
}

async fn carry_out(state: Arc<AppState>, id: Uuid, taken: Taken) -> Value {
    let Some(tries) = state.tries().cloned() else {
        return Ended::not_done("other").body();
    };
    let ticket = taken.ticket.clone();
    let begins = Try {
        ticket: ticket.clone(),
        action: RIGHT.action.to_owned(),
        device: taken.device.clone(),
        at: now_ms() / 1000,
        since: None,
        ids: Vec::new(),
        ended: None,
    };
    let (begun, all) = (tries.clone(), state.clone());
    let begun = tokio::task::spawn_blocking(move || begun.begin(begins, all.believed_s())).await;
    if let Err(why) = begun.unwrap_or_else(|e| Err(e.to_string())) {
        log::error!("a yes was not carried out, since it could not be written down: {why}");
        return Ended::not_done("other").body();
    }
    let raising = state.clone();
    let raised = tokio::task::spawn_blocking(move || raise(&raising, id, &taken)).await;
    let ended = raised.unwrap_or(Ended::NOT_KNOWN);
    if ended == Ended::DONE {
        log::info!("agents were given more in {id} on a yes in Gideon");
        let _ = state.events.send(AppEvent::SessionsChanged);
    }
    let how = How::one(ended);
    super::booking::ends(tries, ticket, how.clone()).await;
    how.body()
}

/// Gives the levels, when under the lock of the list everything still is as it was said, and the yes still is one.
fn raise(state: &AppState, id: Uuid, taken: &Taken) -> Ended {
    let Some(yeses) = state.yeses() else {
        return Ended::not_done("other");
    };
    let to = levels(taken.about());
    let mut lost = None;
    let raised = state.change_accounts(|accounts| {
        accounts.set_account_rights(id, |account| {
            if let Err(why) = yeses.still(taken, &says(taken.form(), account, &to)) {
                lost = Some(why);
                return Err(String::new());
            }
            let mut rights: Rights = account.rights;
            for (kind, to) in &to {
                *rights.of(*kind) = *to;
            }
            Ok(rights)
        })
    });
    match (raised, lost) {
        (Ok(_), _) => Ended::DONE,
        (Err(_), Some(lost)) => Ended::not_done(lost.word()),
        (Err(why), None) => {
            log::error!("the rights of {id} were not raised: {why}");
            Ended::not_done(if state.accounts.get(id).is_none() {
                "changed"
            } else {
                "other"
            })
        }
    }
}

/// What came of the yeses to more, beside the list of companies.
pub(super) fn last_tries(state: &AppState) -> Option<Vec<Value>> {
    let tries = state
        .tries()
        .map(|tries| tries.last(RIGHT.action, state.believed_s()));
    tries.unwrap_or_else(|| Some(Vec::new()))
}
