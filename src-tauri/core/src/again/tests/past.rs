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
    // Nothing of this kind: not that the relation is new, for the list can be kept to a period.
    open.fake.answer("GET mutatie/gridtable", mutations(&[]));
    assert_eq!(
        open.looked(id).await["before"],
        json!({"new": false, "last": []})
    );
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
    let looked = open.looked(said.id()).await;
    let numbers = looked["before"]["last"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["mutation"].clone());
    assert_eq!(numbers.collect::<Vec<_>>(), [842, 840, 799], "{looked}");
}

/// The payment of an invoice that waits itself.
fn payment() -> Value {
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
        "text": format!("factuur HE-26-4417 moet eerst geboekt zijn: dat is voorstel {invoice}")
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
