//! What is the same for every yes the owner gives in Gideon (`crate::yes`): how a call of it is refused, and how what it is for is carried
//! out. And the calls that are about nothing else: `test`, the stop, and `resume`.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Value, json};

use super::api::{Answered, Refused, answer, body, query};
use super::tries::{How, Try};
use crate::state::{AppEvent, AppState, now_ms};
use crate::yes::{
    Draws, Ended, Form, Given, No, NotStopped, RESUME, ResumedBy, Says, Stopped, TEST, Taken, Yeses,
};

/// What the calls that are about the server itself are about.
const ITSELF: &str = "";

type Body = Result<Bytes, BytesRejection>;

impl From<No> for Refused {
    fn from(no: No) -> Refused {
        let (status, code) = no.code();
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut refused = Refused::new(status, code, no.says());
        refused.reason = no.reason();
        refused
    }
}

/// Runs what looks at the disk where it holds up no other call.
pub(super) async fn off<T: Send + 'static>(
    state: &AppState,
    work: impl FnOnce(&Yeses) -> T + Send + 'static,
) -> Result<T, Refused> {
    let yeses = state.yeses().cloned().ok_or(No::Off)?;
    let done = tokio::task::spawn_blocking(move || work(&yeses)).await;
    done.map_err(|_| {
        Refused::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Er ging iets mis in EB MCP.",
        )
    })
}

/// Which form of an action is prepared, when nothing is in the way: what every `prepare` asks first.
pub(super) async fn prepares(
    state: &AppState,
    forms: &'static [Form],
    draws: Body,
) -> Result<Form, Refused> {
    let draws: Draws = match draws {
        Ok(none) if none.is_empty() => Draws::default(),
        some => body(some)?,
    };
    prepares_with(state, forms, draws.draws).await
}

/// The same for a call that has more in its body.
pub(super) async fn prepares_with(
    state: &AppState,
    forms: &'static [Form],
    draws: Option<Vec<String>>,
) -> Result<Form, Refused> {
    let draws = Draws { draws };
    state.phone_draws(forms, &draws);
    if let Some(first) = forms.first() {
        off(state, |yeses| yeses.goes(*first)).await??;
    }
    Ok(Form::newest(forms, &draws)?)
}

/// Makes a statement and keeps it, as every `prepare` answers.
pub(super) async fn statement(state: &AppState, thing: &str, says: Says) -> Answered {
    let thing = thing.to_owned();
    let statement = off(state, move |yeses| yeses.keep(&thing, says)).await??;
    Ok(json!({"statement": statement}))
}

/// Whether a yes to this action is taken at all now: what every `confirm` asks first.
pub(super) async fn takes(state: &AppState, form: Form) -> Result<(), Refused> {
    Ok(off(state, move |yeses| yeses.takes(form)).await??)
}

/// Takes a yes, and carries out what it is for on a task of its own: the yes was given, so what comes of it is found out and written down
/// also when nobody waits for the answer. Whether a yes is taken at all is asked before anything that was given is looked at. Once the
/// ticket is gone nothing is refused any more, and what fell over is not known.
pub(super) async fn on_yes<Work>(
    state: &Arc<AppState>,
    form: Form,
    thing: &str,
    given: Body,
    work: impl FnOnce(Arc<AppState>, Taken) -> Work,
) -> Result<Option<Value>, Refused>
where
    Work: Future<Output = Value> + Send + 'static,
{
    takes(state, form).await?;
    let given: Given = body(given)?;
    let yeses = state.yeses().cloned().ok_or(No::Off)?;
    let taken = yeses.take(form.action, thing, given).await?;
    log::info!("a yes to {} was given on {}", form.action, taken.device);
    Ok(tokio::spawn(work(state.clone(), taken)).await.ok())
}

/// Reads the list of companies as it is on the disk at this moment, whoever changed it last.
pub(super) async fn read_again(state: &Arc<AppState>) -> Result<(), Refused> {
    let reads = state.clone();
    let read = tokio::task::spawn_blocking(move || reads.read_accounts_again()).await;
    read.unwrap_or_else(|e| Err(e.to_string())).map_err(|why| {
        log::error!("the list of accounts could not be read again: {why}");
        Refused::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "EB MCP kan de lijst met bedrijven niet lezen.",
        )
    })
}

/// Carries out a yes to a company, off the threads that serve calls: that it begins is written down first, and what came of it after.
pub(super) async fn tried(
    state: &Arc<AppState>,
    taken: Taken,
    work: impl FnOnce(&Taken) -> Ended + Send + 'static,
) -> (Ended, How) {
    let not = Ended::not_done("other");
    let Some(tries) = state.tries().cloned() else {
        return (not, How::one(not));
    };
    let ticket = taken.ticket.clone();
    let begins = Try {
        ticket: ticket.clone(),
        action: taken.form().action.to_owned(),
        device: taken.device.clone(),
        at: now_ms() / 1000,
        since: None,
        ids: Vec::new(),
        versions: Vec::new(),
        ended: None,
    };
    let (begun, all) = (tries.clone(), state.clone());
    let begun = tokio::task::spawn_blocking(move || begun.begin(begins, all.believed_s())).await;
    if let Err(why) = begun.unwrap_or_else(|e| Err(e.to_string())) {
        log::error!("a yes was not carried out, since it could not be written down: {why}");
        return (not, How::one(not));
    }
    let done = tokio::task::spawn_blocking(move || work(&taken)).await;
    let ended = done.unwrap_or(Ended::NOT_KNOWN);
    let how = How::one(ended);
    super::booking::ends(tries, ticket, how.clone()).await;
    (ended, how)
}

fn outcome(ended: Option<Value>) -> Value {
    ended.unwrap_or_else(|| Ended::NOT_KNOWN.body())
}

fn test(form: Form) -> Says {
    Says {
        form,
        about: json!({}),
        mark: None,
    }
}

/// A yes that does nothing, to try whether one works.
pub(super) async fn prepare_test(
    State(state): State<Arc<AppState>>,
    RawQuery(given): RawQuery,
    draws: Body,
) -> Response {
    let prepare = async {
        let [] = query(given.as_deref(), [])?;
        let form = prepares(&state, &[TEST], draws).await?;
        statement(&state, ITSELF, test(form)).await
    };
    answer(prepare.await)
}

pub(super) async fn confirm_test(State(state): State<Arc<AppState>>, given: Body) -> Response {
    let tried = async |state: Arc<AppState>, taken: Taken| {
        let still = off(&state, move |yeses| {
            yeses.still(&taken, &test(taken.form()))
        });
        match still.await {
            Ok(Ok(())) => Ended::DONE,
            Ok(Err(lost)) => Ended::not_done(lost.word()),
            Err(_) => Ended::NOT_KNOWN,
        }
        .body()
    };
    answer(
        on_yes(&state, TEST, ITSELF, given, tried)
            .await
            .map(outcome),
    )
}

/// Lets nothing go out any more, and takes no yes, until that is taken back. Always, whether a yes is taken here or not.
pub(super) async fn stop(
    State(state): State<Arc<AppState>>,
    RawQuery(given): RawQuery,
) -> Response {
    let stop = async {
        let [] = query(given.as_deref(), [])?;
        let (at, by) = off(&state, |yeses| (yeses.stop(), yeses.resumed_by())).await?;
        // Also when it is not on the disk: from here on nothing leaves.
        let _ = state.events.send(AppEvent::ApprovalsChanged);
        let at = at.map_err(|why| {
            log::error!("a stop was not written down: {why}");
            Refused::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Het stoppen kon niet op de schijf worden gezet. Zolang EB MCP draait gaat er niets uit, maar na een herstart misschien wel. Stop nog een keer.",
            )
        })?;
        log::warn!("EB MCP was told to stop in Gideon");
        Ok(json!({"stopped_at": at.map(crate::yes::stamp), "resumes": by.word()}))
    };
    answer(stop.await)
}

/// What a yes to go on after a stop is asked for.
pub(super) async fn prepare_resume(
    State(state): State<Arc<AppState>>,
    RawQuery(given): RawQuery,
    draws: Body,
) -> Response {
    let prepare = async {
        let [] = query(given.as_deref(), [])?;
        let form = prepares(&state, &[RESUME], draws).await?;
        let (says, by) = off(&state, move |yeses| {
            (yeses.resumes(form), yeses.resumed_by())
        })
        .await?;
        let by_the_server = |why: &str| Refused::new(StatusCode::FORBIDDEN, "stopped", why);
        let says = says.map_err(|why| match why {
            NotStopped::Goes => {
                Refused::new(StatusCode::CONFLICT, "not_stopped", "EB MCP is niet gestopt.")
            }
            NotStopped::NotKnown => by_the_server(
                "EB MCP kan niet lezen of het gestopt is, en houdt het daarom op gestopt. De beheerder heft dat op met eb-mcp-server resume.",
            ),
        })?;
        // Before his finger, and not after it.
        if by == ResumedBy::Server {
            return Err(by_the_server(
                "Het programma dat een akkoord nakijkt staat niet op deze computer, of is er niet te vertrouwen. De beheerder heft het stoppen op met eb-mcp-server resume.",
            ));
        }
        statement(&state, ITSELF, says).await
    };
    answer(prepare.await)
}

pub(super) async fn confirm_resume(State(state): State<Arc<AppState>>, given: Body) -> Response {
    let go_on = async |state: Arc<AppState>, taken: Taken| {
        let ended = off(&state, move |yeses| yeses.resume(&taken)).await;
        ended.unwrap_or(Ended::NOT_KNOWN).body()
    };
    answer(
        on_yes(&state, RESUME, ITSELF, given, go_on)
            .await
            .map(outcome),
    )
}

/// How the yeses stand, for the status. A stop that cannot be read has no moment, and is one all the same.
pub(super) fn status(state: &AppState) -> Value {
    let yeses = state.yeses();
    let stopped = yeses.map_or(Stopped::No, |yeses| yeses.stopped());
    let at = match stopped {
        Stopped::At(at) => Some(crate::yes::stamp(at)),
        Stopped::No | Stopped::Damaged | Stopped::NotKnown => None,
    };
    let by = yeses.map_or(ResumedBy::Server, |yeses| yeses.resumed_by());
    json!({
        "on": yeses.is_some_and(|yeses| yeses.on()),
        // A yes to more for agents in a company, that has a switch of its own.
        "rights": yeses.is_some_and(|yeses| yeses.takes(super::right::RIGHT).is_ok()),
        "stopped": stopped.holds(),
        "stopped_at": at,
        "kept": yeses.is_none_or(|yeses| yeses.is_kept()),
        // This version can be stopped at any time.
        "stops": "always",
        "resumes": by.word(),
    })
}
