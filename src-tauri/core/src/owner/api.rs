//! The calls for Gideon over the socket of the owner (`door`): HTTP with JSON, small, with their version in the path and in every
//! answer. What they give is in `docs/BOOKS.md` of gideon-app.
//!
//! Every call carries the secret of the socket. That lets a program call, and is never a yes: `prepare` and `confirm` answer
//! `confirm_off`, and nothing here can approve a change.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{DefaultBodyLimit, Path, RawQuery, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::StreamExt;
use serde_json::{Value, json};

use super::shapes;
use crate::approvals::{AsShown, Looked, NotAnswered, Place, Status};
use crate::ebapi::Unread;
use crate::service::{returned_message, returned_remark};
use crate::state::{AppEvent, AppState, ClientApproval, now_ms};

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
    status: StatusCode,
    code: &'static str,
    message: String,
    reason: Option<&'static str>,
    /// As it is now, where that is known.
    proposal: Option<Value>,
}

type Answered = Result<Value, Refused>;

impl Refused {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            reason: None,
            proposal: None,
        }
    }

    fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }

    fn no_proposal() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "no_proposal",
            "Dit voorstel is er niet (meer).",
        )
    }

    /// Why an answer to a proposal did nothing, with the proposal as it is now.
    fn of(why: NotAnswered, state: &AppState, id: u64) -> Self {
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
    state.approvals.whole(id).map(|one| shapes::proposal(&one))
}

fn answer(answered: Answered) -> Response {
    let (status, mut body) = match answered {
        Ok(body) => (StatusCode::OK, body),
        Err(refused) => (
            refused.status,
            json!({
                "code": refused.code, "message": refused.message, "reason": refused.reason, "proposal": refused.proposal, "not_before": null
            }),
        ),
    };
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
    let whole = tokio::time::timeout(COMES_IN, axum::body::to_bytes(body, BODY));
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
fn query<const N: usize>(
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
fn number(id: Result<Path<String>, PathRejection>) -> Result<u64, Refused> {
    let Ok(Path(id)) = id else {
        return Err(Refused::no_proposal());
    };
    let number = id.parse::<u64>().ok();
    number
        .filter(|number| number.to_string() == id)
        .ok_or_else(Refused::no_proposal)
}

type Id = Result<Path<String>, PathRejection>;

/// The body of a call that takes one.
fn body<T: serde::de::DeserializeOwned>(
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
        let ways = [
            ("client", state.client_approval() != ClientApproval::Off),
            ("chat", state.chat_approval()),
        ];
        let ways: Vec<&str> = ways
            .iter()
            .filter(|(_, open)| *open)
            .map(|(way, _)| *way)
            .collect();
        json!({"waiting": state.approvals.count(), "ways": ways})
    }))
}

async fn proposals(State(state): State<Arc<AppState>>, RawQuery(given): RawQuery) -> Response {
    answer(query(given.as_deref(), []).map(|[]| {
        let all = state.approvals.open_whole();
        json!({"proposals": all.iter().map(shapes::proposal).collect::<Vec<_>>()})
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

/// Looks in e-Boekhouden whether a proposal is still so. It never signs in, and says nothing of the proposal it did not look at.
async fn look(State(state): State<Arc<AppState>>, id: Id, RawQuery(given): RawQuery) -> Response {
    let look = async {
        let [] = query(given.as_deref(), [])?;
        let id = number(id)?;
        let not_looked = |why: Unread| {
            let (reason, message) = match why {
                Unread::SignedOut => (
                    "signed_out",
                    "Dit bedrijf is niet ingelogd, dus of het nog klopt in e-Boekhouden is niet te zien.",
                ),
                Unread::Busy => (
                    "busy",
                    "EB MCP is nog bezig met nakijken of wacht op zijn beurt bij e-Boekhouden. Probeer het zo opnieuw.",
                ),
                Unread::NoAnswer => (
                    "no_answer",
                    "e-Boekhouden gaf geen bruikbaar antwoord, dus of het nog klopt is niet te zien.",
                ),
            };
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
        match tokio::time::timeout(LOOK, looked).await {
            Ok(Ok(Looked::Done)) => {}
            Ok(Ok(Looked::Not(why))) => return Err(not_looked(why)),
            // The runner is gone: the server is stopping.
            Ok(Err(_)) => return Err(not_looked(Unread::NoAnswer)),
            Err(_) => return Err(not_looked(Unread::Busy)),
        }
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

/// There is no yes over this socket.
async fn confirm_off() -> Response {
    answer(Err(Refused::new(
        StatusCode::FORBIDDEN,
        "confirm_off",
        "Akkoord geven vanuit Gideon staat uit.",
    )))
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
        .route("/history", get(history))
        .route("/prepare", post(confirm_off))
        .route("/confirm", post(confirm_off));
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
        .layer(DefaultBodyLimit::max(BODY))
        // Around everything, also a path there is not: who does not know the secret hears nothing of what there is.
        .layer(axum::middleware::from_fn_with_state(secret, allowed))
        .layer(axum::middleware::from_fn(heard_out))
        .with_state(state)
}
