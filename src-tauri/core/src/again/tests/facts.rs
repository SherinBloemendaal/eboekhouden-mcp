//! What a proposal is about as facts, the names of relaties, and how a client names and groups its work.

use super::disk::copied;
use super::*;

/// The shapes an app gets: as `contract/books` of gideon-app has them, but for the number of a relatie and of a bank line.
pub(super) fn facts(fake: &Fake, id: u64) -> Value {
    json!(fake.state.approvals.get(id).unwrap().facts)
}

fn words(fake: &Fake, id: u64) -> Vec<String> {
    let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    lines
        .into_iter()
        .map(|l| format!("{}: {}", l.label, l.value))
        .collect()
}

pub(super) async fn with_btw(rights: Rights) -> Fake {
    let fake = Fake::new(rights).await.serve(false).await;
    fake.answer(
        "GET grootboekrekening/gridtable",
        grid(
            &["id", "code", "omschrijving", "categorie", "inactief"],
            json!([
                [11, "1010", "Bank", "Betalingsmiddelen", false],
                [16, "1600", "Crediteuren", "Crediteuren", false],
                [45, "4550", "Bankkosten", "Winst en Verlies", false],
                [46, "4610", "Vrachtkosten", "Winst en Verlies", false],
                [70, "7010", "Inkoop materialen", "Winst en Verlies", false]
            ]),
        ),
    );
    fake.answer(
        "GET btwinfo/all",
        json!([
            {"code": "GEEN", "omschrijving": "Geen btw", "percentage": 0, "soort": ""},
            {"code": "HOOG_INK_21", "omschrijving": "BTW hoog 21%", "percentage": 21, "soort": "INK"},
            {"code": "HOOG_VERK_21", "omschrijving": "BTW hoog 21%", "percentage": 21, "soort": "VERK"},
            {"code": "LAAG_INK_9", "omschrijving": "BTW laag 9%", "percentage": 6, "soort": "INK"},
            {"code": "VERL_INK", "omschrijving": "BTW verlegd", "percentage": 21, "soort": "INK"}
        ]),
    );
    fake
}

pub(super) fn wood() -> Value {
    json!({
        "soort": "factuur_ontvangen", "datum": "2026-12-17", "relatie_id": 812, "factuur": "HE-26-4417", "termijn": 30,
        "omschrijving": "Hout voor de schutting aan de Zaagweg", "bedragen": "excl",
        "regels": [
            {"tegenrekening": "7010", "bedrag": 1011.40, "btw_code": "HOOG_INK_21"},
            {"tegenrekening": "4610", "bedrag": 50, "btw_code": "HOOG_INK_21", "omschrijving": "Bezorgen op de bouwplaats"}
        ]
    })
}

/// An invoice that came in, as the example of the contract has it.
#[tokio::test]
async fn a_booking_as_facts() {
    let fake = with_btw(Rights::ASK).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", wood())
        .await
        .id();
    let regel = |code: &str, name: &str, amount: &str, text: Value| json!({"ledger": {"code": code, "name": name}, "amount": amount, "vat": "BTW hoog 21%", "text": text});
    assert_eq!(
        facts(&fake, id),
        json!({
            "about": "Houthandel De Eik", "what": "Factuur ontvangen", "total": "128429", "mail": null,
            "booking": {
                "day": "2026-12-17", "term_days": 30, "relation": {"id": 812, "name": "Houthandel De Eik"}, "invoice": "HE-26-4417",
                "account": {"code": "1600", "name": "Crediteuren"}, "text": "Hout voor de schutting aan de Zaagweg", "with_vat": false,
                "lines": [
                    regel("7010", "Inkoop materialen", "101140", Value::Null),
                    regel("4610", "Vrachtkosten", "5000", json!("Bezorgen op de bouwplaats"))
                ],
                "payments": [], "vat": "22289", "bank": null
            }
        })
    );
    let words = words(&fake, id);
    for line in [
        "Relatie: 812 «Houthandel De Eik»",
        "Btw: 222,89",
        "Totaal: 1284,29",
    ] {
        assert!(words.contains(&line.to_owned()), "{line}: {words:?}");
    }
    // They are in its file, and outlive the program.
    let again = fake.killed_and_started().await;
    assert_eq!(facts(&again, id), facts(&fake, id));
}

/// The btw is said when it is sure, and otherwise neither it nor a total that needs it.
#[tokio::test]
async fn a_btw_that_is_not_sure_is_not_said() {
    let fake = with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let regel = |bedrag: f64, code: &str| json!({"tegenrekening": "7010", "bedrag": bedrag, "btw_code": code});
    for (at, (bedragen, regels, vat, total)) in [
        (
            "incl",
            json!([regel(1.01, "HOOG_INK_21")]),
            json!("18"),
            json!("101"),
        ),
        // By line it is 34,72 and together 34,71.
        (
            "incl",
            json!([regel(100.0, "HOOG_INK_21"), regel(100.0, "HOOG_INK_21")]),
            Value::Null,
            json!("20000"),
        ),
        (
            "excl",
            json!([regel(3.50, "HOOG_INK_21")]),
            Value::Null,
            Value::Null,
        ),
        (
            "excl",
            json!([regel(10.0, "HOOG_INK_21"), regel(5.0, "GEEN")]),
            json!("210"),
            json!("1710"),
        ),
        // Another percentage than its name, one of the other direction, and one that is not in the price.
        (
            "excl",
            json!([regel(10.0, "LAAG_INK_9")]),
            Value::Null,
            Value::Null,
        ),
        (
            "excl",
            json!([regel(10.0, "HOOG_VERK_21")]),
            Value::Null,
            Value::Null,
        ),
        (
            "excl",
            json!([regel(10.0, "VERL_INK")]),
            Value::Null,
            Value::Null,
        ),
        // Nor what the total becomes, when the amount has such a btw in it.
        (
            "incl",
            json!([regel(10.0, "VERL_INK")]),
            Value::Null,
            Value::Null,
        ),
        (
            "incl",
            json!([regel(10.0, "GEEN")]),
            json!("0"),
            json!("1000"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut call = wood();
        call["bedragen"] = json!(bedragen);
        call["regels"] = regels.clone();
        call["factuur"] = json!(format!("F{at}"));
        call["datum"] = json!(format!("2026-12-{:02}", at + 1));
        let id = talk.call("mutatie_toevoegen", call).await.id();
        let facts = facts(&fake, id);
        assert_eq!(
            (&facts["booking"]["vat"], &facts["total"]),
            (&vat, &total),
            "{regels}"
        );
        assert_eq!(
            words(&fake, id)
                .iter()
                .any(|w| w.starts_with("Totaal: ") && !w.contains("rekent e-Boekhouden uit")),
            !total.is_null()
        );
    }
}

/// Everything in the request of a booking stands in its words.
#[tokio::test]
async fn what_is_sent_stands_in_the_words() {
    let fake = with_btw(Rights::ASK).await;
    fake.answer(
        "GET import/gridtable",
        bank_lines(json!([[
            780,
            "2026-12-21T00:00:00",
            -1784.29,
            "HOUTHANDEL DE EIK 4417 4390",
            11
        ]])),
    );
    let talk = fake.talk().await;
    let mut invoice = wood();
    invoice["boekstuk"] = json!("B-77");
    let payment = json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010", "bankregel_id": 780,
        "betalingen": [{"relatie_id": 812, "factuur": "HE-26-4417", "bedrag": 1284.29}, {"relatie_id": 900, "factuur": "HE-26-4390", "bedrag": 500}]
    });
    for call in [invoice, payment] {
        let id = talk.call("mutatie_toevoegen", call).await.id();
        let words = words(&fake, id).join("\n");
        let body = fake.state.approvals.get(id).unwrap().body;
        let mut values = Vec::new();
        fn leaves(at: &str, value: &Value, found: &mut Vec<(String, Value)>) {
            match value {
                Value::Object(map) => map.iter().for_each(|(k, v)| leaves(k, v, found)),
                Value::Array(all) => all.iter().for_each(|v| leaves(at, v, found)),
                other => found.push((at.to_owned(), other.clone())),
            }
        }
        leaves("", &body, &mut values);
        for (name, value) in values {
            let shown = match (name.as_str(), &value) {
                // Its place in the list, and what e-Boekhouden's form always sends with a payment.
                ("index" | "btw", _) => continue,
                ("btwCode", _) if words.contains("Betaling 1") => continue,
                ("soort", _) => "Factuur".to_owned(),
                ("inEx", _) => "excl. btw".to_owned(),
                ("btwCode", _) => "BTW hoog 21%".to_owned(),
                ("rekening" | "tegenRekening", id) => match id.as_u64().unwrap() {
                    11 => "1010 Bank",
                    16 => "1600 Crediteuren",
                    46 => "4610 Vrachtkosten",
                    _ => "7010 Inkoop materialen",
                }
                .to_owned(),
                ("datum", day) => {
                    let day = day.as_str().unwrap();
                    format!("{}-{}-{}", &day[8..], &day[5..7], &day[..4])
                }
                ("bedrag", amount) => crate::write::euro(amount.as_f64().unwrap()).to_string(),
                (_, Value::String(text)) => text.clone(),
                (_, other) => other.to_string(),
            };
            assert!(words.contains(&shown), "{name} {value}: {words}");
        }
    }
}

/// Two relaties in one payment: each is named with its own, and the bank line stands beside it.
#[tokio::test]
async fn a_payment_of_several_as_facts() {
    let fake = with_btw(Rights::ASK).await;
    fake.answer(
        "GET import/gridtable",
        bank_lines(json!([[
            780,
            "2026-12-21T00:00:00",
            -1784.29,
            "HOUTHANDEL DE EIK 4417 4390",
            11
        ]])),
    );
    let call = json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010", "bankregel_id": 780,
        "betalingen": [{"relatie_id": 812, "factuur": "HE-26-4417", "bedrag": 1284.29}, {"relatie_id": 900, "factuur": "HE-26-4390", "bedrag": 500}]
    });
    let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
    let facts = facts(&fake, id);
    assert_eq!(facts["about"], "Houthandel De Eik en 1 andere");
    assert_eq!(facts["what"], "2 betaalde facturen");
    assert_eq!(facts["total"], "178429");
    let booking = &facts["booking"];
    assert_eq!(
        (&booking["relation"], &booking["vat"], &booking["lines"]),
        (&Value::Null, &Value::Null, &json!([]))
    );
    assert_eq!(
        booking["payments"][1],
        json!({"relation": {"id": 900, "name": "Bakkerij Jansen"}, "invoice": "HE-26-4390", "amount": "50000"})
    );
    assert_eq!(
        booking["bank"],
        json!({"id": 780, "day": "2026-12-21", "amount": "-178429", "text": "HOUTHANDEL DE EIK 4417 4390"})
    );
}

/// One payment for two invoices of relaties with one name: that is one name. And a customer who paid is no invoice that was sent.
#[tokio::test]
async fn a_name_that_is_there_twice_is_named_once() {
    for (soort, second, name, about, what) in [
        (
            "factuurbetaling_verstuurd",
            900,
            "Houthandel De Eik",
            "Houthandel De Eik, 2 relaties",
            "2 betaalde facturen",
        ),
        (
            "factuurbetaling_verstuurd",
            812,
            "",
            "Houthandel De Eik",
            "2 betaalde facturen",
        ),
        (
            "factuurbetaling_ontvangen",
            812,
            "",
            "Houthandel De Eik",
            "Betaling van een klant",
        ),
        (
            "factuurbetaling_ontvangen",
            900,
            "Bakkerij Jansen",
            "Houthandel De Eik en 1 andere",
            "Betaling van 2 klanten",
        ),
    ] {
        let fake = with_btw(Rights::ASK).await;
        if second == 900 {
            fake.answer("GET relatie/900", json!({"id": 900, "bedrijf": name}));
        }
        let call = json!({
            "soort": soort, "datum": "2026-12-22", "rekening": "1010",
            "betalingen": [{"relatie_id": 812, "factuur": "HE-26-4417", "bedrag": 1284.29}, {"relatie_id": second, "factuur": "HE-26-4390", "bedrag": 500}]
        });
        let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
        let facts = facts(&fake, id);
        assert_eq!(
            (&facts["about"], &facts["what"]),
            (&json!(about), &json!(what)),
            "{soort} {second}"
        );
        // In what is agreed to it is called as e-Boekhouden does.
        let words = words(&fake, id).join("\n");
        assert!(words.contains("Factuurbetaling"), "{words}");
    }
}

/// What it says of how many holds however many there are, whoever may be read, and whichever way the money goes.
#[tokio::test]
async fn a_payment_says_nothing_of_how_many_that_is_not_so() {
    let paid = |relatie: u64, factuur: &str, bedrag: f64| json!({"relatie_id": relatie, "factuur": factuur, "bedrag": bedrag});
    let many: Vec<Value> = (0..11).map(|n| paid(1000 + n, "F1", 10.0)).collect();
    let (sent, received) = ("factuurbetaling_verstuurd", "factuurbetaling_ontvangen");
    let mut wrong = Vec::new();
    for (soort, payments, about, what) in [
        // Above ten nobody looks up who they are.
        (received, many, None, "Betaling van 11 klanten"),
        // 900 has the same name, 901 may not be read, and 902 has none.
        (
            received,
            vec![paid(812, "F1", 10.0), paid(900, "F2", 5.0)],
            Some("Houthandel De Eik, 2 relaties"),
            "Betaling van 2 klanten",
        ),
        (
            received,
            vec![
                paid(901, "F1", 10.0),
                paid(812, "F2", 5.0),
                paid(902, "F3", 5.0),
            ],
            Some("Houthandel De Eik en 2 andere"),
            "Betaling van 3 klanten",
        ),
        // In two parts it is one invoice, and with the same number at another relatie it is not.
        (
            sent,
            vec![paid(812, "F1", 10.0), paid(812, "f1", 5.0)],
            Some("Houthandel De Eik"),
            "Betaalde factuur",
        ),
        // A space around it is none of the number, by the tool itself.
        (
            sent,
            vec![paid(812, "F1", 10.0), paid(812, "f1 ", 5.0)],
            Some("Houthandel De Eik"),
            "Betaalde factuur",
        ),
        (
            sent,
            vec![paid(812, "MAß-1", 10.0), paid(812, "MASS-1", 5.0)],
            Some("Houthandel De Eik"),
            "2 betaalde facturen",
        ),
        (
            sent,
            vec![paid(812, "F1", 10.0), paid(900, "F1", 5.0)],
            Some("Houthandel De Eik, 2 relaties"),
            "2 betaalde facturen",
        ),
        // It comes back, or a credit note goes off it.
        (
            sent,
            vec![paid(812, "F1", -5.0)],
            Some("Houthandel De Eik"),
            "Factuurbetaling verstuurd",
        ),
        (
            sent,
            vec![paid(812, "F1", 10.0), paid(812, "C1", -5.0)],
            Some("Houthandel De Eik"),
            "Factuurbetaling verstuurd",
        ),
        (
            received,
            vec![paid(812, "F1", 10.0), paid(900, "C1", -5.0)],
            Some("Houthandel De Eik, 2 relaties"),
            "Factuurbetaling ontvangen",
        ),
    ] {
        let fake = with_btw(Rights::ASK).await;
        fake.answer(
            "GET relatie/900",
            json!({"id": 900, "bedrijf": "Houthandel De Eik"}),
        );
        fake.answer("GET relatie/901", json!({"__status": 403}));
        fake.answer("GET relatie/902", json!({"id": 902, "bedrijf": ""}));
        let call = json!({"soort": soort, "datum": "2026-12-22", "rekening": "1010", "betalingen": payments});
        let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
        let facts = facts(&fake, id);
        if (&facts["about"], &facts["what"]) != (&json!(about), &json!(what)) {
            wrong.push(format!(
                "{} / {} and not {about:?} / {what}",
                facts["about"], facts["what"]
            ));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// An amount of an old mutatie that is no whole number of cents: words, and no facts that would have to round it.
#[tokio::test]
async fn parts_of_a_cent_give_no_facts() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Parkeren", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 12.345}]
        }),
    );
    let call = json!({"nr": 3908, "omschrijving": "Parkeren Noord"});
    let id = fake.talk().await.call("mutatie_wijzigen", call).await.id();
    assert_eq!(facts(&fake, id), Value::Null);
}

/// The letter and the invoice of a mail. Another line on the invoice is another version, with the facts of now.
#[tokio::test]
async fn a_mail_as_facts() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer(
        "GET factuur/12",
        json!({"id": 12, "nummer": "F00012", "relatieId": 3, "inEx": "EX", "datum": {"day": 22, "month": 12, "year": 2026}, "termijn": 30, "totaal": 121.0}),
    );
    let regel = |prijs: f64| json!([{"id": 1, "omschrijving": "Advies", "aantal": 1.5, "btw": "HOOG_VERK_21", "prijsExcl": prijs, "prijsIncl": 80.67}]);
    fake.answer("GET factuuritem/griditems", regel(66.67));
    let mut call = mail();
    call["bericht"] =
        json!("<p>Hierbij <a href=\"https://noordduin.example/f\">de factuur</a></p>");
    call["cc"] = json!("ander@deeik.example");
    let id = fake.talk().await.call("factuur_mailen", call).await.id();
    let made = facts(&fake, id);
    assert_eq!(
        (&made["about"], &made["what"], &made["total"]),
        (
            &json!("Houthandel De Eik"),
            &json!("Factuur «F00012» mailen"),
            &json!("12100")
        )
    );
    let letter = &made["mail"];
    assert_eq!(
        letter["invoice"],
        json!({
            "number": "F00012", "day": "2026-12-22", "term_days": 30, "with_vat": false, "total": "12100",
            "lines": [{"text": "Advies", "quantity": "1.5", "price": "6667", "vat": "Btw hoog 21%"}]
        })
    );
    assert_eq!(
        letter["to"],
        json!({"name": "Houthandel De Eik", "address": "info@deeik.example"})
    );
    assert_eq!(
        letter["cc"],
        json!({"name": null, "address": "ander@deeik.example"})
    );
    assert!(letter["text"].as_str().unwrap().contains("de factuur"));
    assert!(
        letter["notes"][0]["value"]
            .as_str()
            .unwrap()
            .contains("https://noordduin.example/f")
    );
    assert!(words(&fake, id).contains(&"Totaal van de factuur: 121,00".to_owned()));

    fake.answer("GET factuuritem/griditems", regel(50.0));
    fake.state.approvals.look(id).unwrap().await.unwrap();
    assert_eq!(
        facts(&fake, id)["mail"]["invoice"]["lines"][0]["price"],
        "5000"
    );
    assert_eq!(fake.state.approvals.open_of(id).unwrap().1, 2);
}

/// The relatie got another name after it was shown: nothing goes, and it says so.
#[tokio::test]
async fn another_name_is_another_version() {
    let fake = with_btw(Rights::ASK).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", wood())
        .await
        .id();
    fake.answer(
        "GET relatie/812",
        json!({"id": 812, "bedrijf": "Houthandel De Beuk"}),
    );
    assert_eq!(fake.state.approvals.approve_shown(id, 1, now_ms()), Ok(()));
    let now = waits_again(&fake.state, id).await;
    assert_eq!(now.revision, 2);
    assert!(
        now.lines[0]
            .value
            .contains("Relatie: was 812 «Houthandel De Eik», is nu 812 «Houthandel De Beuk»"),
        "{:?}",
        now.lines[0]
    );
    assert_eq!(facts(&fake, id)["about"], "Houthandel De Beuk");
    assert!(fake.sent().is_empty());
}

/// A relatie that is not there ends a new booking before anybody is asked. In an edit of an old one the number is enough, and when
/// e-Boekhouden does not answer nothing is asked.
#[tokio::test]
async fn a_relatie_that_is_not_there() {
    let fake = with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    fake.edits("HE-26-4417");
    // As e-Boekhouden really answers for an id it does not know, and as it could.
    for status in [204, 404] {
        fake.answer("GET relatie/812", json!({"__status": status}));
        fake.answer("GET relatie/4711", json!({"__status": status}));
        let to_another = json!({"nr": 3908, "relatie_id": 4711});
        for (tool, call, id) in [
            ("mutatie_toevoegen", wood(), 812),
            ("mutatie_wijzigen", to_another, 4711),
        ] {
            let said = talk.call(tool, call).await;
            let why = format!("Relatie {id} bestaat niet");
            assert!(said.error && said.text.contains(&why), "{}", said.text);
        }
    }
    let edit = json!({"nr": 3908, "omschrijving": "Vuren"});
    let id = talk.call("mutatie_wijzigen", edit.clone()).await.id();
    assert!(words(&fake, id).contains(&"Relatie: 812".to_owned()));
    assert_eq!(
        facts(&fake, id)["booking"]["relation"],
        json!({"id": 812, "name": null})
    );
    assert_eq!(facts(&fake, id)["what"], "Mutatie 3908 wijzigen");
    talk.call("akkoord_intrekken", json!({"voorstel_id": id}))
        .await;
    fake.answer("GET relatie/812", json!({"__status": 503}));
    assert!(talk.call("mutatie_wijzigen", edit).await.error);
    assert_eq!(fake.state.approvals.count(), 0);
}

/// A file from before there were facts goes on as it was: nothing in it differs because it has none.
#[tokio::test]
async fn a_proposal_without_facts_goes_on() {
    let fake = with_btw(Rights::ASK).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", wood())
        .await
        .id();
    let dir = copied(&fake.dir);
    super::disk::rewritten(&dir, id, 1, |saved| {
        for shown in ["shown", "seen"] {
            saved["waiting"][shown]
                .as_object_mut()
                .unwrap()
                .remove("facts");
        }
        saved["detail"].as_object_mut().unwrap().remove("facts");
    });
    let again = fake.started_from(dir).await;
    assert_eq!(facts(&again, id), Value::Null);
    assert_eq!(again.state.approvals.approve_shown(id, 1, now_ms()), Ok(()));
    assert_eq!(again.ended(id).await.status, Status::Done);
}

/// What a client calls its work and what it groups is no part of the change: the same one stays the same, and it runs after a yes.
#[tokio::test]
async fn a_label_and_a_batch_make_no_other_change() {
    let fake = with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let named = |label: &str, batch: &str, factuur: &str| {
        let mut call = wood();
        call["factuur"] = json!(factuur);
        call["label"] = json!(label);
        call["batch"] = json!(batch);
        call
    };
    let first = talk
        .call("mutatie_toevoegen", named("Inkoop december", "maand", "F1"))
        .await
        .id();
    let again = talk
        .call("mutatie_toevoegen", named("Iets anders", "ander", "F1"))
        .await;
    assert!(
        again.error && again.text.contains(&format!("als voorstel {first}")),
        "{}",
        again.text
    );
    let second = talk
        .call("mutatie_toevoegen", named("Inkoop december", "maand", "F2"))
        .await
        .id();
    let other = talk
        .call("mutatie_toevoegen", named("", "ander", "F3"))
        .await
        .id();
    let alone = talk
        .call("mutatie_toevoegen", named("Los", "", "F4"))
        .await
        .id();
    let elsewhere = fake
        .talk()
        .await
        .call("mutatie_toevoegen", named("Inkoop december", "maand", "F5"))
        .await
        .id();
    let of = |id: u64| fake.state.approvals.get(id).unwrap().record.proposal;
    assert_eq!(of(first).label, "Inkoop december");
    assert_eq!((of(other).label.as_str(), of(alone).batch), ("", None));
    let batch = of(first).batch.unwrap();
    // No letters of a hash, or it would stand in one by chance now and then.
    assert!(!batch.contains("maand") && batch.len() == 32, "{batch}");
    assert_eq!(of(second).batch.as_ref(), Some(&batch));
    assert_ne!(of(other).batch.as_ref(), Some(&batch));
    assert_ne!(
        of(elsewhere).batch.as_ref(),
        Some(&batch),
        "another conversation"
    );
    // Neither stands in what runs the tool again.
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(first, 1, now_ms()), Ok(()));
    assert_eq!(fake.ended(first).await.status, Status::Done);
    assert!(!fake.sent()[0].1.to_string().contains("december"));

    let long = "x".repeat(81);
    for name in ["label", "batch"] {
        let mut call = wood();
        call[name] = json!(long);
        let refused = fake
            .post(Some(&talk.session), json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "mutatie_toevoegen", "arguments": call}}))
            .await
            .text()
            .await
            .unwrap();
        assert!(refused.contains("hoogstens 80 tekens"), "{refused}");
    }
}

/// Every tool that changes something takes the two, and none has one of its own by that name.
#[test]
fn every_change_takes_a_label_and_a_batch() {
    let state = Arc::new(crate::state::testing::state_with(
        Arc::default(),
        "http://127.0.0.1:9/v1/api/",
    ));
    let mut changes = 0;
    for tool in EbMcp::new(state).tools_for_test() {
        let properties = &tool.input_schema["properties"];
        if properties.get("ook_naast_voorstel").is_none() {
            assert!(properties.get("batch").is_none(), "{}", tool.name);
            continue;
        }
        changes += 1;
        for name in ["label", "batch"] {
            assert_eq!(properties[name]["maxLength"], 80, "{} {name}", tool.name);
        }
    }
    assert!(changes > 90, "{changes}");
    // A tool with an argument of that name would lose it.
    for file in tool_files() {
        let text = std::fs::read_to_string(&file).unwrap();
        for name in ["pub label:", "pub batch:"] {
            assert!(!text.contains(name), "{}: {name}", file.display());
        }
    }
}

/// Who may not see the relaties of a company can still book there, with their numbers.
#[tokio::test]
async fn relaties_nobody_may_see_keep_their_numbers() {
    let fake = with_btw(Rights::ASK).await;
    fake.answer("GET relatie/812", json!({"__status": 403}));
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", wood())
        .await
        .id();
    assert!(words(&fake, id).contains(&"Relatie: 812".to_owned()));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Done);
}

/// Each name is a request, so of a payment to more than ten none is read, and the numbers stay. The names are read before the bank
/// line, from which it counts how old the look is.
#[tokio::test]
async fn the_names_are_few_and_come_first() {
    let fake = with_btw(Rights::ASK).await;
    fake.answer(
        "GET import/gridtable",
        bank_lines(json!([[780, "2026-12-21T00:00:00", -20.0, "BATCH", 11]])),
    );
    let talk = fake.talk().await;
    for (many, read) in [(2u64, 2), (11, 0)] {
        let paid: Vec<Value> = (0..many)
            .map(|at| {
                let id = [812, 900].get(at as usize).copied().unwrap_or(1000 + at);
                json!({"relatie_id": id, "factuur": format!("F{many}-{at}"), "bedrag": 1})
            })
            .collect();
        fake.asked.lock().unwrap().clear();
        let call = json!({
            "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010", "bankregel_id": 780, "betalingen": paid
        });
        let id = talk.call("mutatie_toevoegen", call).await.id();
        let asked = fake.asked.lock().unwrap().clone();
        let names: Vec<usize> = (0..asked.len())
            .filter(|at| asked[*at].starts_with("GET relatie/"))
            .collect();
        assert_eq!(names.len(), read, "{asked:?}");
        let bank = asked.iter().position(|a| a.contains("import/")).unwrap();
        assert!(names.iter().all(|at| *at < bank), "{asked:?}");
        assert_eq!(facts(&fake, id)["about"].is_null(), read == 0);
        talk.call("akkoord_intrekken", json!({"voorstel_id": id}))
            .await;
    }
}

/// Somebody else changed the mutatie while the names were read. The edit writes all of it, so it is made of what is there after that.
#[tokio::test]
async fn an_edit_is_made_of_what_was_read_last() {
    let fake = with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    fake.edits("HE-26-4417");
    let edit = json!({"nr": 3908, "boekstuk": "B-7"});
    let id = talk.call("mutatie_wijzigen", edit).await.id();
    let mut other = fake.answers.lock().unwrap()["GET mutatie/nr/3908/model"].clone();
    other["mutatie"]["omschrijving"] = json!("Hout, tweede levering");
    fake.meanwhile("GET relatie/812", 1, "GET mutatie/nr/3908/model", other);
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let now = waits_again(&fake.state, id).await;
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    assert!(
        now.lines
            .iter()
            .any(|l| l.value == "«Hout, tweede levering»"),
        "{:?}",
        now.lines
    );
}

/// An edit after which nobody can say the btw or the total any more takes neither away.
#[tokio::test]
async fn an_edit_does_not_take_the_btw_away() {
    let fake = with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let regel = |at: u64, bedrag: f64, code: &str| json!({"index": at, "tegenRekening": 70, "btwCode": code, "bedrag": bedrag});
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 1, "datum": "2026-11-06T00:00:00", "rekening": 16, "relatieId": 812, "factuur": "F1", "omschrijving": "Hout", "inEx": "EX"},
            "mutatieRegels": [regel(0, 100.0, "HOOG_INK_21")]
        }),
    );
    let regels = |all: &[(f64, &str)]| -> Value {
        let regel = |(bedrag, code): &(f64, &str)| json!({"tegenrekening": "7010", "bedrag": bedrag, "btw_code": code});
        all.iter().map(regel).collect()
    };
    let cases = [
        (
            json!({"bedragen": "incl"}),
            vec![
                "Btw: 17,36",
                "Btw was: 21,00",
                "Totaal: 100,00",
                "Totaal was: 121,00",
            ],
            false,
        ),
        (
            json!({"bedragen": "incl", "regels": regels(&[(100.0, "HOOG_INK_21"), (100.0, "HOOG_INK_21")])}),
            vec![
                "Btw: rekent e-Boekhouden uit",
                "Btw was: 21,00",
                "Totaal: 200,00",
            ],
            false,
        ),
        (
            json!({"regels": regels(&[(100.0, "HOOG_INK_21"), (3.5, "HOOG_INK_21")])}),
            vec![
                "Btw: rekent e-Boekhouden uit",
                "Btw was: 21,00",
                "Totaal: 103,50 excl. btw; de btw rekent e-Boekhouden uit",
                "Totaal was: 121,00",
            ],
            false,
        ),
        // Without any btw on it there is none any more.
        (
            json!({"regels": regels(&[(100.0, "GEEN")])}),
            vec!["Totaal: 100,00", "Vervalt: Btw: 21,00"],
            true,
        ),
    ];
    for (mut call, says, gone) in cases {
        call["nr"] = json!(3908);
        let id = talk.call("mutatie_wijzigen", call).await.id();
        let words = words(&fake, id);
        for line in says {
            assert!(words.contains(&line.to_owned()), "{line}: {words:?}");
        }
        assert_eq!(words.iter().any(|w| w.starts_with("Vervalt: ")), gone);
        talk.call("akkoord_intrekken", json!({"voorstel_id": id}))
            .await;
    }
}

/// An old amount with parts of a cent: nobody could say its btw, which is something else than that there was none.
#[tokio::test]
async fn an_old_btw_nobody_could_say_is_not_said_to_be_none() {
    let fake = with_btw(Rights::ASK).await;
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 1, "datum": "2026-11-06T00:00:00", "rekening": 16, "relatieId": 812, "factuur": "F1", "omschrijving": "Hout", "inEx": "EX"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 70, "btwCode": "HOOG_INK_21", "bedrag": 12.345}]
        }),
    );
    let call = json!({"nr": 3908, "regels": [{"tegenrekening": "7010", "bedrag": 100, "btw_code": "HOOG_INK_21"}]});
    let id = fake.talk().await.call("mutatie_wijzigen", call).await.id();
    let words = words(&fake, id);
    for says in ["Btw: 21,00", "Btw was: rekent e-Boekhouden uit"] {
        assert!(words.contains(&says.to_owned()), "{says}: {words:?}");
    }
}

/// What the total is said to be is what is laid beside the bank line. With a btw nobody here can work out there is no total, and then
/// it only warns when the amounts do not come to the line.
#[tokio::test]
async fn the_total_beside_a_bank_line() {
    let fake = with_btw(Rights::ASK).await;
    fake.answer(
        "GET import/gridtable",
        bank_lines(json!([[780, "2026-12-21T00:00:00", -121.0, "DE EIK", 11]])),
    );
    let talk = fake.talk().await;
    for (bedragen, bedrag, code, warns) in [
        ("excl", 100.0, "HOOG_INK_21", None),
        ("excl", 90.0, "HOOG_INK_21", Some("(108,90)")),
        ("excl", 100.0, "VERL_INK", Some("rekent e-Boekhouden uit")),
        ("incl", 121.0, "VERL_INK", None),
        ("incl", 100.0, "VERL_INK", Some("rekent e-Boekhouden uit")),
    ] {
        let call = json!({
            "soort": "geld_uitgegeven", "datum": "2026-12-21", "rekening": "1010", "omschrijving": "Hout", "bankregel_id": 780,
            "bedragen": bedragen, "regels": [{"tegenrekening": "7010", "bedrag": bedrag, "btw_code": code}]
        });
        let id = talk.call("mutatie_toevoegen", call).await.id();
        let words = words(&fake, id);
        let warning = words.iter().find(|w| w.starts_with("Let op: "));
        match warns {
            None => assert_eq!(warning, None, "{bedragen} {code}"),
            Some(says) => assert!(warning.unwrap().contains(says), "{words:?}"),
        }
        talk.call("akkoord_intrekken", json!({"voorstel_id": id}))
            .await;
    }
}

/// A secret on a line of an invoice, or in the word of the client for its work: the proposal is not written, and the facts have
/// neither, also in the history. The user still reads the line as it goes out.
#[tokio::test]
async fn a_secret_in_the_facts_stays_out_of_the_files() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Beheer, wachtwoord: Zomer-2026!", "aantal": 1, "prijsExcl": 100.0}]),
    );
    let mut call = mail();
    call["label"] = json!("Mail, wachtwoord: Winter-2027!");
    let talk = fake.talk().await;
    let id = talk.call("factuur_mailen", call).await.id();
    assert!(fake.state.approvals.unkept(id));
    // The user reads the line as it goes out, as long as it waits.
    let line = |state: &AppState| {
        let said = state.approvals.get(id).unwrap().record.proposal.lines;
        said.iter()
            .find(|line| line.label == "Regel 1")
            .unwrap()
            .value
            .to_string()
    };
    assert!(line(&fake.state).contains("Zomer-2026"));
    let nowhere = |text: &str| {
        !text.contains("Zomer-2026")
            && !text.contains("Winter-2027")
            && !text.contains("Lente-2027")
    };
    let waits = written(&fake);
    assert!(waits.contains("Beheer") && nowhere(&waits), "{waits}");
    // It became another: what it was and what it is stand in the sentence that says so.
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Beheer, wachtwoord: Lente-2027!", "aantal": 1, "prijsExcl": 100.0}]),
    );
    fake.state.approvals.look(id).unwrap().await.unwrap();
    assert!(line(&fake.state).contains("Lente-2027"));
    let differs = written(&fake);
    assert!(nowhere(&differs), "{differs}");
    // Also when it is over, and after a restart.
    assert!(fake.state.approvals.decide(id, false, now_ms()));
    assert!(nowhere(&written(&fake)));
    let again = fake.killed_and_started().await;
    let history = format!("{:?}", again.state.approvals.get(id).unwrap());
    assert!(nowhere(&history) && history.contains("Beheer"), "{history}");

    // One that waits is compared with all of it.
    let id = talk.call("factuur_mailen", mail()).await.id();
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Beheer, wachtwoord: Herfst-2026!", "aantal": 1, "prijsExcl": 100.0}]),
    );
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(waits_again(&fake.state, id).await.revision, 2);
    assert!(fake.sent().is_empty());
}

/// The other tools for an invoice say who it is for, and what comes in the books of it.
#[tokio::test]
async fn an_invoice_that_is_changed_or_processed_says_who_it_is_for() {
    let fake = with_btw(Rights::ASK).await;
    for (key, value) in [
        (
            "GET factuur/12",
            json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 121.0, "inEx": "EX", "sjabloonId": 1, "datum": {"day": 24, "month": 11, "year": 2026}, "termijn": 30}),
        ),
        (
            "GET factuuritem/griditems",
            json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijsExcl": 100.0, "prijsIncl": 121.0, "btwCode": "HOOG_VERK_21", "tegenRekeningId": 80, "volgorde": 1}]),
        ),
        (
            "GET grootboekrekening/gridtable",
            grid(
                &["id", "code", "omschrijving", "categorie", "inactief"],
                json!([
                    [13, "1300", "Debiteuren", "Debiteuren", false],
                    [80, "8000", "Omzet", "Winst en Verlies", false]
                ]),
            ),
        ),
        ("GET factuur/nextfactuurnummer", json!("F00013")),
        (
            "GET factuursetting",
            json!({"factuurSjabloonId": 1, "verwerken": false}),
        ),
        (
            "GET factuur/normaal/gridtable",
            grid(
                &[
                    "id",
                    "verwerkt",
                    "datum",
                    "nummer",
                    "relatie",
                    "bedragExcl",
                    "bedragIncl",
                ],
                json!([[
                    12,
                    null,
                    "2026-11-24T00:00:00",
                    "F00012",
                    "Houthandel De Eik",
                    100.0,
                    121.0
                ]]),
            ),
        ),
    ] {
        fake.answer(key, value);
    }
    let talk = fake.talk().await;
    for (tool, call, total) in [
        ("factuur_wijzigen", json!({"id": 12, "kenmerk": "K1"}), None),
        ("factuur_crediteren", json!({"id": 12}), None),
        ("factuur_verwerken", json!({"id": 12}), Some("12100")),
    ] {
        let id = talk.call(tool, call).await.id();
        let facts = facts(&fake, id);
        assert_eq!(facts["about"], "Houthandel De Eik", "{tool}");
        assert_eq!(facts["total"].as_str(), total, "{tool}");
        let title = fake.state.approvals.get(id).unwrap().record.proposal.title;
        assert_eq!(facts["what"], title.as_str(), "{tool}");
    }
    // e-Boekhouden took it and does not say whether it did it: that is not failed, for nobody knows.
    for answer in [json!({"verwerkt": 0}), json!({"verwerkt": 2})] {
        fake.answer("POST factuur/bulkverwerk", answer);
        let id = talk.call("factuur_verwerken", json!({"id": 12})).await;
        let approvals = &fake.state.approvals;
        let id = if id.error {
            approvals.last_id()
        } else {
            id.id()
        };
        let now = approvals.get(id).unwrap().record.proposal.revision;
        assert_eq!(approvals.approve_shown(id, now, now_ms()), Ok(()));
        let record = fake.ended(id).await;
        assert_eq!(record.status, Status::Unknown, "{record:?}");
        let note = record.note.unwrap();
        assert!(
            note.contains("zei niet duidelijk of de factuur is verwerkt"),
            "{note}"
        );
        assert!(note.contains("bij de facturen, op nummer"), "{note}");
    }
}

/// What is only in the facts is compared too: an older version of a tool that drew something else.
#[tokio::test]
async fn facts_that_differ_are_another_version() {
    let shown = |total: i64| crate::approvals::Shown {
        facts: Some(crate::facts::Facts {
            total: Some(crate::facts::Cents(total)),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(super::super::differs(&shown(100), &shown(100)).is_empty());
    let found = super::super::differs(&shown(100), &shown(200));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].label, "De gegevens, total");
    let none = crate::approvals::Shown::default();
    assert!(super::super::differs(&none, &shown(100)).is_empty());
}

/// Of a payment that 0.17.0 kept only the words are equal that it had for that very one. One that changes a mutation is called by its
/// number, then as now, so the kind of a payment is no word for it.
#[tokio::test]
async fn only_the_words_of_before_for_this_very_payment_are_equal() {
    let shown = |about: &str, what: &str, other: &str| crate::approvals::Shown {
        body: json!({"mutatie": {"soort": 4}}),
        facts: Some(crate::facts::Facts {
            about: Some(about.into()),
            what: Some(what.into()),
            total: Some(crate::facts::Cents(200)),
            mail: None,
            booking: Some(crate::facts::Booking {
                relation: None,
                day: "2026-12-22".into(),
                term_days: None,
                invoice: None,
                account: crate::facts::Ledger {
                    code: "1010".into(),
                    name: "Bank".into(),
                },
                text: None,
                with_vat: true,
                lines: Vec::new(),
                payments: [(812, "De Eik"), (900, other)]
                    .map(|(id, name)| crate::facts::Payment {
                        relation: crate::facts::Relation {
                            id,
                            name: Some(name.into()),
                        },
                        invoice: Some("HE-1".into()),
                        amount: crate::facts::Cents(100),
                    })
                    .into(),
                vat: None,
                bank: None,
            }),
        }),
        ..Default::default()
    };
    let (then, now) = ("De Eik en 1 andere", "De Eik, 2 relaties");
    let (sent, two, change) = (
        "Factuurbetaling verstuurd",
        "2 betaalde facturen",
        "Mutatie 3908 wijzigen",
    );
    for (was, is, found) in [
        (shown(then, sent, "De Eik"), shown(now, two, "De Eik"), 0),
        (
            shown(then, change, "De Eik"),
            shown(now, change, "De Eik"),
            0,
        ),
        (shown(then, sent, "De Eik"), shown(now, change, "De Eik"), 1),
        (shown(then, change, "De Eik"), shown(now, two, "De Eik"), 1),
        (shown("De Es", sent, "De Eik"), shown(now, two, "De Eik"), 1),
        // Whose they are and what they come to say whether something changed.
        (shown(then, sent, "De Es"), shown(now, two, "De Eik"), 1),
    ] {
        let differs = super::super::differs(&was, &is);
        assert_eq!(differs.len(), found, "{differs:?}");
    }
}

/// After as many days as the user keeps things, what it was about and what the client called it are gone.
#[tokio::test]
async fn facts_and_label_go_with_the_contents() {
    let fake = with_btw(Rights::ASK).await;
    let mut call = wood();
    call["label"] = json!("Inkoop december");
    let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
    assert!(fake.state.approvals.decide(id, false, now_ms()));
    let day = 24 * 60 * 60 * 1000;
    fake.state
        .approvals
        .forget_contents(now_ms() + 91 * day, 90);
    let left = fake.state.approvals.get(id).unwrap();
    assert!(left.record.forgotten && left.facts.is_none());
    assert_eq!(left.record.proposal.label, "");
}

/// Somebody gave the invoice to another relatie while the name of the first was read: that name says nothing any more.
#[tokio::test]
async fn an_invoice_that_went_to_another_relatie_is_not_named_after_the_first() {
    let fake = with_btw(Rights::ASK).await;
    let factuur = |relatie: u64| json!({"id": 12, "nummer": "F00012", "relatieId": relatie, "totaal": 121.0, "inEx": "EX", "sjabloonId": 1, "datum": {"day": 24, "month": 11, "year": 2026}, "termijn": 30});
    fake.answer("GET factuur/12", factuur(3));
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijsExcl": 100.0, "prijsIncl": 121.0, "btwCode": "HOOG_VERK_21", "tegenRekeningId": 70, "volgorde": 1}]),
    );
    fake.answer("GET factuur/nextfactuurnummer", json!("F00013"));
    fake.answer(
        "GET factuursetting",
        json!({"factuurSjabloonId": 1, "verwerken": false}),
    );
    let talk = fake.talk().await;
    for (tool, call) in [
        ("factuur_wijzigen", json!({"id": 12, "kenmerk": "K1"})),
        ("factuur_crediteren", json!({"id": 12})),
    ] {
        fake.answer("GET factuur/12", factuur(3));
        fake.meanwhile("GET relatie/3", 1, "GET factuur/12", factuur(900));
        let id = talk.call(tool, call).await.id();
        let title = fake.state.approvals.get(id).unwrap().record.proposal.title;
        let facts = facts(&fake, id);
        assert!(facts["about"].is_null(), "{tool}: {facts}");
        assert_eq!(facts["what"], title.as_str());
    }
}

/// The moment from which it counts how old a look is, is that of the first read an edit is made of. When what comes after that takes too
/// long nothing leaves.
#[tokio::test]
async fn an_edit_counts_from_the_read_it_is_made_of() {
    let fake = with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let mutatie = json!({
        "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Hout", "inEx": "IN"},
        "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 100}]
    });
    fake.answer("GET mutatie/nr/3908/model", mutatie);
    let open = || {
        let columns = ["id", "relatieId", "mutFactuur", "teOntvangen", "datum"];
        grid(
            &columns,
            json!([[1, 812, "F1", 100.0, "2026-11-01T00:00:00"]]),
        )
    };
    fake.answer("GET openpost/gridtable/openpost", open());
    let call = json!({"nr": 3908, "soort": "factuurbetaling_verstuurd", "betalingen": [{"relatie_id": 812, "factuur": "F1", "bedrag": 100}]});
    let id = talk.call("mutatie_wijzigen", call).await.id();
    let asked = |key: &str| {
        let asked = fake.asked.lock().unwrap();
        asked.iter().filter(|a| *a == key).count()
    };
    let before = asked("GET openpost/gridtable/openpost");
    // The read of the open invoices takes longer than a look may be old.
    fake.state.set_fresh(Duration::from_millis(300));
    let slow = json!({"__wait": true, "then": open()});
    fake.answer("GET openpost/gridtable/openpost", slow);
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    for turn in 1..=2 {
        for _ in 0..500 {
            if asked("GET openpost/gridtable/openpost") >= before + turn {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
        fake.go_on.add_permits(1);
    }
    let now = waits_again(&fake.state, id).await;
    assert!(
        now.lines[0].value.contains("te veel tijd"),
        "{:?}",
        now.lines[0]
    );
    assert!(fake.sent().is_empty());
    // Read once for each look, and not once more after it.
    assert_eq!(asked("GET openpost/gridtable/openpost"), before + 2);
    fake.state.set_fresh(FRESH);
    fake.answer("GET openpost/gridtable/openpost", open());
    fake.answer("PUT mutatie", json!({"mutNr": 3908}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Done);
}

/// All that is written and all that goes out: every file in the data folder, the export of the history and the one of the requests.
fn written(fake: &Fake) -> String {
    fake.state.approvals.save().unwrap();
    let log = crate::logstore::log_file(&fake.dir);
    if !log.exists() {
        fake.state.log.open(log.clone());
    }
    fake.state.log.save().unwrap();
    let mut all = String::new();
    let (mut folders, mut files) = (vec![fake.dir.clone()], 0);
    while let Some(folder) = folders.pop() {
        for one in std::fs::read_dir(folder).unwrap().flatten() {
            let path = one.path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let mut text = String::new();
            let mut packed = flate2::read::GzDecoder::new(&bytes[..]);
            match std::io::Read::read_to_string(&mut packed, &mut text) {
                Ok(_) => files += 1,
                Err(_) => text = String::from_utf8_lossy(&bytes).into_owned(),
            }
            all += &text;
        }
    }
    assert!(files >= 1 && log.exists(), "the history and the requests");
    let now = chrono::Local::now();
    all += &fake
        .state
        .approvals
        .export_lines(&[], &now)
        .unwrap()
        .concat();
    let input = crate::logstore::ExportInput {
        traces: &[],
        accounts: &[],
        hidden: &[],
        exported_at: now,
    };
    all + &crate::logstore::export_lines(&fake.state.log, &input)
        .unwrap()
        .concat()
}

/// What is another in a line stands on its own as a piece of it. That can begin after the word a secret is known by, and have the secret in it.
#[tokio::test]
async fn a_secret_in_a_piece_of_a_line_stays_out_of_the_files() {
    for between in [0, 5, 8, 10, 12, 15] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let line = |ends: &str| {
            let text = format!(
                "Beheer, wachtwoord: Lente-2027! {}{ends}",
                "x ".repeat(between)
            );
            json!([{"id": 1, "omschrijving": text, "aantal": 1, "prijsExcl": 100.0}])
        };
        fake.answer("GET factuuritem/griditems", line("hier"));
        let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
        fake.answer("GET factuuritem/griditems", line("daar"));
        fake.state.approvals.look(id).unwrap().await.unwrap();
        let now = waits_again(&fake.state, id).await;
        let told = now.lines[0].value.to_string();
        assert!(told.contains("Regel 1 is veranderd"), "{told}");
        let all = written(&fake);
        assert!(
            all.contains("Beheer") && !all.contains("Lente-2027"),
            "{between}: {all}"
        );
    }
}

/// What e-Boekhouden gives back of a change is kept as well, and can have the same line in it.
#[tokio::test]
async fn a_secret_in_the_answer_stays_out_of_the_history() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    fake.answer(
        "POST mutatie",
        json!({"mutNr": 3908, "omschrijving": "Beheer, wachtwoord: Zomer-2026!"}),
    );
    let said = fake.talk().await.call("mutatie_toevoegen", booking()).await;
    assert!(!said.error, "{}", said.text);
    let lines = fake
        .state
        .approvals
        .export_lines(&[], &chrono::Local::now())
        .unwrap()
        .concat();
    assert!(
        lines.contains("3908") && !lines.contains("Zomer-2026"),
        "{lines}"
    );
}

/// A history of a version before this has it in its words: it goes from the file at the first save.
#[tokio::test]
async fn a_secret_in_an_old_history_goes() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    assert!(fake.state.approvals.decide(id, false, now_ms()));
    fake.state.approvals.save().unwrap();
    let file = crate::approvals::history_file(&fake.dir);
    let read = || {
        let bytes = std::fs::read(&file).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut text)
            .unwrap();
        text
    };
    let mut old: Value = serde_json::from_str(&read()).unwrap();
    old["records"][0]["lines"][0]["value"] = json!("Beheer, wachtwoord: Zomer-2026!");
    crate::logstore::write_gz(&file, &old).unwrap();
    assert!(read().contains("Zomer-2026"));
    let again = crate::approvals::Approvals::default();
    again.open(file.clone());
    assert!(again.get(id).is_some() && again.save().unwrap());
    assert!(
        read().contains("Beheer") && !read().contains("Zomer-2026"),
        "{}",
        read()
    );
}

/// A number of an invoice is what somebody typed, and can hold anything. It is what a change is known by as well.
#[tokio::test]
async fn a_secret_in_a_number_stays_out_of_the_files() {
    let (fake, mut call) = super::goes_out::example("aanmaning_versturen", 0).await;
    const NUMBER: &str = "wachtwoord: Zomer-2026!";
    let mut posts = fake.answers.lock().unwrap()["GET openpost/gridtable/openpost"].clone();
    posts["data"][0][0] = json!(NUMBER);
    fake.answer("GET openpost/gridtable/openpost", posts);
    call["posten"][0]["factuur"] = json!(NUMBER);
    let id = fake
        .talk()
        .await
        .call("aanmaning_versturen", call)
        .await
        .id();
    fake.state.approvals.decide(id, false, now_ms());
    let all = written(&fake);
    assert!(
        all.contains("Bakkerij Jansen") && !all.contains("Zomer-2026"),
        "{all}"
    );
}
