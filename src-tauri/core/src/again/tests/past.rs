//! What a warning leads to, how a yes can be given to one proposal, and what was booked before for its relation.

use super::socket::Open;
use super::*;
use crate::approvals::Status;

/// The answer of e-Boekhouden to a list of mutations, with the day, the number, the kind and the amount of each.
fn mutations(rows: &[(&str, u64, u64, f64)]) -> Value {
    let row = |(day, number, soort, amount): &(&str, u64, u64, f64)| {
        json!([
            number * 10,
            number,
            format!("{day}T00:00:00"),
            amount,
            soort
        ])
    };
    day(rows.iter().map(row).collect())
}

fn booked_on(ledgers: &[u64]) -> Value {
    let line = |id: &u64| json!({"tegenRekening": id, "btwCode": "GEEN", "bedrag": 1.0});
    json!({"mutatie": {"soort": 1}, "mutatieRegels": ledgers.iter().map(line).collect::<Vec<_>>()})
}

/// An invoice of relation 812 waits, and four of the same kind were booked before, among other things.
async fn with_a_past() -> (Open, u64) {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", super::facts::wood())
        .await
        .id();
    // In no order, for nobody knows in which they come.
    let list = mutations(&[
        ("2026-09-17", 799, 1, 405.35),
        ("2026-11-19", 871, 1, 964.12),
        ("2026-11-30", 880, 4, 964.12),
        ("2026-08-02", 702, 1, 10.0),
        ("2026-10-22", 842, 1, 1318.9),
        ("2026-10-22", 840, 1, 77.0),
    ]);
    fake.answer("GET mutatie/gridtable", list);
    let ledgers = ledger_ids(&fake);
    fake.answer(
        "GET mutatie/nr/871/model",
        booked_on(&[ledgers.0, ledgers.0]),
    );
    fake.answer(
        "GET mutatie/nr/842/model",
        booked_on(&[ledgers.0, ledgers.1]),
    );
    fake.answer("GET mutatie/nr/840/model", booked_on(&[ledgers.1]));
    (Open::new(fake).await, id)
}

/// The ids of ledger 7010 and 4610 in what the stand-in gives.
fn ledger_ids(fake: &Fake) -> (u64, u64) {
    let all = fake.answers.lock().unwrap()["GET grootboekrekening/gridtable"].clone();
    let of = |code: &str| {
        let rows = all["data"].as_array().unwrap();
        rows.iter().find(|row| row[1] == code).unwrap()[0]
            .as_u64()
            .unwrap()
    };
    (of("7010"), of("4610"))
}

impl Open {
    async fn looked(&self, id: u64) -> Value {
        let said = self.call("POST", &format!("/proposals/{id}/look")).await;
        assert_eq!(said.status, 200, "{}", said.json());
        said.json()["proposal"].clone()
    }
}

/// The last three of the same kind, the newest first, with four calls and only when the owner looks.
#[tokio::test]
async fn what_was_booked_before_is_there_after_a_look() {
    let (open, id) = with_a_past().await;
    let one = open.proposal(id).await;
    assert_eq!(one["before"], Value::Null, "nobody looked");
    let lists = || {
        let asked = open.fake.asked.lock().unwrap();
        let of_it = |a: &&String| a.contains("mutatie/gridtable") || a.contains("/model");
        asked.iter().filter(of_it).count()
    };
    assert_eq!(lists(), 0, "and it cost nothing");
    let looked = open.looked(id).await;
    let materials = json!({"code": "7010", "name": "Inkoop materialen"});
    let freight = json!({"code": "4610", "name": "Vrachtkosten"});
    let booked = |number: u64, day: &str, total: &str, ledgers: Value| json!({"mutation": number, "day": day, "what": "Factuur ontvangen", "total": total, "ledgers": ledgers});
    let last = json!([
        booked(871, "2026-11-19", "96412", json!([materials])),
        booked(842, "2026-10-22", "131890", json!([materials, freight])),
        booked(840, "2026-10-22", "7700", json!([freight])),
    ]);
    assert_eq!(looked["before"], json!({"new": false, "last": last}));
    assert_eq!(lists(), 4);
    super::socket::same_shape(
        &looked,
        &super::socket::example("proposal-booking"),
        "looked",
    );
    // It is of that relation, and a call of the owner.
    let log = open.fake.state.log.export_entries();
    let query = log.iter().find_map(|entry| match entry {
        crate::reqlog::Entry::Eb(e) if e.path == "mutatie/gridtable" => {
            Some((e.query.clone(), e.client.clone()))
        }
        _ => None,
    });
    let (query, client) = query.unwrap();
    assert!(
        query.contains(&("relatieId".to_owned(), "812".to_owned())),
        "{query:?}"
    );
    assert_eq!(client, "Gideon");
    // Nothing of the proposal is another by it, and it stays until something is looked at again.
    assert_eq!(
        (&looked["version"], &looked["shown"]),
        (&one["version"], &one["shown"])
    );
    assert_eq!(open.proposal(id).await, looked);
    assert_eq!(open.get("/proposals").await["proposals"][0], looked);
    // A yes says nothing of it.
    let whole = open.fake.state.approvals.whole(id).unwrap();
    assert!(!format!("{whole:?}").contains("131890"));
    // It ended: then it is nothing to hold it against any more.
    assert!(open.fake.state.approvals.decide(id, false, now_ms()));
    assert_eq!(open.proposal(id).await["before"], Value::Null);
}

/// Whatever is not sure is not said, and what an earlier look found does not stay.
#[tokio::test]
async fn what_cannot_be_told_of_before_is_null() {
    let (open, id) = with_a_past().await;
    let good = open.fake.answers.lock().unwrap()["GET mutatie/gridtable"].clone();
    let full: Vec<_> = (0..200).map(|n| ("2026-10-22", 1000 + n, 1, 1.0)).collect();
    // Those that would be the last three can be read: it is null for the page being full.
    let ledgers = ledger_ids(&open.fake);
    for number in 1197..1200 {
        let key = format!("GET mutatie/nr/{number}/model");
        open.fake.answer(&key, booked_on(&[ledgers.0]));
    }
    open.fake
        .answer("GET mutatie/gridtable", mutations(&full[1..]));
    let last = open.looked(id).await["before"]["last"].clone();
    assert_eq!(last[0]["mutation"], 1199, "one less is no full page");
    open.fake.answer("GET mutatie/gridtable", good.clone());
    let mut no_kind = good.clone();
    no_kind["colMetadata"][4]["name"] = json!("iets");
    for (key, wrong) in [
        ("GET mutatie/gridtable", json!({"__status": 500})),
        ("GET mutatie/gridtable", mutations(&full)),
        ("GET mutatie/gridtable", json!("?")),
        ("GET mutatie/gridtable", no_kind),
        ("GET mutatie/nr/842/model", json!({"__status": 500})),
        ("GET mutatie/nr/842/model", json!({"mutatie": {}})),
    ] {
        assert_ne!(open.looked(id).await["before"], Value::Null);
        let right = open.fake.answers.lock().unwrap()[key].clone();
        open.fake.answer(key, wrong.clone());
        let looked = open.looked(id).await;
        assert_eq!(looked["before"], Value::Null, "{key}: {wrong}");
        assert_eq!(looked["state"], "waiting");
        open.fake.answer(key, right);
    }
    // Nor is it there when the look itself does not succeed.
    assert_ne!(open.looked(id).await["before"], Value::Null);
    let right = open.fake.answers.lock().unwrap()["GET btwinfo/all"].clone();
    open.fake
        .answer("GET btwinfo/all", json!({"__status": 500}));
    let said = open.call("POST", &format!("/proposals/{id}/look")).await;
    assert_eq!(said.refused(), super::socket::is(409, "not_looked"));
    assert_eq!(said.json()["proposal"]["before"], Value::Null);
    assert_eq!(open.proposal(id).await["before"], Value::Null);
    open.fake.answer("GET btwinfo/all", right);
    // Nothing of this kind, but something of another: it is not new. New is a relation without any, and only when the list says so itself.
    let paid = mutations(&[("2026-11-30", 880, 4, 964.12)]);
    let mut no_count = mutations(&[]);
    no_count["rowCount"] = Value::Null;
    // It says that there are none, and gives one.
    let mut odd = paid.clone();
    odd["rowCount"] = json!(0);
    for (list, new) in [
        (paid, false),
        (no_count, false),
        (odd, false),
        (mutations(&[]), true),
    ] {
        open.fake.answer("GET mutatie/gridtable", list);
        assert_eq!(
            open.looked(id).await["before"],
            json!({"new": new, "last": []})
        );
    }
}

/// Gideon names the kind of an earlier one only when that is another than the one that is asked for, and holds the two words against each
/// other. One that is changed is called by its number, so there each says its own.
#[tokio::test]
async fn an_earlier_payment_is_called_what_this_one_is() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let call = json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010",
        "betalingen": [{"relatie_id": 812, "factuur": "HE-26-4417", "bedrag": 1284.29}, {"relatie_id": 812, "factuur": "HE-26-4390", "bedrag": 500}]
    });
    let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
    fake.answer(
        "GET mutatie/gridtable",
        mutations(&[
            ("2026-11-30", 880, 4, 964.12),
            ("2026-11-20", 871, 4, -20.0),
            ("2026-11-10", 860, 4, 90.0),
        ]),
    );
    for number in [880, 871] {
        fake.answer(&format!("GET mutatie/nr/{number}/model"), booked_on(&[16]));
    }
    // A credit note goes off this one.
    fake.answer(
        "GET mutatie/nr/860/model",
        json!({"mutatie": {"soort": 4}, "mutatieRegels": [{"tegenRekening": 16, "btwCode": "GEEN", "bedrag": 100.0}, {"tegenRekening": 16, "btwCode": "GEEN", "bedrag": -10.0}]}),
    );
    let open = Open::new(fake).await;
    let looked = open.looked(id).await;
    assert_eq!(looked["what"], "2 betaalde facturen");
    let said = |looked: &Value| -> Vec<Value> {
        let last = looked["before"]["last"].as_array().unwrap();
        last.iter().map(|one| one["what"].clone()).collect()
    };
    let back = json!("Factuurbetaling verstuurd");
    assert_eq!(
        said(&looked),
        [looked["what"].clone(), back.clone(), back.clone()]
    );
    // And beside money that comes back those are of its kind, and the first is not.
    let call = json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010",
        "betalingen": [{"relatie_id": 812, "factuur": "HE-26-4400", "bedrag": -5}]
    });
    let talk = open.fake.talk().await;
    let id = talk.call("mutatie_toevoegen", call).await.id();
    let looked = open.looked(id).await;
    assert_eq!(looked["what"], back);
    assert_eq!(
        said(&looked),
        [json!("Betaalde factuur"), back.clone(), back]
    );
}

/// Beside a change of a mutation, which is called by its number, each has the word of its own.
#[tokio::test]
async fn beside_a_change_an_earlier_payment_is_called_what_it_is_itself() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 4, "datum": "2026-12-01T00:00:00", "rekening": 11, "omschrijving": "Hout", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 16, "btwCode": "GEEN", "bedrag": 100.0, "openPostModel": {"relatieId": 812, "factuurNummer": "HE-26-4417"}}]
        }),
    );
    let call = json!({"nr": 3908, "omschrijving": "Vuren"});
    let id = fake.talk().await.call("mutatie_wijzigen", call).await.id();
    // The one that is changed is no earlier one.
    fake.answer(
        "GET mutatie/gridtable",
        mutations(&[
            ("2026-12-01", 3908, 4, 100.0),
            ("2026-11-30", 880, 4, 964.12),
            ("2026-11-20", 871, 4, -20.0),
        ]),
    );
    for number in [880, 871] {
        fake.answer(&format!("GET mutatie/nr/{number}/model"), booked_on(&[16]));
    }
    let open = Open::new(fake).await;
    let looked = open.looked(id).await;
    assert_eq!(looked["what"], "Mutatie 3908 wijzigen");
    let last = looked["before"]["last"].as_array().unwrap();
    let said: Vec<_> = last
        .iter()
        .map(|one| (&one["mutation"], &one["what"]))
        .collect();
    assert_eq!(
        said,
        [
            (&json!(880), &json!("Betaalde factuur")),
            (&json!(871), &json!("Factuurbetaling verstuurd"))
        ]
    );
}

/// Two wait for a relation that is new. With the first one booked it is not new any more, and until somebody looks nothing is said.
#[tokio::test]
async fn a_relation_is_not_new_any_more_after_the_first_booking() {
    let (open, first) = with_a_past().await;
    let mut other = super::facts::wood();
    other["factuur"] = json!("HE-26-4418");
    let talk = open.fake.talk().await;
    let second = talk.call("mutatie_toevoegen", other).await.id();
    open.fake.answer("GET mutatie/gridtable", mutations(&[]));
    for id in [first, second] {
        assert_eq!(open.looked(id).await["before"]["new"], true);
    }
    assert_eq!(open.proposal(second).await["before"]["new"], true);
    assert!(open.fake.state.approvals.decide(first, true, now_ms()));
    open.fake.ended(first).await;
    assert_eq!(open.fake.sent().len(), 1);
    assert_eq!(open.proposal(second).await["before"], Value::Null);
    // Invoices of subscriptions go another way, over the hub, and can be booked at once.
    let mut ledgers = open.fake.answers.lock().unwrap()["GET grootboekrekening/gridtable"].clone();
    let debtors = json!([13, "1300", "Debiteuren", "Debiteuren", false]);
    ledgers["data"].as_array_mut().unwrap().push(debtors);
    ledgers["rowCount"] = json!(ledgers["data"].as_array().unwrap().len());
    open.fake.answer("GET grootboekrekening/gridtable", ledgers);
    let columns = [
        "id",
        "nummer",
        "relatie",
        "relatieId",
        "bedragExcl",
        "bedragIncl",
        "totaal",
        "startDatum",
        "expiratieDatum",
        "eindDatum",
        "per",
    ];
    let one = json!([[
        1,
        "Hosting",
        "De Eik",
        3,
        12.5,
        15.13,
        15.13,
        "2025-01-01T00:00:00",
        "2026-01-01T00:00:00",
        null,
        "Jaar"
    ]]);
    open.fake
        .answer("GET abonnement/gridtable", grid(&columns, one));
    open.fake.answer(
        "GET factuur/expiredabonnementencount",
        json!({"expired": 1}),
    );
    open.fake
        .answer("GET abonnement/1", json!({"id": 1, "relatieId": 3}));
    let all = talk.call("abonnementen_factureren", json!({})).await;
    assert!(!all.error, "{}", all.text);
    assert_eq!(open.looked(second).await["before"]["new"], true);
    assert!(open.fake.state.approvals.decide(all.id(), true, now_ms()));
    // The stand-in has no hub, so nothing was handed over and it waits again. That it was tried is enough: whoever sends cannot know more.
    waits_again(&open, all.id()).await;
    let tried = "POST hub/factuur/abonnementenfactureren/negotiate";
    assert!(open.fake.asked.lock().unwrap().iter().any(|a| a == tried));
    assert_eq!(open.proposal(second).await["before"], Value::Null);
    // What was booked before stays: it is as true as it was.
    open.fake.answer(
        "GET mutatie/gridtable",
        mutations(&[("2026-10-22", 840, 1, 77.0)]),
    );
    assert_eq!(open.looked(second).await["before"]["new"], false);
    open.fake.state.pasts.changed(open.fake.account.id);
    assert_eq!(open.proposal(second).await["before"]["new"], false);
}

/// Another proposal is about no relation, or changes one of those mutations itself.
#[tokio::test]
async fn before_is_of_one_relation_and_without_the_mutation_itself() {
    let (open, _) = with_a_past().await;
    let talk = open.fake.talk().await;
    let ledgers = ledger_ids(&open.fake);
    let bank = talk.call("mutatie_toevoegen", booking()).await;
    if !bank.error {
        assert_eq!(open.looked(bank.id()).await["before"], Value::Null);
    }
    let of = open.fake.answers.lock().unwrap()["GET grootboekrekening/gridtable"].clone();
    let creditors = of["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[1] == "1600")
        .unwrap()[0]
        .clone();
    open.fake.answer(
        "GET mutatie/nr/871/model",
        json!({
            "mutatie": {"nr": 871, "soort": 1, "datum": "2026-11-19T00:00:00", "rekening": creditors, "relatieId": 812, "factuur": "HE-1", "termijn": 30, "omschrijving": "Hout", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": ledgers.0, "btwCode": "GEEN", "bedrag": 964.12}]
        }),
    );
    open.fake
        .answer("GET mutatie/nr/799/model", booked_on(&[ledgers.0]));
    let said = talk
        .call(
            "mutatie_wijzigen",
            json!({"nr": 871, "omschrijving": "Hout en verf"}),
        )
        .await;
    assert!(!said.error, "{}", said.text);
    let id = said.id();
    let looked = open.looked(id).await;
    let numbers = looked["before"]["last"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["mutation"].clone());
    assert_eq!(numbers.collect::<Vec<_>>(), [842, 840, 799], "{looked}");
    // A yes finds it to be of another relation by now. What was read is of the one before.
    let mut model = open.fake.answers.lock().unwrap()["GET mutatie/nr/871/model"].clone();
    model["mutatie"]["relatieId"] = json!(900);
    open.fake.answer("GET mutatie/nr/871/model", model);
    let approvals = &open.fake.state.approvals;
    assert_eq!(approvals.approve_shown(id, 1, now_ms()), Ok(()));
    waits_again(&open, id).await;
    let one = open.proposal(id).await;
    assert_eq!((&one["version"], &one["before"]), (&json!(2), &Value::Null));
}

/// Until what had a yes waits again.
async fn waits_again(open: &Open, id: u64) {
    for _ in 0..500 {
        if open.fake.state.approvals.get(id).unwrap().record.status == Status::Waiting {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("proposal {id} does not wait again");
}

/// Reading it signs nobody in, and takes no longer than what the look left of its time.
#[tokio::test]
async fn reading_what_was_before_starts_nothing_and_ends_in_time() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (open, id) = with_a_past().await;
    let good = open.fake.answers.lock().unwrap()["GET mutatie/gridtable"].clone();
    let state = &open.fake.state;
    *state.look_wait.lock().unwrap() = Some(Duration::from_millis(700));
    open.fake
        .answer("GET mutatie/gridtable", json!({"__wait": true}));
    let began = std::time::Instant::now();
    let looked = open.looked(id).await;
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(
        (&looked["before"], &looked["state"]),
        (&Value::Null, &json!("waiting"))
    );
    *state.look_wait.lock().unwrap() = None;
    open.fake.go_on.add_permits(9);
    open.fake.answer("GET mutatie/gridtable", good);
    assert_ne!(open.looked(id).await["before"], Value::Null);

    let sign_ins = Arc::new(AtomicUsize::new(0));
    state.on_sign_in({
        let sign_ins = sign_ins.clone();
        move |_| {
            sign_ins.fetch_add(1, Ordering::SeqCst);
        }
    });
    open.fake
        .answer("GET mutatie/gridtable", json!({"__status": 401}));
    assert_eq!(open.looked(id).await["before"], Value::Null);
    assert_eq!(
        state.signed_in(open.fake.account.id),
        crate::state::SignedIn::Expired
    );
    assert_eq!(sign_ins.load(Ordering::SeqCst), 0);
}

/// The payment of an invoice that waits itself.
pub(super) fn payment() -> Value {
    json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010", "omschrijving": "Hout",
        "betalingen": [{"relatie_id": 812, "factuur": " he-26-4417", "bedrag": 1284.29}]
    })
}

fn invoice_waits(one: &Value) -> Vec<Value> {
    let all = one["warnings"].as_array().unwrap().iter();
    all.filter(|one| one["kind"] == "invoice_waits")
        .cloned()
        .collect()
}

/// It names the invoice that has to be booked first, by a number that can be opened.
#[tokio::test]
async fn a_payment_says_that_its_invoice_still_waits() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let invoice = talk
        .call("mutatie_toevoegen", super::facts::wood())
        .await
        .id();
    let id = talk.call("mutatie_toevoegen", payment()).await.id();
    // The same number of another relation is another invoice.
    let mut other = payment();
    other["betalingen"][0]["relatie_id"] = json!(900);
    other["omschrijving"] = json!("Brood");
    let other = talk.call("mutatie_toevoegen", other).await.id();
    let open = Open::new(fake).await;
    let one = open.proposal(id).await;
    let warning = json!({
        "kind": "invoice_waits", "mutation": null, "proposals": [invoice.to_string()],
        "text": format!("eerst moet voorstel {invoice} geboekt zijn, dat is factuur «HE-26-4417»")
    });
    assert_eq!(invoice_waits(&one), std::slice::from_ref(&warning));
    let words = one["words"].as_array().unwrap();
    assert!(words.iter().any(|word| word["value"] == warning["text"]));
    assert!(invoice_waits(&open.proposal(other).await).is_empty());
    assert!(invoice_waits(&open.proposal(invoice).await).is_empty());
    let later = open.fake.killed_and_started().await;

    // Who gives the invoice its yes and then the payment did the last one knowing the first: that is no other version.
    let state = &open.fake.state;
    assert!(state.approvals.decide(invoice, true, now_ms()));
    open.fake.ended(invoice).await;
    let after = open.proposal(id).await;
    assert_eq!(
        (&after["version"], &after["shown"]),
        (&one["version"], &one["shown"])
    );
    // Who looks sees how it is by now, and that is one.
    let looked = open.looked(id).await;
    assert!(invoice_waits(&looked).is_empty(), "{looked}");
    assert_eq!(looked["version"], 2);
    assert_eq!(state.approvals.approve_shown(id, 2, now_ms()), Ok(()));
    open.fake.ended(id).await;
    assert_eq!(open.fake.sent().len(), 2);

    // It outlives the program.
    let again = Open::new(later).await;
    assert_eq!(
        invoice_waits(&again.proposal(id).await),
        std::slice::from_ref(&warning)
    );
    assert_eq!(again.proposal(id).await["version"], one["version"]);
    // Refused: then the payment is for an invoice nobody books, and that is another version at once.
    let state = &again.fake.state;
    assert!(state.approvals.decide(invoice, false, now_ms()));
    let after = again.proposal(id).await;
    assert_eq!(after["version"], 2);
    assert!(invoice_waits(&after).is_empty());
}

/// Which invoice a payment is for is the same question here as where the payment is held against what is open (`write::same_invoice`).
#[tokio::test]
async fn an_invoice_that_waits_is_known_by_its_number_as_an_open_one_is() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let mut invoice = super::facts::wood();
    invoice["factuur"] = json!("\u{c9}-1f");
    talk.call("mutatie_toevoegen", invoice).await.id();
    let mut ids = Vec::new();
    for (number, waits) in [(" \u{c9}-1F ", 1), ("\u{e9}-1f", 0)] {
        let mut payment = payment();
        payment["betalingen"][0]["factuur"] = json!(number);
        payment["omschrijving"] = json!(number.trim());
        ids.push((talk.call("mutatie_toevoegen", payment).await.id(), waits));
    }
    let open = Open::new(fake).await;
    for (id, waits) in ids {
        assert_eq!(invoice_waits(&open.proposal(id).await).len(), waits);
    }
}

/// Only an invoice of the same company that is to be booked, and of the kind that this payment is for.
#[tokio::test]
async fn no_other_proposal_counts_as_the_invoice() {
    let (open, waits) = with_a_past().await;
    let fake = &open.fake;
    let talk = fake.talk().await;
    let paid = async |company: Option<&str>, invoice: &str, soort: &str| {
        let mut call = payment();
        call["betalingen"][0]["factuur"] = json!(invoice);
        call["soort"] = json!(soort);
        call["omschrijving"] = json!(format!("{soort} {invoice}"));
        if let Some(company) = company {
            call["account"] = json!(company);
        }
        let said = talk.call("mutatie_toevoegen", call).await;
        assert!(!said.error, "{}", said.text);
        invoice_waits(&open.proposal(said.id()).await)
    };
    let named = paid(None, "HE-26-4417", "factuurbetaling_verstuurd").await;
    assert_eq!(named[0]["proposals"], json!([waits.to_string()]));
    // It came in, so what somebody pays to us is no payment of it. A sales invoice of that number is.
    let got = "factuurbetaling_ontvangen";
    assert!(paid(None, "HE-26-4417", got).await.is_empty());
    let sold = json!({
        "soort": "factuur_verstuurd", "datum": "2026-12-17", "relatie_id": 812, "factuur": "V-1", "termijn": 30, "rekening": "1010",
        "omschrijving": "Advies", "regels": [{"tegenrekening": "7010", "bedrag": 50, "btw_code": "GEEN"}]
    });
    let sold = talk.call("mutatie_toevoegen", sold).await;
    assert!(!sold.error, "{}", sold.text);
    let sold = json!([sold.id().to_string()]);
    assert_eq!(paid(None, "V-1", got).await[0]["proposals"], sold);
    // In a memoriaal can stand either.
    let memo = json!({
        "soort": "memoriaal", "datum": "2026-12-17", "relatie_id": 812, "factuur": "M-1", "rekening": "1600",
        "omschrijving": "Verrekening", "regels": [{"tegenrekening": "7010", "bedrag": 50, "btw_code": "GEEN"}]
    });
    let memo = talk.call("mutatie_toevoegen", memo).await;
    assert!(!memo.error, "{}", memo.text);
    let memo = json!([memo.id().to_string()]);
    for soort in [got, "factuurbetaling_verstuurd"] {
        assert_eq!(paid(None, "M-1", soort).await[0]["proposals"], memo);
    }
    // One that changes a mutation is of an invoice that is booked.
    let ledgers = ledger_ids(fake);
    fake.answer(
        "GET mutatie/nr/871/model",
        json!({
            "mutatie": {"nr": 871, "soort": 1, "datum": "2026-11-19T00:00:00", "rekening": 16, "relatieId": 812, "factuur": "HE-1", "termijn": 30, "omschrijving": "Hout", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": ledgers.0, "btwCode": "GEEN", "bedrag": 964.12}]
        }),
    );
    let edit = json!({"nr": 871, "omschrijving": "Hout en verf"});
    let edit = talk.call("mutatie_wijzigen", edit).await;
    assert!(!edit.error, "{}", edit.text);
    let whole = fake.state.approvals.whole(edit.id()).unwrap();
    let edited = whole.facts.unwrap().booking.unwrap();
    assert_eq!(edited.invoice.as_deref(), Some("HE-1"));
    let pays = "factuurbetaling_verstuurd";
    assert!(paid(None, "HE-1", pays).await.is_empty());
    // Another company has a relation and an invoice of the same numbers.
    let mut other = input(Rights::ASK);
    other.label = "Atelier Zuid".into();
    let other = fake.state.accounts.add(other).unwrap();
    let jar = || vec![("auth-token".into(), "jwt".into())];
    fake.state.jar_put("tweede", jar());
    fake.state.add_session(other.id, &other.label, "tweede");
    fake.state.set_administration(other.id, "Atelier Zuid B.V.");
    assert!(
        paid(Some("Atelier Zuid"), "HE-26-4417", pays)
            .await
            .is_empty()
    );
    // It is removed, and what was read of its books with it.
    let state = &fake.state;
    assert!(state.books_of(other.id).is_some());
    state
        .change_accounts(|accounts| accounts.remove(other.id))
        .unwrap();
    assert!(state.books_of(other.id).is_none());
    assert!(state.books_of(fake.account.id).is_some());
}

/// A proposal for the payment of an invoice that waits, and that invoice, which came after it.
async fn payment_and_invoice(fake: Fake) -> (Open, u64, u64) {
    let talk = fake.talk().await;
    let pays = talk.call("mutatie_toevoegen", payment()).await.id();
    let invoice = super::facts::wood();
    let invoice = talk.call("mutatie_toevoegen", invoice).await.id();
    let open = Open::new(fake).await;
    // What the look finds is another version: nobody who saw the one before says yes to it by that.
    assert!(!invoice_waits(&open.looked(pays).await).is_empty());
    assert!(!open.fake.state.approvals.decide(pays, true, now_ms()));
    (open, pays, invoice)
}

/// Of which kind the mutations are that left, in their order.
fn kinds(open: &Open) -> Vec<Value> {
    let sent = open.fake.sent();
    sent.iter()
        .map(|(_, body)| body["mutatie"]["soort"].clone())
        .collect()
}

/// With one yes to both the invoice goes first, also when the payment is the older one.
#[tokio::test]
async fn with_one_yes_the_invoice_goes_before_its_payment() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let (open, pays, invoice) = payment_and_invoice(fake).await;
    let approvals = &open.fake.state.approvals;
    let both = [(pays, Some(2)), (invoice, Some(1))];
    let done = approvals.decide_all_shown(&both, true, now_ms());
    assert_eq!((done.decided, done.gone), (vec![invoice, pays], vec![]));
    assert_eq!(open.fake.ended(pays).await.status, Status::Done);
    assert_eq!(kinds(&open), [1, 4]);
}

/// The invoice is no booking when the payment has its turn: then that one does not leave, whatever kept the invoice.
#[tokio::test]
async fn a_payment_does_not_leave_without_its_invoice() {
    // A yes to the payment only. After the invoice was booked it goes, with a yes to that same version.
    let fake = super::facts::with_btw(Rights::ASK).await;
    let (open, pays, invoice) = payment_and_invoice(fake).await;
    let approvals = &open.fake.state.approvals;
    assert_eq!(approvals.approve_shown(pays, 2, now_ms()), Ok(()));
    waits_again(&open, pays).await;
    let one = open.proposal(pays).await;
    assert_eq!(one["version"], 2);
    let why = format!("er is niets verstuurd: voorstel {invoice} wachtte nog op akkoord");
    let warnings = one["warnings"].as_array().unwrap();
    let not_sent = warnings.iter().find(|one| one["kind"] == "not_looked");
    let text = not_sent.unwrap()["text"].as_str().unwrap();
    assert!(text.contains(&why), "{text}");
    let told = approvals.get(pays).unwrap().record.proposal.why_it_waits();
    assert!(told.as_ref().unwrap().contains(&why), "{told:?}");
    assert!(open.fake.sent().is_empty());
    assert!(approvals.decide(invoice, true, now_ms()));
    open.fake.ended(invoice).await;
    assert_eq!(approvals.approve_shown(pays, 2, now_ms()), Ok(()));
    assert_eq!(open.fake.ended(pays).await.status, Status::Done);
    assert_eq!(kinds(&open), [1, 4]);

    for (answer, how) in [
        (json!({"__status": 400}), "was mislukt"),
        (json!({"__cut": true}), "was misschien geboekt"),
    ] {
        let fake = super::facts::with_btw(Rights::ASK).await;
        let (open, pays, invoice) = payment_and_invoice(fake).await;
        let good = open.fake.answers.lock().unwrap()["POST mutatie"].clone();
        open.fake.answer("POST mutatie", answer);
        open.fake.meanwhile("POST mutatie", 1, "POST mutatie", good);
        let approvals = &open.fake.state.approvals;
        let both = [(pays, Some(2)), (invoice, Some(1))];
        let done = approvals.decide_all_shown(&both, true, now_ms());
        assert_eq!(done.decided, [invoice, pays]);
        open.fake.ended(invoice).await;
        waits_again(&open, pays).await;
        assert_eq!(kinds(&open), [1], "{how}");
        // It is not the version any more that says that this invoice waits, and it says why nothing left.
        let one = open.proposal(pays).await;
        assert_eq!(one["version"], 3, "{how}");
        assert!(invoice_waits(&one).is_empty(), "{one}");
        let said = one["warnings"].to_string();
        assert!(
            said.contains(&format!("voorstel {invoice} {how}")),
            "{said}"
        );
        // Who says yes to that has decided it himself.
        assert_eq!(approvals.approve_shown(pays, 3, now_ms()), Ok(()));
        assert_eq!(open.fake.ended(pays).await.status, Status::Done);
        assert_eq!(kinds(&open), [1, 4], "{how}");
    }
}

/// An invoice that is on its way at this moment is no booking yet either.
#[tokio::test]
async fn an_invoice_that_is_on_its_way_counts_as_well() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let invoice = super::facts::wood();
    let invoice = talk.call("mutatie_toevoegen", invoice).await.id();
    fake.answer("POST mutatie", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(invoice, true, now_ms()));
    for _ in 0..500 {
        if !fake.sent().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let pays = talk.call("mutatie_toevoegen", payment()).await.id();
    let open = Open::new(fake).await;
    let warning = invoice_waits(&open.proposal(pays).await);
    assert_eq!(warning[0]["proposals"], json!([invoice.to_string()]));
    // With a yes it takes its turn after the invoice.
    let approvals = &open.fake.state.approvals;
    assert_eq!(approvals.approve_shown(pays, 1, now_ms()), Ok(()));
    open.fake.go_on.add_permits(2);
    assert_eq!(open.fake.ended(pays).await.status, Status::Done);
    assert_eq!(kinds(&open), [1, 4]);
}

/// Nobody looked at the payment since its invoice came to wait, so it does not name that one. It does not leave before it all the same.
#[tokio::test]
async fn a_payment_waits_for_an_invoice_it_does_not_name() {
    // One yes to both.
    let fake = super::facts::with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let pays = talk.call("mutatie_toevoegen", payment()).await.id();
    let invoice = super::facts::wood();
    let invoice = talk.call("mutatie_toevoegen", invoice).await.id();
    let open = Open::new(fake).await;
    let approvals = &open.fake.state.approvals;
    let both = [(pays, Some(1)), (invoice, Some(1))];
    let done = approvals.decide_all_shown(&both, true, now_ms());
    assert_eq!((done.decided, done.gone), (vec![invoice, pays], vec![]));
    assert_eq!(open.fake.ended(pays).await.status, Status::Done);
    assert_eq!(kinds(&open), [1, 4]);

    // The invoice does not become a booking. By the turn of the payment it waits no more, and it still counts.
    for (answer, how) in [
        (json!({"__status": 400}), "was mislukt"),
        (json!({"__cut": true}), "was misschien geboekt"),
    ] {
        let fake = super::facts::with_btw(Rights::ASK).await;
        let talk = fake.talk().await;
        let pays = talk.call("mutatie_toevoegen", payment()).await.id();
        let invoice = super::facts::wood();
        let invoice = talk.call("mutatie_toevoegen", invoice).await.id();
        let good = fake.answers.lock().unwrap()["POST mutatie"].clone();
        fake.answer("POST mutatie", answer);
        fake.meanwhile("POST mutatie", 1, "POST mutatie", good);
        let open = Open::new(fake).await;
        let approvals = &open.fake.state.approvals;
        let both = [(pays, Some(1)), (invoice, Some(1))];
        let done = approvals.decide_all_shown(&both, true, now_ms());
        assert_eq!(done.decided, [invoice, pays]);
        open.fake.ended(invoice).await;
        waits_again(&open, pays).await;
        assert_eq!(kinds(&open), [1], "{how}");
        let one = open.proposal(pays).await;
        assert_eq!(one["version"], 2, "{how}");
        let said = one["warnings"].to_string();
        assert!(
            said.contains(&format!("voorstel {invoice} {how}")),
            "{said}"
        );
        // A yes to the version he saw first does not send it.
        let old = approvals.approve_shown(pays, 1, now_ms());
        assert_eq!(old, Err(crate::approvals::NotApproved::Changed(2)));
    }

    // The invoice it named was taken back and asked anew.
    for only_the_payment in [false, true] {
        let fake = super::facts::with_btw(Rights::ASK).await;
        let talk = fake.talk().await;
        let first = super::facts::wood();
        let first = talk.call("mutatie_toevoegen", first).await.id();
        let pays = talk.call("mutatie_toevoegen", payment()).await.id();
        let approvals = &fake.state.approvals;
        approvals
            .withdraw(first, "Verkeerd bedrag".into(), now_ms())
            .unwrap();
        let mut anew = super::facts::wood();
        anew["omschrijving"] = json!("Hout");
        let anew = talk.call("mutatie_toevoegen", anew).await.id();
        let open = Open::new(fake).await;
        let approvals = &open.fake.state.approvals;
        let now = open.proposal(pays).await["version"].as_u64();
        assert_eq!(now, Some(2));
        if only_the_payment {
            assert_eq!(approvals.approve_shown(pays, 2, now_ms()), Ok(()));
            waits_again(&open, pays).await;
            assert!(open.fake.sent().is_empty());
            // The version he said yes to did not name that invoice, and this one does.
            let one = open.proposal(pays).await;
            assert_eq!(one["version"], 3);
            assert_eq!(
                invoice_waits(&one)[0]["proposals"],
                json!([anew.to_string()])
            );
            let said = one["warnings"].to_string();
            let why = format!("voorstel {anew} wachtte nog op akkoord");
            assert!(said.contains(&why), "{said}");
            continue;
        }
        let both = [(pays, now), (anew, Some(1))];
        let done = approvals.decide_all_shown(&both, true, now_ms());
        assert_eq!((done.decided, done.gone), (vec![anew, pays], vec![]));
        assert_eq!(open.fake.ended(pays).await.status, Status::Done);
        assert_eq!(kinds(&open), [1, 4]);
    }
}

/// The look after a yes did not succeed. That makes no new version, though the invoice it names was booked by then.
#[tokio::test]
async fn a_yes_that_could_not_look_leaves_the_version() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let (open, pays, invoice) = payment_and_invoice(fake).await;
    let approvals = &open.fake.state.approvals;
    assert!(approvals.decide(invoice, true, now_ms()));
    open.fake.ended(invoice).await;
    open.fake
        .answer("GET grootboekrekening/gridtable", json!({"__status": 500}));
    assert_eq!(approvals.approve_shown(pays, 2, now_ms()), Ok(()));
    waits_again(&open, pays).await;
    let one = open.proposal(pays).await;
    assert_eq!(one["version"], 2, "{one}");
    assert_eq!(kinds(&open), [1]);
}

/// One that came to wait after it is named from the next look on.
#[tokio::test]
async fn an_invoice_that_came_later_is_named_at_the_next_look() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", payment()).await.id();
    let invoice = talk
        .call("mutatie_toevoegen", super::facts::wood())
        .await
        .id();
    let open = Open::new(fake).await;
    assert!(invoice_waits(&open.proposal(id).await).is_empty());
    assert_eq!(open.proposal(id).await["version"], 1);
    let looked = open.looked(id).await;
    assert_eq!(
        invoice_waits(&looked)[0]["proposals"],
        json!([invoice.to_string()])
    );
    assert_eq!(looked["version"], 2);
    // Seen again is no news.
    assert_eq!(open.looked(id).await["version"], 2);
}

/// What was done already leads to the mutation it made, and what waits as well to that proposal.
#[tokio::test]
async fn a_warning_leads_to_what_it_names() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    let mut again = booking();
    again["omschrijving"] = json!("Parkeren, nog eens");
    let second = talk.call("mutatie_toevoegen", again).await.id();
    let open = Open::new(fake).await;
    let warning = async |kind: &str| {
        let one = open.proposal(second).await;
        let all = one["warnings"].as_array().unwrap();
        let of_kind = all.iter().find(|one| one["kind"] == kind);
        of_kind.unwrap_or_else(|| panic!("{one}")).clone()
    };
    let waits = warning("second").await;
    assert_eq!(
        (&waits["proposals"], &waits["mutation"]),
        (&json!([first.to_string()]), &Value::Null)
    );
    assert!(open.fake.state.approvals.decide(first, true, now_ms()));
    open.fake.ended(first).await;
    let done = warning("already_done").await;
    assert_eq!(
        (&done["proposals"], &done["mutation"]),
        (&json!([first.to_string()]), &json!(3908))
    );
    // What only looks alike and was booked is still named as one beside it, and leads to no mutation.
    let talk = open.fake.talk().await;
    let mut alike = Vec::new();
    for number in ["2026-1", "2026-2"] {
        let mut call = super::twice::invoice("Hout");
        call["factuur"] = json!(number);
        alike.push(talk.call("mutatie_toevoegen", call).await.id());
    }
    assert!(open.fake.state.approvals.decide(alike[0], true, now_ms()));
    open.fake.ended(alike[0]).await;
    let one = open.proposal(alike[1]).await;
    let all = one["warnings"].as_array().unwrap();
    let beside = all.iter().find(|one| one["kind"] == "second").unwrap();
    assert_eq!(
        (&beside["proposals"], &beside["mutation"]),
        (&json!([alike[0].to_string()]), &Value::Null)
    );
    // The history was cleared. That it was done stays, without its contents: it can still be opened, and which mutation it was is gone.
    open.fake.state.approvals.clear().unwrap();
    assert_eq!(
        open.call("GET", &format!("/proposals/{first}"))
            .await
            .status,
        200
    );
    let done = warning("already_done").await;
    assert_eq!(
        (&done["proposals"], &done["mutation"]),
        (&json!([first.to_string()]), &Value::Null)
    );
}

/// Each proposal says how a yes can be given to it: the chat takes only adding and changing, and none takes what could not be made anew.
#[tokio::test]
async fn each_proposal_says_how_it_can_be_approved() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.state.open_yeses(&fake.dir, None);
    let talk = fake.talk().await;
    let booked = talk.call("mutatie_toevoegen", booking()).await.id();
    let mailed = talk.call("factuur_mailen", mail()).await.id();
    let open = Open::new(fake).await;
    let state = &open.fake.state;
    let ways = async || {
        (
            open.proposal(booked).await["ways"].clone(),
            open.proposal(mailed).await["ways"].clone(),
        )
    };
    assert_eq!(ways().await, (json!([]), json!([])));
    for (client, chat, booking, mail) in [
        (ClientApproval::Off, true, json!(["chat"]), json!([])),
        (ClientApproval::Changes, false, json!(["client"]), json!([])),
        (
            ClientApproval::Changes,
            true,
            json!(["client", "chat"]),
            json!([]),
        ),
        (
            ClientApproval::All,
            true,
            json!(["client", "chat"]),
            json!(["client"]),
        ),
    ] {
        state.set_client_approval(client);
        state.set_chat_approval(chat);
        assert_eq!(ways().await, (booking, mail), "{client:?} {chat}");
    }
    let talk = open.fake.talk().await;
    // After half an hour the word of a client does not count any more, and neither after its question was put.
    state.set_client_approval(ClientApproval::Changes);
    let half_an_hour = 30 * 60 * 1000;
    state.approvals.age_for_test(booked, half_an_hour - 60_000);
    assert_eq!(ways().await.0, json!(["client", "chat"]));
    state.approvals.age_for_test(booked, 60_001);
    assert_eq!(ways().await.0, json!(["client"]));
    let mut again = booking();
    again["omschrijving"] = json!("Parkeren, nog eens");
    let asked = talk.call("mutatie_toevoegen", again).await.id();
    assert_eq!(
        open.proposal(asked).await["ways"],
        json!(["client", "chat"])
    );
    // The machine slept since, or its clock was set back.
    state.approvals.asked_long_ago(asked);
    assert_eq!(open.proposal(asked).await["ways"], json!(["client"]));
    let mut again = booking();
    again["omschrijving"] = json!("Parkeren, en nog eens");
    let asked = talk.call("mutatie_toevoegen", again).await.id();
    state.approvals.put_question(asked, None).unwrap();
    assert_eq!(open.proposal(asked).await["ways"], json!(["client"]));
    // What is too long for a question can be asked of him nowhere but in a window.
    state.set_client_approval(ClientApproval::All);
    let mut long = mail();
    long["bericht"] = json!("woord ".repeat(2500));
    let long = talk.call("factuur_mailen", long).await;
    assert!(!long.error, "{}", long.text);
    assert_eq!(open.proposal(long.id()).await["ways"], json!([]));
    // On a stop nothing takes a yes.
    state.yeses().unwrap().stop().unwrap();
    assert_eq!(ways().await, (json!([]), json!([])));
    crate::admin::resume(&open.fake.dir).unwrap();
    // It became another: it waits as a new version, and that one takes a yes as any other.
    open.fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 900.0}]),
    );
    let looked = open.looked(mailed).await;
    assert_eq!(
        (&looked["stopped"]["shows"], &looked["ways"]),
        (&json!("now"), &json!(["client"]))
    );
    // It cannot be made anew: then nothing does.
    open.fake
        .answer("GET import/gridtable", bank_lines(json!([])));
    open.fake.answer("GET mutatie/gridtable", day(json!([])));
    let looked = open.looked(booked).await;
    assert_eq!(
        (&looked["stopped"]["shows"], &looked["ways"]),
        (&json!("before"), &json!([]))
    );
    // Nor one that ended.
    assert!(state.approvals.decide(mailed, false, now_ms()));
    assert_eq!(open.proposal(mailed).await["ways"], json!([]));
    assert_eq!(
        state.approvals.get(mailed).unwrap().record.status,
        Status::Refused
    );
}
