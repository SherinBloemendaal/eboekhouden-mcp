//! The calls for Gideon over the socket of the owner (`door`): HTTP with JSON, small, with their version in the path and in every
//! answer. What they give is in `docs/BOOKS.md` of gideon-app.
//!
//! Every call carries the secret of the socket. That lets a program call, and is never a yes. A `confirm` wants one that is signed on a
//! phone of the owner (`crate::yes`), and as long as there is nothing to check that with each of them answers `confirm_off`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{DefaultBodyLimit, Path, RawQuery, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use futures_util::StreamExt;
use serde_json::{Value, json};

use super::shapes::Ways;
use super::{away, booking, imports, past, right, shapes, yeses};
use crate::accounts::{Kind, Level, NotLess};
use crate::approvals::{AsShown, Looked, NotAnswered, Place, Status, Whole};
use crate::ebapi::Unread;
use crate::service::{returned_message, returned_remark};
use crate::state::{AppEvent, AppState, NotStarted, SignedIn, now_ms};

/// The version of the calls.
pub const API: u32 = 1;

/// How large the body of a call may be.
const BODY: usize = 256 * 1024;

/// How long what is left of a body is read for, once the answer is known.
const REST: Duration = Duration::from_secs(5);

/// How long a call waits for a look. The look goes on by itself after that.
pub const LOOK: Duration = Duration::from_secs(25);

/// How many changes a page of the history has when nobody says how many, and at most.
const PAGE: usize = 50;
const PAGE_MOST: usize = 200;

/// How long what is searched for can be, in characters.
const SEARCH_MOST: usize = 200;

/// How long the body of a call may take to come in.
const COMES_IN: Duration = Duration::from_secs(10);

/// How long back calls that got no answer are told.
const FAILED: Duration = Duration::from_secs(24 * 60 * 60);

/// What gives the secret a call has to carry, as it is at that moment. With none no call is let in.
pub type Secret = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Why a call did nothing.
#[derive(Debug)]
pub struct Refused {
    pub(super) status: StatusCode,
    pub(super) code: &'static str,
    pub(super) message: String,
    pub(super) reason: Option<&'static str>,
    /// As it is now, where that is known.
    pub(super) proposal: Option<Value>,
    /// The same of a statement that is read in.
    pub(super) import: Option<Box<Value>>,
    /// From when on it can be tried again.
    pub(super) not_before: Option<u64>,
}

pub(super) type Answered = Result<Value, Refused>;

impl Refused {
    pub(super) fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            reason: None,
            proposal: None,
            import: None,
            not_before: None,
        }
    }

    pub(super) fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }

    pub(super) fn no_proposal() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "no_proposal",
            "Dit voorstel is er niet (meer).",
        )
    }

    /// Why an answer to a proposal did nothing, with the proposal as it is now.
    pub(super) fn of(why: NotAnswered, state: &AppState, id: u64) -> Self {
        let (code, message) = match why {
            NotAnswered::Unknown => return Self::no_proposal(),
            NotAnswered::Ended => ("ended", "Dit voorstel wacht niet meer."),
            NotAnswered::Changed => (
                "changed",
                "Dit voorstel is intussen gewijzigd. Bekijk het opnieuw.",
            ),
            NotAnswered::Running => (
                "running",
                "Dit voorstel wordt nu uitgevoerd en is niet meer tegen te houden.",
            ),
        };
        Self {
            proposal: now(state, id),
            ..Self::new(StatusCode::CONFLICT, code, message)
        }
    }
}

fn now(state: &AppState, id: u64) -> Option<Value> {
    let ways = Ways::of(state);
    let one = state.approvals.whole(id)?;
    Some(shapes::proposal(state, &ways, &one))
}

pub(super) fn answer(answered: Answered) -> Response {
    let import = answered
        .as_ref()
        .err()
        .and_then(|refused| refused.import.clone());
    let (status, mut body) = match answered {
        Ok(body) => (StatusCode::OK, body),
        Err(refused) => (
            refused.status,
            json!({
                "code": refused.code, "message": refused.message, "reason": refused.reason, "proposal": refused.proposal, "not_before": refused.not_before.map(shapes::moment)
            }),
        ),
    };
    if let Some(import) = import {
        body["import"] = *import;
    }
    body["ok"] = json!(status == StatusCode::OK);
    body["api"] = json!(API);
    body["server"] = json!(env!("CARGO_PKG_VERSION"));
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body.to_string(),
    )
        .into_response()
}

/// Answers when the whole body has come in, also when the answer was known before it. The connection would else be closed on an app that
/// still writes, and that app gets a broken pipe and may never read why. What is left is thrown away as it comes in.
async fn heard_out(request: Request, next: Next) -> Response {
    let (head, body) = request.into_parts();
    let body = Arc::new(Mutex::new(body.into_data_stream()));
    let left = body.clone();
    let of = |body: &Mutex<axum::body::BodyDataStream>, cx: &mut std::task::Context<'_>| {
        let mut body = body.lock().unwrap_or_else(|e| e.into_inner());
        body.poll_next_unpin(cx)
    };
    let given = Body::from_stream(futures_util::stream::poll_fn(move |cx| of(&body, cx)));
    let answer = next.run(Request::from_parts(head, given)).await;
    let rest = async { while let Some(Ok(_)) = std::future::poll_fn(|cx| of(&left, cx)).await {} };
    let _ = tokio::time::timeout(REST, rest).await;
    answer
}

/// Lets a call through that carries the secret. The body is taken in here, within a while, and then the secret is asked once more: a call
/// that began before the socket was turned off, or got a new secret, does nothing after that.
async fn allowed(State(secret): State<Secret>, request: Request, next: Next) -> Response {
    let good = |headers: &axum::http::HeaderMap| {
        secret().is_some_and(|secret| crate::mcp::bearer_matches(headers, &secret))
    };
    let unauthorized = || {
        answer(Err(Refused::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Deze aanroep heeft niet het geheim van deze socket.",
        )))
    };
    if !good(request.headers()) {
        return unauthorized();
    }
    if request.headers().contains_key(header::ORIGIN) {
        return answer(Err(Refused::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Aanroepen van een webpagina worden geweigerd.",
        )));
    }
    let (head, body) = request.into_parts();
    // Two calls carry a file, and take longer to come in.
    let (most, within) =
        match head.method == axum::http::Method::POST && imports::has_a_file(head.uri.path()) {
            true => (imports::BODY, imports::COMES_IN),
            false => (BODY, COMES_IN),
        };
    let whole = tokio::time::timeout(within, axum::body::to_bytes(body, most));
    let Ok(Ok(body)) = whole.await else {
        return answer(Err(Refused::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            "Deze aanroep is te groot, of brak af.",
        )));
    };
    if !good(&head.headers) {
        return unauthorized();
    }
    next.run(Request::from_parts(head, Body::from(body))).await
}

/// The query of a call that takes these names, each once. Another name is refused, so one that is written wrongly is not passed over.
pub(super) fn query<const N: usize>(
    given: Option<&str>,
    names: [&str; N],
) -> Result<[Option<String>; N], Refused> {
    let mut values = [const { None }; N];
    for (name, value) in url::form_urlencoded::parse(given.unwrap_or_default().as_bytes()) {
        let slot = names.iter().position(|one| *one == name);
        let slot = slot.map(|at| &mut values[at]);
        match slot {
            Some(slot @ None) => *slot = Some(value.into_owned()),
            _ if names.is_empty() => {
                return Err(Refused::bad("Deze aanroep neemt niets in het adres."));
            }
            _ => {
                let takes = names.join(", ");
                return Err(Refused::bad(format!(
                    "Deze aanroep neemt in het adres alleen {takes}, elk een keer."
                )));
            }
        }
    }
    Ok(values)
}

/// What Gideon showed, from the query of a call.
fn shown_in(given: Option<&str>) -> Result<(u64, String), Refused> {
    let [version, shown] = query(given, ["version", "shown"])?;
    let version = version.and_then(|version| version.parse().ok());
    version
        .zip(shown)
        .ok_or_else(|| Refused::bad("Deze aanroep noemt version en shown van wat er getoond is."))
}

/// The number of a proposal in a path. One that is no number is one no proposal has.
pub(super) fn number(id: Result<Path<String>, PathRejection>) -> Result<u64, Refused> {
    let Ok(Path(id)) = id else {
        return Err(Refused::no_proposal());
    };
    let number = id.parse::<u64>().ok();
    number
        .filter(|number| number.to_string() == id)
        .ok_or_else(Refused::no_proposal)
}

pub(super) type Id = Result<Path<String>, PathRejection>;

/// The body of a call that takes one.
pub(super) fn body<T: serde::de::DeserializeOwned>(
    bytes: Result<Bytes, BytesRejection>,
) -> Result<T, Refused> {
    let bytes = bytes.map_err(|_| {
        Refused::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            "Deze aanroep is te groot, of brak af.",
        )
    })?;
    // An object, that has its names: a plain list of the values would be taken for one.
    serde_json::from_slice::<serde_json::Map<String, Value>>(&bytes)
        .and_then(|object| serde_json::from_value(Value::Object(object)))
        .map_err(|_| Refused::bad("Wat er in deze aanroep staat is niet wat hij neemt."))
}

async fn status(State(state): State<Arc<AppState>>, RawQuery(given): RawQuery) -> Response {
    answer(query(given.as_deref(), []).map(|[]| {
        let ways = Ways::of(&state).all();
        json!({"companies": all_companies(&state), "waiting": state.approvals.count(), "ways": ways, "yes": yeses::status(&state)})
    }))
}

fn all_companies(state: &AppState) -> Vec<Value> {
    let accounts = state.accounts.list();
    let of = |account| shapes::company(state, account);
    accounts.iter().map(of).collect()
}

async fn companies(State(state): State<Arc<AppState>>, RawQuery(given): RawQuery) -> Response {
    let companies = async {
        let [] = query(given.as_deref(), [])?;
        Ok(json!({
            "companies": all_companies(&state),
            "takes_away": yeses::off(&state, |yeses| yeses.manages()).await.unwrap_or(false),
            "last_tries": last_tries(&state),
        }))
    };
    answer(companies.await)
}

/// What came of the yeses to a company, to more in it and to taking it away, beside the list. `None` when that cannot be told.
fn last_tries(state: &AppState) -> Option<Vec<Value>> {
    let actions = [right::RIGHT.action, crate::yes::MANAGE.action];
    state.tries().map_or(Some(Vec::new()), |tries| {
        tries.last(&actions, state.believed_s())
    })
}

/// The company of a path.
pub(super) fn company_of(
    state: &AppState,
    id: Result<Path<String>, PathRejection>,
) -> Result<uuid::Uuid, Refused> {
    let id = id.ok().and_then(|Path(id)| {
        let known = uuid::Uuid::parse_str(&id).ok()?;
        (known.to_string() == id).then_some(known)
    });
    id.filter(|id| state.accounts.get(*id).is_some())
        .ok_or_else(no_company)
}

pub(super) fn no_company() -> Refused {
    let message = "Dit bedrijf is er niet (meer).";
    Refused::new(StatusCode::NOT_FOUND, "no_company", message)
}

pub(super) fn company_now(state: &AppState, id: uuid::Uuid) -> Answered {
    let account = state.accounts.get(id).ok_or_else(no_company)?;
    Ok(json!({"company": shapes::company(state, &account)}))
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Freedom {
    Off,
    Asks,
    #[serde(rename = "self")]
    Alone,
}

/// Which rights become another. One that is null, or not named, stays as it is.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SetRights {
    #[serde(default)]
    change: Option<Freedom>,
    #[serde(default)]
    remove: Option<Freedom>,
    #[serde(default)]
    send: Option<Freedom>,
    #[serde(default)]
    heavy: Option<Freedom>,
}

impl Freedom {
    pub(super) fn level(self) -> Level {
        match self {
            Freedom::Off => Level::Off,
            Freedom::Asks => Level::Ask,
            Freedom::Alone => Level::Auto,
        }
    }
}

impl SetRights {
    pub(super) fn levels(&self) -> [(Kind, Option<Freedom>); 4] {
        [
            (Kind::Change, self.change),
            (Kind::Delete, self.remove),
            (Kind::Send, self.send),
            (Kind::Heavy, self.heavy),
        ]
    }
}

/// Lowers rights, at once. When one of them would go up, by what they are at that very moment, none of it is done.
async fn lower(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
    bytes: Result<Bytes, BytesRejection>,
) -> Response {
    let lower = async {
        let [] = query(given.as_deref(), [])?;
        let set: SetRights = body(bytes)?;
        let id = company_of(&state, id)?;
        // It can wait for another program that has the list, and that holds up nobody else.
        let list = state.clone();
        let done = tokio::task::spawn_blocking(move || lowered(&list, id, &set)).await;
        done.unwrap_or_else(|_| Err(not_lowered()))?;
        log::info!("rights of {id} lowered in Gideon");
        let _ = state.events.send(AppEvent::SessionsChanged);
        company_now(&state, id)
    };
    answer(lower.await)
}

fn not_lowered() -> Refused {
    Refused::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "EB MCP kon dit niet opslaan. De rechten zijn niet gewijzigd.",
    )
}

fn lowered(state: &AppState, id: uuid::Uuid, set: &SetRights) -> Result<(), Refused> {
    let levels = set.levels();
    let less = state.change_accounts(|accounts| {
        accounts.give_less(id, |now| {
            let mut rights = now;
            for (kind, to) in levels {
                if let Some(to) = to {
                    *rights.of(kind) = to.level();
                }
            }
            rights
        })
    });
    match less {
        Ok(_) => Ok(()),
        Err(NotLess::More) => Err(Refused::new(
            StatusCode::FORBIDDEN,
            "only_lowered",
            "Vanuit Gideon kan een recht alleen omlaag. Er is niets gewijzigd.",
        )),
        Err(NotLess::Failed(_)) if state.accounts.get(id).is_none() => Err(no_company()),
        Err(NotLess::Failed(why)) => {
            log::error!("the rights of {id} were not lowered: {why}");
            Err(not_lowered())
        }
    }
}

/// How long a call waits until the sign-in it started shows as one that runs.
const BEGINS: Duration = Duration::from_secs(2);

/// One try to sign in. It answers at once; what came of it is in `GET /companies`.
async fn sign_in(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
) -> Response {
    let sign_in = async {
        let [] = query(given.as_deref(), [])?;
        let id = company_of(&state, id)?;
        // It is signed in: another try gains nothing, and each can fail.
        if state.signed_in(id) == SignedIn::Yes {
            return company_now(&state, id);
        }
        let busy = |not_before, message| Refused {
            not_before,
            ..Refused::new(StatusCode::CONFLICT, "busy", message)
        };
        let before = state.signins.since(id);
        match state.sign_in_for_owner(id) {
            Ok(()) => {}
            Err(NotStarted::Busy) => {
                return Err(busy(
                    None,
                    "Er wordt al ingelogd. Wacht even op de uitkomst.",
                ));
            }
            Err(NotStarted::TooSoon(not_before)) => {
                return Err(busy(
                    Some(not_before),
                    "Er is net geprobeerd in te loggen. Wacht even voor je het opnieuw doet, anders blokkeert e-Boekhouden het account.",
                ));
            }
            Err(NotStarted::Nothing) => {
                return Err(Refused::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "EB MCP kan hier niet inloggen.",
                ));
            }
        }
        let begun = async {
            while state.signins.since(id) == before && state.signed_in(id) != SignedIn::Busy {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let _ = tokio::time::timeout(BEGINS, begun).await;
        company_now(&state, id)
    };
    answer(sign_in.await)
}

/// Signs out, and stops a sign-in that runs. An agent can sign in again with its own tool.
async fn sign_out(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
) -> Response {
    let sign_out = || {
        let [] = query(given.as_deref(), [])?;
        let id = company_of(&state, id)?;
        state.sign_out_for_owner(id);
        company_now(&state, id)
    };
    answer(sign_out())
}

async fn proposals(State(state): State<Arc<AppState>>, RawQuery(given): RawQuery) -> Response {
    answer(query(given.as_deref(), []).map(|[]| {
        let (open, unsettled) = state.approvals.open_and_unsettled();
        let ways = Ways::of(&state);
        let told = |all: &[Whole]| -> Vec<Value> {
            let one = |one| shapes::proposal(&state, &ways, one);
            all.iter().map(one).collect()
        };
        json!({
            "proposals": told(&open),
            "unsettled": told(&unsettled),
            "last_tries": booking::last_tries(&state),
        })
    }))
}

async fn proposal(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
) -> Response {
    let found = || {
        let [] = query(given.as_deref(), [])?;
        let one = now(&state, number(id)?).ok_or_else(Refused::no_proposal)?;
        Ok(json!({"proposal": one}))
    };
    answer(found())
}

/// Why there was no look in e-Boekhouden, for a program and for the owner.
pub(super) fn why_not_looked(why: Unread) -> (&'static str, &'static str) {
    match why {
        Unread::SignedOut => (
            "signed_out",
            "Dit bedrijf is niet ingelogd, dus of het nog klopt in e-Boekhouden is niet te zien.",
        ),
        Unread::Busy => (
            "busy",
            "EB MCP is nog bezig met nakijken of wacht op zijn beurt bij e-Boekhouden. Probeer het zo opnieuw.",
        ),
        // The others are of a yes, and this is none.
        Unread::NoAnswer | Unread::Stopped | Unread::Expired | Unread::InvoiceFirst => (
            "no_answer",
            "e-Boekhouden gaf geen bruikbaar antwoord, dus of het nog klopt is niet te zien.",
        ),
    }
}

/// Looks in e-Boekhouden whether a proposal is still so. It never signs in, and says nothing of the proposal it did not look at.
async fn look(State(state): State<Arc<AppState>>, id: Id, RawQuery(given): RawQuery) -> Response {
    let look = async {
        let [] = query(given.as_deref(), [])?;
        let id = number(id)?;
        let not_looked = |why: Unread| {
            let (reason, message) = why_not_looked(why);
            Refused {
                reason: Some(reason),
                proposal: now(&state, id),
                ..Refused::new(StatusCode::CONFLICT, "not_looked", message)
            }
        };
        let Some(looked) = state.approvals.look_only(id).map_err(not_looked)? else {
            let one = state.approvals.whole(id).ok_or_else(Refused::no_proposal)?;
            let why = match one.record.status.open() {
                true => NotAnswered::Running,
                false => NotAnswered::Ended,
            };
            return Err(Refused::of(why, &state, id));
        };
        // From here on, whatever comes of this look: nothing of an earlier one stands beside it.
        state.pasts.forget(id);
        let until = tokio::time::Instant::now() + state.look_wait();
        match tokio::time::timeout_at(until, looked).await {
            Ok(Ok(Looked::Done)) => {}
            Ok(Ok(Looked::Not(why))) => return Err(not_looked(why)),
            // The runner is gone: the server is stopping.
            Ok(Err(_)) => return Err(not_looked(Unread::NoAnswer)),
            Err(_) => return Err(not_looked(Unread::Busy)),
        }
        // In what is left of the same time. When that is over the proposal is there without it.
        let _ = tokio::time::timeout_at(until, past::read(&state, id, past::OWNER)).await;
        let one = now(&state, id).ok_or_else(Refused::no_proposal)?;
        Ok(json!({"proposal": one}))
    };
    answer(look.await)
}

/// The bytes of the file that would go along. Never as what it says it is: Gideon draws it in a process of its own.
async fn paper(State(state): State<Arc<AppState>>, id: Id, RawQuery(given): RawQuery) -> Response {
    let paper = || {
        let (revision, word) = shown_in(given.as_deref())?;
        let id = number(id)?;
        let seen = AsShown {
            revision,
            word: &word,
        };
        let paper = state.approvals.paper_shown(id, seen);
        paper
            .map_err(|why| Refused::of(why, &state, id))?
            .ok_or_else(|| Refused::bad("Bij dit voorstel gaat geen bestand mee."))
    };
    match paper() {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            Bytes::from_owner(bytes),
        )
            .into_response(),
        Err(refused) => answer(Err(refused)),
    }
}

/// What was done to a proposal: as it is now, and the windows and the log hear of it.
fn done(state: &AppState, id: u64) -> Answered {
    let _ = state.events.send(AppEvent::ApprovalsChanged);
    let _ = state.events.send(AppEvent::LogChanged);
    let one = now(state, id).ok_or_else(Refused::no_proposal)?;
    Ok(json!({"proposal": one}))
}

/// A no. Also after a yes, as long as nothing left.
async fn refuse(State(state): State<Arc<AppState>>, id: Id, RawQuery(given): RawQuery) -> Response {
    let refuse = || {
        let (revision, word) = shown_in(given.as_deref())?;
        let id = number(id)?;
        let seen = AsShown {
            revision,
            word: &word,
        };
        let refused = state.approvals.refuse_shown(id, seen, now_ms());
        refused.map_err(|why| Refused::of(why, &state, id))?;
        log::info!("proposal {id} refused in Gideon");
        done(&state, id)
    };
    answer(refuse())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GiveBack {
    version: u64,
    shown: String,
    remark: String,
}

/// Back to the AI client, with what the owner has to say of it.
async fn give_back(
    State(state): State<Arc<AppState>>,
    id: Id,
    RawQuery(given): RawQuery,
    bytes: Result<Bytes, BytesRejection>,
) -> Response {
    let give_back = || {
        let [] = query(given.as_deref(), [])?;
        let GiveBack {
            version,
            shown,
            remark,
        } = body(bytes)?;
        let id = number(id)?;
        let remark = returned_remark(&remark).map_err(Refused::bad)?;
        let seen = AsShown {
            revision: version,
            word: &shown,
        };
        // It came from nobody it could go back to.
        if state.approvals.is_of_the_owner(id) {
            return Err(Refused::new(
                StatusCode::FORBIDDEN,
                "not_allowed",
                "Dit heb je zelf klaargezet, dus er is geen agent om het aan terug te sturen. Weiger het, of pas het aan.",
            ));
        }
        let message = |remark: &str, statement: Option<&_>| {
            returned_message(Place::Gideon, remark, statement)
        };
        let returned = state
            .approvals
            .give_back_shown(id, seen, &remark, message, now_ms());
        returned.map_err(|why| Refused::of(why, &state, id))?;
        log::info!("proposal {id} sent back in Gideon");
        done(&state, id)
    };
    answer(give_back())
}

/// The owner looked what became of a change with an unknown outcome. It stays that.
async fn settle(State(state): State<Arc<AppState>>, id: Id, RawQuery(given): RawQuery) -> Response {
    let settle = || {
        let [] = query(given.as_deref(), [])?;
        let id = number(id)?;
        let one = state.approvals.whole(id).ok_or_else(Refused::no_proposal)?;
        let not = |code, message| Refused {
            proposal: now(&state, id),
            ..Refused::new(StatusCode::CONFLICT, code, message)
        };
        match one.record.status {
            Status::Unknown => {}
            Status::Waiting | Status::Running => {
                return Err(not("running", "Van dit voorstel is er nog geen uitkomst."));
            }
            _ => return Err(not("ended", "Van dit voorstel is de uitkomst al bekend.")),
        }
        // Nothing makes another outcome of this one, and it can only be gone by now.
        state
            .approvals
            .settle(id, now_ms())
            .map_err(|_| Refused::no_proposal())?;
        done(&state, id)
    };
    answer(settle())
}

/// "2026-12-23T09:31:00Z_4388": a place in the history, by the second and the number.
fn place(text: &str) -> Option<(u64, u64)> {
    let (at, id) = text.split_once('_')?;
    let at = chrono::DateTime::parse_from_rfc3339(at).ok()?.timestamp();
    Some((u64::try_from(at).ok()?, id.parse().ok()?))
}

async fn history(State(state): State<Arc<AppState>>, RawQuery(given): RawQuery) -> Response {
    let history = || {
        let [before, search, limit] = query(given.as_deref(), ["before", "search", "limit"])?;
        let first = before.is_none();
        let before = match before {
            Some(before) => Some(place(&before).ok_or_else(|| {
                Refused::bad("before is de tijd en het nummer van een regel uit de geschiedenis.")
            })?),
            None => None,
        };
        let limit = match limit {
            Some(limit) => limit
                .parse()
                .ok()
                .filter(|limit| (1..=PAGE_MOST).contains(limit))
                .ok_or_else(|| Refused::bad(format!("limit is 1 tot {PAGE_MOST}.")))?,
            None => PAGE,
        };
        let search = search.unwrap_or_default();
        if search.chars().count() > SEARCH_MOST {
            return Err(Refused::bad(format!(
                "search is hoogstens {SEARCH_MOST} tekens."
            )));
        }
        // Each word is looked for in every change, while the queue waits: so few, and none twice.
        let mut words: Vec<String> = crate::readable::plain(&search)
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        words.sort_unstable();
        words.dedup();
        let approvals = &state.approvals;
        let wanted = |detail: &_| shapes::holds(detail, &words);
        let (found, more) = approvals.ended_whole(before, limit, &wanted);
        let next = found.last().filter(|_| more).map(|last| {
            let id = last.record.proposal.id;
            format!("{}_{id}", shapes::moment(last.ended_at()))
        });
        let failed = match first {
            true => {
                let since = now_ms().saturating_sub(FAILED.as_millis() as u64);
                state.log.failed_reads(since, &crate::tools::is_a_change)
            }
            false => Vec::new(),
        };
        let accounts = state.accounts.list();
        let failed = failed
            .iter()
            .filter_map(|one| shapes::failed(one, &accounts));
        Ok(json!({
            "items": found.iter().map(shapes::change).collect::<Vec<_>>(),
            "next": next,
            "failed_calls": failed.collect::<Vec<_>>(),
        }))
    };
    answer(history())
}

/// The calls, for this app and this secret.
pub fn calls(state: Arc<AppState>, secret: Secret) -> Router {
    let v1 = Router::new()
        .route("/status", get(status))
        .route("/proposals", get(proposals))
        .route("/proposals/{id}", get(proposal).delete(refuse))
        .route("/proposals/{id}/return", post(give_back))
        .route("/proposals/{id}/settle", post(settle))
        .route("/proposals/{id}/look", post(look))
        .route("/proposals/{id}/paper", get(paper))
        .route("/companies", get(companies))
        .route("/companies/{id}", patch(lower))
        .route("/companies/{id}/prepare", post(right::prepare))
        .route("/companies/{id}/confirm", post(right::confirm))
        .route("/companies/{id}/sign-in", post(sign_in).delete(sign_out))
        .route("/manage/prepare", post(away::prepare))
        .route("/manage/confirm", post(away::confirm))
        .route("/manage/less", post(away::less))
        .route("/companies/{id}/ledgers", get(imports::ledgers))
        .route("/imports", get(imports::at_work).post(imports::make))
        .route("/imports/read", post(imports::read))
        .route("/imports/{id}", get(imports::one).patch(imports::change))
        .route("/imports/{id}/lines", get(imports::lines))
        .route("/imports/{id}/rules", post(imports::try_rules))
        .route("/imports/{id}/hand-out", post(imports::hand_out))
        .route("/imports/{id}/look", post(imports::look))
        .route("/sent", get(imports::sent))
        .route("/history", get(history))
        .route("/stop", post(yeses::stop))
        .route("/test/prepare", post(yeses::prepare_test))
        .route("/test/confirm", post(yeses::confirm_test))
        .route("/resume/prepare", post(yeses::prepare_resume))
        .route("/resume/confirm", post(yeses::confirm_resume))
        .route("/proposals/prepare", post(booking::prepare))
        .route("/proposals/confirm", post(booking::confirm));
    let unknown = async || {
        answer(Err(Refused::new(
            StatusCode::NOT_FOUND,
            "no_call",
            "Deze aanroep is er niet.",
        )))
    };
    let wrong = async || {
        answer(Err(Refused::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "bad_request",
            "Deze aanroep gaat niet op die manier.",
        )))
    };
    Router::new()
        .nest("/api/v1", v1)
        .fallback(unknown)
        .method_not_allowed_fallback(wrong)
        // By what each call may have (`allowed`), that took it in already.
        .layer(DefaultBodyLimit::max(imports::BODY))
        // Around everything, also a path there is not: who does not know the secret hears nothing of what there is.
        .layer(axum::middleware::from_fn_with_state(secret, allowed))
        .layer(axum::middleware::from_fn(heard_out))
        .with_state(state)
}
