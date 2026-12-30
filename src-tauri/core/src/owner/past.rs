//! What was booked before for the relation of a booking, for the owner to hold a proposal against (`before` in `docs/BOOKS.md` of
//! gideon-app). It decides nothing: it is no part of what is shown to be said yes to, and no yes says it.
//!
//! It takes up to four calls of the sixty a minute, so it is only read when the owner looks at a proposal or its card in the chat is asked for
//! (kaart.rs), and kept in memory until that one ends. Whatever is not sure is not said: without it a screen says nothing, and with something wrong the owner would lean on that.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};
use uuid::Uuid;

use super::shapes;
use crate::approvals::{Status, Whole};
use crate::state::AppState;
use crate::write::{Books, Soort};

/// How many are given.
const MOST: usize = 3;

/// Whose name the calls stand under in the request log, when the owner looks.
pub const OWNER: &str = "Gideon";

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
pub struct Pasts {
    found: Mutex<HashMap<u64, (Asked, Value)>>,
    /// How many changes went to e-Boekhouden.
    changes: AtomicU64,
}

impl Pasts {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, (Asked, Value)>> {
        self.found.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A change of this company was sent (`EbMcp::sending`, where every one passes). It can be the first mutation of a relation that was new, for which another one waits.
    pub fn changed(&self, account: Uuid) {
        self.changes.fetch_add(1, Ordering::SeqCst);
        self.lock()
            .retain(|_, (asked, past)| asked.account != account || past["new"] != true);
    }

    /// As the contract has it. Null when nobody looked, or that did not work.
    pub fn of(&self, whole: &Whole) -> Value {
        if whole.record.status != Status::Waiting {
            return Value::Null;
        }
        let all = self.lock();
        let found = all.get(&whole.record.proposal.id);
        let Some((asked, past)) = found.filter(|(asked, _)| Some(*asked) == Asked::of(whole))
        else {
            return Value::Null;
        };
        let mut past = past.clone();
        // A screen says the kind of an earlier one only when that is another. So one of the kind of this booking is called what this one
        // is called: "2 betaalde facturen" too. Money that came back is another kind than money that went, on either side. One that is
        // changed is called by its number.
        let mine = whole.facts.as_ref().and_then(|facts| facts.what.as_ref());
        let plain = asked.soort.in_a_list();
        // By its amounts: one that 0.17.0 kept has the word of e-Boekhouden whichever way it goes.
        let booking = whole
            .facts
            .as_ref()
            .and_then(|facts| facts.booking.as_ref());
        let goes_back =
            booking.is_some_and(|one| one.payments.iter().any(|paid| paid.amount.0 < 0));
        if let (None, false, Some(mine), Some(last)) =
            (asked.changes, goes_back, mine, past["last"].as_array_mut())
        {
            for one in last.iter_mut().filter(|one| one["what"] == plain) {
                one["what"] = json!(mine);
            }
        }
        past
    }

    /// `changes`: how many there were before it was read.
    fn keep(&self, state: &AppState, id: u64, found: (Asked, Value), changes: u64) {
        let mut all = self.lock();
        all.retain(|id, _| state.approvals.open_of(*id).is_some());
        if found.1["new"] == true && self.changes.load(Ordering::SeqCst) != changes {
            return;
        }
        all.insert(id, found);
    }

    pub fn forget(&self, id: u64) {
        self.lock().remove(&id);
    }
}

/// Reads it for a proposal that was just looked at, after what was there was forgotten. It does not sign in.
pub async fn read(state: &AppState, id: u64, client: &str) {
    let Some(asked) = state.approvals.whole(id).as_ref().and_then(Asked::of) else {
        return;
    };
    let changes = state.pasts.changes.load(Ordering::SeqCst);
    let found = crate::state::without_signing_in(last(state, asked, client)).await;
    if let Some((new, last)) = found {
        let past = json!({"new": new, "last": last});
        state.pasts.keep(state, id, (asked, past), changes);
    }
}

/// One line of the list of mutations.
struct Row {
    day: String,
    number: u64,
    total: i64,
}

/// Whether the relation has no mutation at all, and the last ones of the same kind, the newest first. `None` when it cannot be told.
///
/// Without a period in the query e-Boekhouden gives those of all years, from the first one on, also of one relation: so it was in two
/// administrations on 28 December 2026, over four years. So an empty list is one of a relation that is new.
async fn last(state: &AppState, asked: Asked, client: &str) -> Option<(bool, Vec<Value>)> {
    let query = crate::tools::mutations_of(asked.relation);
    let list = get(state, asked.account, "mutatie/gridtable", &query, client).await?;
    let list = crate::tools::named_rows(list);
    let none = list.get("rowCount").and_then(Value::as_u64) == Some(0);
    let list = list.get("data")?.as_array()?;
    // They come by their number and not by their day, so with a full page the newest can be missing.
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
        return Some((none && list.is_empty(), Vec::new()));
    }
    // The look read these a moment ago.
    let books = state.books_of(asked.account)?;
    let each = rows
        .iter()
        .map(|row| ledgers(state, asked.account, &books, row.number, client));
    let ledgers: Option<Vec<_>> = futures_util::future::join_all(each)
        .await
        .into_iter()
        .collect();
    let told = rows.iter().zip(ledgers?).map(|(row, (ledgers, goes_back))| {
        json!({
            "mutation": row.number,
            "day": row.day,
            // Below zero only the word of e-Boekhouden is true, as in `write::words_of_payment`.
            "what": if row.total < 0 || goes_back { asked.soort.naam() } else { asked.soort.in_a_list() },
            "total": row.total.to_string(),
            "ledgers": ledgers,
        })
    });
    Some((false, told.collect()))
}

/// What a mutation was booked on, each once, and whether something of it is below zero.
async fn ledgers(
    state: &AppState,
    account: Uuid,
    books: &Books,
    number: u64,
    client: &str,
) -> Option<(Vec<Value>, bool)> {
    let model = get(
        state,
        account,
        &format!("mutatie/nr/{number}/model"),
        &[],
        client,
    )
    .await?;
    let mut ids = Vec::new();
    let mut goes_back = false;
    for line in model.get("mutatieRegels")?.as_array()? {
        let id = line.get("tegenRekening")?.as_u64()?;
        goes_back |= line["bedrag"].as_f64().is_some_and(|amount| amount < 0.0);
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let ledgers = ids.into_iter().map(|id| shapes::ledger(&books.ledger(id)));
    Some((ledgers.collect(), goes_back))
}

async fn get(
    state: &AppState,
    account: Uuid,
    path: &str,
    query: &[(String, String)],
    client: &str,
) -> Option<Value> {
    let call = state.api_get(account, path, query, None, client).await;
    call.ok().then_some(call.json).flatten()
}
