//! What was booked before for the relation of a booking, for the owner to hold a proposal against (`before` in `docs/BOOKS.md` of
//! gideon-app). It decides nothing: it is no part of what is shown to be said yes to, and no yes says it.
//!
//! It takes up to four calls of the sixty a minute, so it is only read when the owner looks at a proposal, and kept in memory until that
//! one ends. Whatever is not sure is not said: without it a screen says nothing, and with something wrong the owner would lean on that.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{Value, json};
use uuid::Uuid;

use super::shapes;
use crate::approvals::{Status, Whole};
use crate::state::AppState;
use crate::write::{Books, Soort};

/// How many are given.
const MOST: usize = 3;

/// Whose name the calls stand under in the request log.
const CLIENT: &str = "Gideon";

/// What it is asked for. Another version of a proposal that is about the same keeps what was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    account: Uuid,
    relation: u64,
    soort: Soort,
    /// The mutation the proposal changes: that one is no earlier one.
    changes: Option<u64>,
}

impl Asked {
    /// `None` for what is no booking of one relation.
    fn of(whole: &Whole) -> Option<Self> {
        let booking = whole.facts.as_ref()?.booking.as_ref()?;
        Some(Self {
            account: whole.record.proposal.account_id,
            relation: booking.relation.as_ref()?.id,
            soort: whole.soort?,
            changes: whole.changes,
        })
    }
}

/// What was found, by the number of the proposal.
#[derive(Default)]
pub struct Pasts(Mutex<HashMap<u64, (Asked, Value)>>);

impl Pasts {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, (Asked, Value)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// As the contract has it. Null when nobody looked, or that did not work.
    pub fn of(&self, whole: &Whole) -> Value {
        if whole.record.status != Status::Waiting {
            return Value::Null;
        }
        let all = self.lock();
        let found = all.get(&whole.record.proposal.id);
        found
            .filter(|(asked, _)| Some(*asked) == Asked::of(whole))
            .map_or(Value::Null, |(_, past)| past.clone())
    }

    fn keep(&self, state: &AppState, id: u64, found: Option<(Asked, Value)>) {
        let mut all = self.lock();
        all.retain(|id, _| state.approvals.open_of(*id).is_some());
        match found {
            Some(found) => all.insert(id, found),
            None => all.remove(&id),
        };
    }
}

/// Reads it for a proposal that was just looked at. It does not sign in.
pub async fn read(state: &AppState, id: u64) {
    let Some(asked) = state.approvals.whole(id).as_ref().and_then(Asked::of) else {
        return;
    };
    // Nothing of an earlier look stays when this one breaks off.
    state.pasts.keep(state, id, None);
    let found = crate::state::without_signing_in(last(state, asked)).await;
    if let Some(last) = found {
        // Whether there is really nothing cannot be told from an empty list: nobody knows whether e-Boekhouden keeps it to a period.
        let past = json!({"new": false, "last": last});
        state.pasts.keep(state, id, Some((asked, past)));
    }
}

/// One line of the list of mutations.
struct Row {
    day: String,
    number: u64,
    total: i64,
}

/// The last ones of the same kind, the newest first. `None` when it cannot be told.
async fn last(state: &AppState, asked: Asked) -> Option<Vec<Value>> {
    let query = crate::tools::mutations_of(asked.relation);
    let list = get(state, asked.account, "mutatie/gridtable", &query).await?;
    let list = crate::tools::named_rows(list);
    let list = list.get("data")?.as_array()?;
    // In which order they come is not known, so with a full page the newest can be missing.
    if list.len() >= crate::tools::MAX_ROWS as usize {
        return None;
    }
    let mut rows = Vec::new();
    for row in list {
        let number = row.get("mutatieNr")?.as_u64()?;
        let same = row.get("soortValue")?.as_u64()? == u64::from(asked.soort.nr());
        if !same || Some(number) == asked.changes {
            continue;
        }
        rows.push(Row {
            day: row.get("datum")?.as_str()?.get(..10)?.to_owned(),
            number,
            total: crate::cents::of(row.get("bedrag")?)?,
        });
    }
    rows.sort_by(|a, b| (&b.day, b.number).cmp(&(&a.day, a.number)));
    rows.truncate(MOST);
    if rows.is_empty() {
        return Some(Vec::new());
    }
    // The look read these a moment ago.
    let books = state.books_of(asked.account)?;
    let each = rows
        .iter()
        .map(|row| ledgers(state, asked.account, &books, row.number));
    let ledgers: Option<Vec<_>> = futures_util::future::join_all(each)
        .await
        .into_iter()
        .collect();
    let told = rows.iter().zip(ledgers?).map(|(row, ledgers)| {
        json!({
            "mutation": row.number,
            "day": row.day,
            "what": asked.soort.naam(),
            "total": row.total.to_string(),
            "ledgers": ledgers,
        })
    });
    Some(told.collect())
}

/// What a mutation was booked on, each once.
async fn ledgers(
    state: &AppState,
    account: Uuid,
    books: &Books,
    number: u64,
) -> Option<Vec<Value>> {
    let model = get(state, account, &format!("mutatie/nr/{number}/model"), &[]).await?;
    let mut ids = Vec::new();
    for line in model.get("mutatieRegels")?.as_array()? {
        let id = line.get("tegenRekening")?.as_u64()?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Some(
        ids.into_iter()
            .map(|id| shapes::ledger(&books.ledger(id)))
            .collect(),
    )
}

async fn get(
    state: &AppState,
    account: Uuid,
    path: &str,
    query: &[(String, String)],
) -> Option<Value> {
    let call = state.api_get(account, path, query, None, CLIENT).await;
    call.ok().then_some(call.json).flatten()
}
