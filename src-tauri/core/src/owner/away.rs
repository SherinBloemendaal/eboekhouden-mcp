//! Taking a company away in Gideon, on a yes of the owner there (`contract/manage` of gideon-app, form 1 of `books`). It has a switch of
//! its own (`manage`), and nothing else goes by it.
//!
//! It takes away what EB MCP has of the company: its place in the list, its session, what waits and its password. Nothing at e-Boekhouden
//! changes. The list goes first, and the password only when that is on the disk: the other way round a company could stand there that
//! cannot sign in.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::api::{Refused, answer, body, query};
use super::tries::{How, Try};
use super::{shapes, yeses};
use crate::accounts::{Account, AccountStore, Kind, Level};
use crate::approvals::Held;
use crate::readable;
use crate::state::{AppEvent, AppState, SignedIn, now_ms};
use crate::yes::{Came, Ended, Form, MANAGE, Says, Taken};

/// A ticket of it is for no path: the statement names the company.
const NO_PATH: &str = "";

/// The passwords that have to go: written before the list, so that one that was not taken away goes at the next start.
const TO_GO: &str = "passwords-to-go.json";

/// The word for a company whose password is still there.
const PASSWORD_LEFT: &str = "password_left";

type Body = Result<Bytes, BytesRejection>;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Prepare {
    #[serde(default)]
    draws: Option<Vec<String>>,
    of: Of,
    changes: Vec<Change>,
    /// There are none to this.
    #[serde(default)]
    secrets: Map<String, Value>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Less {
    #[serde(rename = "id")]
    _id: String,
    changes: Vec<Change>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Of {
    id: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    what: String,
    #[serde(default)]
    on: String,
    to: To,
    #[serde(default)]
    more: Vec<String>,
    #[serde(default)]
    less: Vec<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct To {
    is: String,
    #[serde(default)]
    text: Option<String>,
}

/// Whether this asks for taking the company away and for nothing beside it.
fn is_away(changes: &[Change]) -> bool {
    let [one] = changes else {
        return false;
    };
    one.what == "company"
        && one.on.is_empty()
        && one.to.is == "none"
        && one.to.text.is_none()
        && one.more.is_empty()
        && one.less.is_empty()
}

fn only_away() -> Refused {
    Refused::bad("In EB MCP kan zo alleen een heel bedrijf worden weggehaald, zonder iets ernaast.")
}

fn change(what: &str, from: &str, text: Option<String>, to: &str) -> Value {
    json!({
        "what": what, "on": "",
        "from": {"is": from, "text": text}, "to": {"is": to, "text": null},
        "more": [], "less": [], "notes": [],
    })
}

/// A random value of this program, so that a mark says nothing to who did not make it. No statement outlives the program.
fn salt() -> &'static str {
    static SALT: OnceLock<String> = OnceLock::new();
    SALT.get_or_init(crate::secrets::new_token)
}

/// What a yes to taking this account away says, with everything as it is now.
fn says(state: &AppState, form: Form, account: &Account, held: &Held) -> Says {
    let waiting = held.waiting();
    let signed_in = matches!(state.signed_in(account.id), SignedIn::Yes);
    let mut changes = vec![change("company", "there", None, "none")];
    if !waiting.is_empty() {
        let many = Some(waiting.len().to_string());
        changes.push(change("proposals", "waiting", many, "refused"));
    }
    for kind in Kind::ALL {
        let level = account.rights.level(kind);
        if level != Level::Off {
            let what = format!("right_{}", shapes::right(kind));
            changes.push(change(&what, shapes::freedom(level), None, "off"));
        }
    }
    if signed_in {
        changes.push(change("sign_in", "signed_in", None, "none"));
    }
    changes.sort_by(|one, other| one["what"].as_str().cmp(&other["what"].as_str()));
    let levels = Kind::ALL.map(|kind| shapes::freedom(account.rights.level(kind)));
    let mark = json!([salt(), account.id, account.less, levels, waiting, signed_in]);
    Says {
        form,
        about: json!({
            "of": {
                "kind": "company",
                "id": account.id,
                "name": readable::one_line(&account.label),
                "goes_to": account.administration.as_deref().map(readable::one_line).filter(|name| !name.is_empty()),
                "new": false,
            },
            "changes": changes,
        }),
        mark: Some(crate::proposals::sha256(mark.to_string().as_bytes())),
    }
}

/// Why it cannot go now, as the word of the outcome.
fn in_the_way(held: &Held) -> Option<&'static str> {
    if held.is_running() {
        Some("running")
    } else if held.is_unsettled() {
        Some("unsettled")
    } else {
        None
    }
}

pub(super) async fn prepare(
    State(state): State<Arc<AppState>>,
    RawQuery(given): RawQuery,
    bytes: Body,
) -> Response {
    let prepare = async {
        let [] = query(given.as_deref(), [])?;
        yeses::takes(&state, MANAGE).await?;
        let Prepare {
            draws,
            of,
            changes,
            secrets,
        } = body(bytes)?;
        let form = yeses::prepares_with(&state, &[MANAGE], draws).await?;
        if !is_away(&changes) || !secrets.is_empty() {
            return Err(only_away());
        }
        // Of this moment, whoever changed it last.
        let reads = state.clone();
        let read = tokio::task::spawn_blocking(move || reads.read_accounts_again()).await;
        if let Err(why) = read.unwrap_or_else(|e| Err(e.to_string())) {
            log::error!("the list of accounts could not be read again: {why}");
            return Err(Refused::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "EB MCP kan de lijst met bedrijven niet lezen.",
            ));
        }
        let id = Uuid::parse_str(&of.id).ok();
        let account = id.and_then(|id| state.accounts.get(id)).ok_or_else(|| {
            Refused::new(
                StatusCode::NOT_FOUND,
                "not_found",
                "Dit bedrijf is er niet (meer).",
            )
        })?;
        let says = {
            let held = state.approvals.hold(account.id);
            match in_the_way(&held) {
                Some(code) => {
                    let message = match code {
                        "running" => {
                            "Er is nog een wijziging van dit bedrijf bezig. Wacht tot die klaar is."
                        }
                        _ => {
                            "Van een wijziging van dit bedrijf is niet bekend of die is gelukt. Kijk dat eerst na en sluit haar af."
                        }
                    };
                    return Err(Refused::new(StatusCode::CONFLICT, code, message));
                }
                None => says(&state, form, &account, &held),
            }
        };
        yeses::statement(&state, NO_PATH, says).await
    };
    answer(prepare.await)
}

pub(super) async fn confirm(State(state): State<Arc<AppState>>, given: Body) -> Response {
    let ended = yeses::on_yes(&state, MANAGE, NO_PATH, given, carry_out).await;
    answer(ended.map(|ended| {
        ended.unwrap_or_else(|| {
            let mut body = Ended::NOT_KNOWN.body();
            body["thing"] = Value::Null;
            body
        })
    }))
}

/// Taking away takes a yes, and nothing else of a company goes by this call.
pub(super) async fn less(RawQuery(given): RawQuery, bytes: Body) -> Response {
    let less = || {
        let [] = query(given.as_deref(), [])?;
        let Less { changes, .. } = body(bytes)?;
        Err(match is_away(&changes) {
            true => Refused::new(
                StatusCode::CONFLICT,
                "needs_yes",
                "Er is niets gewijzigd: een bedrijf weghalen kan alleen met een akkoord.",
            ),
            false => only_away(),
        })
    };
    answer(less())
}

async fn carry_out(state: Arc<AppState>, taken: Taken) -> Value {
    let id = taken.about()["of"]["id"].as_str().map(str::to_owned);
    let how = carried_out(state, taken, id.as_deref()).await;
    let mut body = how.body();
    body["thing"] = json!(id);
    body
}

async fn carried_out(state: Arc<AppState>, taken: Taken, id: Option<&str>) -> How {
    let other = || How::one(Ended::not_done("other"));
    let (Some(tries), Some(id)) = (
        state.tries().cloned(),
        id.and_then(|id| Uuid::parse_str(id).ok()),
    ) else {
        return other();
    };
    let ticket = taken.ticket.clone();
    let begins = Try {
        ticket: ticket.clone(),
        action: MANAGE.action.to_owned(),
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
        return other();
    }
    let (taking, device) = (state.clone(), taken.device.clone());
    let ended = tokio::task::spawn_blocking(move || take_away(&taking, id, &taken)).await;
    let ended = ended.unwrap_or(Ended::NOT_KNOWN);
    if ended.outcome == Came::Done {
        log::info!("the account {id} was taken away on a yes in Gideon, given on {device}");
        let _ = state.events.send(AppEvent::SessionsChanged);
        let _ = state.events.send(AppEvent::ApprovalsChanged);
    }
    let how = How::one(ended);
    super::booking::ends(tries, ticket, how.clone()).await;
    how
}

/// Takes it away when under both locks, of the list and of the proposals, everything still is as it was said and the yes still is one.
fn take_away(state: &AppState, id: Uuid, taken: &Taken) -> Ended {
    let (Some(yeses), Some(data)) = (state.yeses(), state.data()) else {
        return Ended::not_done("other");
    };
    if let Err(why) = to_go(data, |ids| ids.push(id)) {
        log::error!("{id} was not taken away, since that could not be written down: {why}");
        return Ended::not_done("cannot_keep");
    }
    let mut lost = None;
    let gone = state.change_accounts(|accounts| {
        let gone = accounts.remove_when(id, |account| {
            let held = state.approvals.hold(id);
            let still = yeses.still(taken, &says(state, taken.form(), account, &held));
            let why = in_the_way(&held).or(still.err().map(|lost| lost.word()));
            match why {
                Some(why) => {
                    lost = Some(why);
                    Err(String::new())
                }
                None => Ok(held),
            }
        });
        // It is on the disk by now, and nothing of it could begin since it was looked at.
        gone.map(|(account, held)| (account, held.refuse_all(now_ms())))
    });
    let (account, refused) = match (gone, lost) {
        (Ok(gone), _) => gone,
        (Err(why), lost) => {
            let _ = to_go(data, |ids| ids.retain(|one| *one != id));
            return Ended::not_done(match lost {
                Some(lost) => lost,
                None if state.accounts.get(id).is_none() => "not_there",
                None => {
                    log::error!("{id} was not taken away: {why}");
                    "cannot_keep"
                }
            });
        }
    };
    log::info!(
        "{} is out of the list, with {refused} waiting proposal(s) refused",
        account.label
    );
    state.sign_out_for_owner(id);
    state.signins.forget(id);
    match forget(data, id) {
        Ok(()) => Ended::DONE,
        Err(why) => {
            log::warn!("the password of {} is still there: {why}", account.label);
            Ended {
                outcome: Came::Done,
                why: Some(PASSWORD_LEFT),
            }
        }
    }
}

/// Takes the password away, and strikes it off once it is gone.
fn forget(data: &Path, id: Uuid) -> Result<(), String> {
    crate::creds::forget_password(id)?;
    if let Err(why) = to_go(data, |ids| ids.retain(|one| *one != id)) {
        log::warn!("the password of {id} is gone, and that was not written down: {why}");
    }
    Ok(())
}

fn file(data: &Path) -> PathBuf {
    data.join(TO_GO)
}

fn listed(data: &Path) -> Result<Vec<Uuid>, String> {
    match std::fs::read(file(data)) {
        Ok(text) => serde_json::from_slice(&text).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// Changes which passwords have to go. One at a time: two companies can go at once.
fn to_go(data: &Path, change: impl FnOnce(&mut Vec<Uuid>)) -> Result<(), String> {
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = listed(data)?;
    change(&mut ids);
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return match std::fs::remove_file(file(data)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_vec(&ids).map_err(|e| e.to_string())?;
    crate::logstore::write_private(&file(data), &text).map_err(|e| e.to_string())
}

/// At the start: the passwords of companies that are out of the list and that did not go then. One that is in the list was never taken
/// away, and keeps its own.
pub fn finish(data: &Path, accounts: &AccountStore) {
    let ids = match listed(data) {
        Ok(ids) => ids,
        Err(why) => {
            log::error!("which passwords still have to go cannot be read: {why}");
            return;
        }
    };
    for id in ids {
        let done = match accounts.get(id) {
            Some(_) => to_go(data, |ids| ids.retain(|one| *one != id)),
            None => forget(data, id),
        };
        if let Err(why) = done {
            log::warn!("the password of {id}, which was taken away, is still there: {why}");
        }
    }
}
