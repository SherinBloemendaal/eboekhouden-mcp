//! What moves money, or what an invoice comes to: each thing that decides it is said, and a yes is for that and nothing else.

use super::*;

const COLLECT: &str = "incassobestand_maken";
const OWN: &str = "NL20INGB0001234567";
const EIK: &str = "NL91ABNA0417164300";
const OOST: &str = "NL02ABNA0123456789";
const CONTRACT: &str = "NL00ZZZ123456780000";

/// A direct debit file as a bank takes it (pain.008), of each of these an amount.
fn debits(own: &str, contract: &str, each: &[(&str, &str)]) -> String {
    let one = |(iban, amount): &(&str, &str)| {
        format!(
            "<DrctDbtTxInf><PmtId><EndToEndId>F1</EndToEndId></PmtId><InstdAmt Ccy=\"EUR\">{amount}</InstdAmt><DrctDbtTx><MndtRltdInf><MndtId>M1</MndtId></MndtRltdInf></DrctDbtTx><Dbtr><Nm>Iemand</Nm></Dbtr><DbtrAcct><Id><IBAN>{iban}</IBAN></Id></DbtrAcct></DrctDbtTxInf>"
        )
    };
    let each: String = each.iter().map(one).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Document xmlns=\"urn:iso:std:iso:20022:tech:xsd:pain.008.001.02\"><CstmrDrctDbtInitn><GrpHdr><MsgId>1</MsgId></GrpHdr><PmtInf><PmtInfId>1</PmtInfId><ReqdColltnDt>2099-12-30</ReqdColltnDt><Cdtr><Nm>Studio Noord</Nm></Cdtr><CdtrAcct><Id><IBAN>{own}</IBAN></Id></CdtrAcct><CdtrSchmeId><Id><PrvtId><Othr><Id>{contract}</Id><SchmeNm><Prtry>SEPA</Prtry></SchmeNm></Othr></PrvtId></Id></CdtrSchmeId>{each}</PmtInf></CstmrDrctDbtInitn></Document>"
    )
}

/// Two invoices are ready: F00012 of De Eik and F00013 of Bakkerij Oost.
async fn with_debits() -> (Fake, std::path::PathBuf) {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    let relatie = |id: u64, name: &str, iban: &str| json!({"id": id, "bedrijf": name, "email": "info@deeik.example", "iban": iban});
    let ready = grid(
        &["nummer", "bedrijf", "bedrag", "machtigingMessage"],
        json!([
            ["F00012", "Houthandel De Eik", 121.0, ""],
            ["F00013", "Bakkerij Oost", 60.5, ""]
        ]),
    );
    for (key, value) in [
        ("GET relatie/3", relatie(3, "Houthandel De Eik", EIK)),
        ("GET relatie/4", relatie(4, "Bakkerij Oost", OOST)),
        (
            "GET factuur/normaal/gridtable",
            grid(&["id", "nummer"], json!([[12, "F00012"], [13, "F00013"]])),
        ),
        (
            "GET administratie/incassoinfo",
            json!({"iban": OWN, "incassoContractId": CONTRACT}),
        ),
        (
            "GET factuur/incassoinfo",
            json!({"aantal": 2, "bedrag": 181.5}),
        ),
        ("GET factuur/machtiginggrid", ready),
        ("GET incassobestand/create", json!("incasso.xml")),
        (
            "GET incassobestand/download/incasso.xml",
            json!({"__raw": debits(OWN, CONTRACT, &[(EIK, "121.00"), (OOST, "60.50")])}),
        ),
    ] {
        fake.answer(key, value);
    }
    let folder = std::env::temp_dir().join(format!("ebmcp-incasso-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    (fake, folder)
}

/// Asks for the day that stands in the file of `debits`.
fn on_the_day(folder: &std::path::Path) -> Value {
    json!({"map": folder, "uitvoerdatum": "2099-12-30"})
}

fn files(folder: &std::path::Path) -> usize {
    std::fs::read_dir(folder).unwrap().count()
}

/// The IBAN of a customer is another one after the yes: it was never shown, so nobody said yes to it.
#[tokio::test]
async fn another_account_to_collect_from_is_asked_anew() {
    let (fake, folder) = with_debits().await;
    let id = fake
        .talk()
        .await
        .call(COLLECT, on_the_day(&folder))
        .await
        .id();
    fake.answer(
        "GET relatie/4",
        json!({"id": 4, "bedrijf": "Bakkerij Oost", "iban": "NL39RABO0300065264"}),
    );
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(
        format!("{:?}", now.stopped).contains("NL39RABO0300065264"),
        "{:?}",
        now.stopped
    );
    assert_eq!(files(&folder), 0);
}

/// What e-Boekhouden put in the file is something else than what was said yes to: nobody gets that file.
#[tokio::test]
async fn a_file_that_collects_something_else_is_not_kept() {
    for (made, why) in [
        (
            debits(
                OWN,
                CONTRACT,
                &[(EIK, "121.00"), ("NL39RABO0300065264", "60.50")],
            ),
            "NL39RABO0300065264",
        ),
        (debits(OWN, CONTRACT, &[(EIK, "181.50")]), OOST),
        (
            debits(OWN, CONTRACT, &[(EIK, "60.50"), (OOST, "121.00")]),
            "60,50",
        ),
        (
            debits(EIK, CONTRACT, &[(EIK, "121.00"), (OOST, "60.50")]),
            "op NL91ABNA0417164300",
        ),
        (
            debits(
                OWN,
                "NL00ZZZ999999990000",
                &[(EIK, "121.00"), (OOST, "60.50")],
            ),
            "incassocontract",
        ),
        ("<Document>pain.008</Document>".to_owned(), "niet lezen"),
    ] {
        let (fake, folder) = with_debits().await;
        fake.answer(
            "GET incassobestand/download/incasso.xml",
            json!({"__raw": made}),
        );
        let id = fake
            .talk()
            .await
            .call(COLLECT, on_the_day(&folder))
            .await
            .id();
        assert!(fake.state.approvals.decide(id, true, 1));
        let ended = fake.ended(id).await;
        let said = format!("{:?} {:?}", ended.error, ended.note);
        for part in [
            why,
            "«incasso.xml»",
            "niet opgeslagen",
            "niet meer klaar voor incasso",
        ] {
            assert!(said.contains(part), "{part}: {said}");
        }
        assert_eq!(ended.status, Status::Failed);
        assert_eq!(files(&folder), 0, "{why}");
    }
}

const HOURS: &str = "uren_bij_factuur";

/// Hours with this price an hour, that go on invoice F00012 of De Eik.
fn hours(rate: f64) -> Value {
    grid(
        &[
            "id",
            "datum",
            "facturabel",
            "medewerker",
            "project",
            "projectId",
            "activiteit",
            "aantalUren",
            "uurtarief",
            "aantalKilometers",
            "kilometertarief",
            "factuur",
            "opmerkingen",
        ],
        json!([[
            7,
            "2026-11-10T00:00:00",
            true,
            "Lisa",
            "Website",
            10,
            "Ontwerp",
            2,
            rate,
            10,
            0.23,
            null,
            "Overleg"
        ]]),
    )
}

async fn with_hours() -> Fake {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    for (key, value) in [
        (
            "GET factuur/searchexisting",
            json!([{"factuurId": 12, "factuurNummer": "F00012", "relatieBedrijf": "Houthandel De Eik", "factuurDatum": "2026-11-01T00:00:00"}]),
        ),
        (
            "GET uur/7",
            json!({"id": 7, "gebruikerId": 3, "datum": "2026-11-10T00:00:00", "projectId": 10, "activiteitId": 20, "aantalUren": 2, "aantalKilometers": 10}),
        ),
        (
            "GET project/10",
            json!({"project": {"id": 10, "naam": "Website", "relatieId": 3, "actief": true}, "users": [3]}),
        ),
        ("GET activiteit/20", json!({"id": 20, "naam": "Ontwerp"})),
        (
            "GET project/rel",
            json!([{"id": 10, "naam": "Website", "relatieId": 3, "relatieBedrijf": "Houthandel De Eik"}]),
        ),
        ("GET uur/factureren/gridtable", hours(80.0)),
        ("POST uur/bestaand/factureren", json!(true)),
    ] {
        fake.answer(key, value);
    }
    fake
}

/// The price of an hour, or the invoice it goes on, is another one after the yes.
#[tokio::test]
async fn another_rate_is_asked_anew() {
    for (key, value, told) in [
        ("GET uur/factureren/gridtable", hours(180.0), "180"),
        (
            "GET factuuritem/griditems",
            json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 900.0}]),
            "900",
        ),
    ] {
        let fake = with_hours().await;
        let id = fake
            .talk()
            .await
            .call(HOURS, json!({"factuurnummer": "F00012", "uur_ids": [7]}))
            .await
            .id();
        fake.answer(key, value);
        assert!(fake.state.approvals.decide(id, true, 1));
        let now = waits_again(&fake.state, id).await;
        assert!(fake.sent().is_empty(), "{:?}", fake.sent());
        assert!(
            format!("{:?}", now.stopped).contains(told),
            "{:?}",
            now.stopped
        );
    }
}

pub(super) const SUBSCRIPTIONS: &str = "abonnementen_factureren";
/// Where the request of it begins. The stand-in has no hub, so it goes no further, and that it was tried is enough.
const TRIED: &str = "POST hub/factuur/abonnementenfactureren/negotiate";

fn subscriptions(many: u64) -> Value {
    let one = |id: u64| {
        json!([
            id,
            format!("Hosting {id}"),
            "Houthandel De Eik",
            3,
            12.5,
            15.13,
            15.13,
            "2025-01-01T00:00:00",
            "2026-01-01T00:00:00",
            null,
            "Jaar",
            1.04,
            1,
            0,
            1,
            0
        ])
    };
    grid(
        &[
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
            "perMonth",
            "emailen",
            "geenFactuur",
            "incasso",
            "printen",
        ],
        (1..=many).map(one).collect(),
    )
}

pub(super) async fn with_subscriptions(many: u64) -> Fake {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let mut ledgers = fake.answers.lock().unwrap()["GET grootboekrekening/gridtable"].clone();
    ledgers["data"].as_array_mut().unwrap().push(json!([
        13,
        "1300",
        "Debiteuren",
        "Debiteuren",
        false
    ]));
    fake.answer("GET grootboekrekening/gridtable", ledgers);
    fake.answer("GET abonnement/gridtable", subscriptions(many));
    fake.answer(
        "GET factuur/expiredabonnementencount",
        json!({"expired": many}),
    );
    fake.answer("GET relatie/3", json!({"id": 3, "bedrijf": "Houthandel De Eik", "email": "info@deeik.example", "iban": EIK}));
    for id in 1..=many {
        fake.answer(&format!("GET abonnement/{id}"), json!({"id": id, "relatieId": 3, "nummer": format!("Hosting {id}"), "inEx": "EX", "emailSjabloonId": 5}));
        fake.answer(
            &format!("GET factuuritem/griditems {id}"),
            json!([{"id": id, "omschrijving": "Hosting van de website", "aantal": 1, "btw": "HOOG_VERK_21", "prijsExcl": 12.5, "prijsIncl": 15.13}]),
        );
    }
    fake
}

/// What the invoices will say, or who they are collected from, is another one after the yes, with the amounts in the list as they were.
#[tokio::test]
async fn another_line_of_a_subscription_is_asked_anew() {
    for (key, value, told) in [
        (
            "GET factuuritem/griditems 2",
            json!([{"id": 2, "omschrijving": "Iets heel anders", "aantal": 1, "btw": "HOOG_VERK_21", "prijsExcl": 12.5, "prijsIncl": 15.13}]),
            "Iets heel anders",
        ),
        // In no words of the line, and the invoice comes to something else by it.
        (
            "GET factuuritem/griditems 2",
            json!([{"id": 2, "omschrijving": "Hosting van de website", "aantal": 1, "btw": "LAAG_VERK_9", "prijsExcl": 12.5, "prijsIncl": 15.13}]),
            "LAAG_VERK_9",
        ),
        (
            "GET relatie/3",
            json!({"id": 3, "bedrijf": "Houthandel De Eik", "email": "info@deeik.example", "iban": OOST}),
            OOST,
        ),
        (
            "GET abonnement/1",
            json!({"id": 1, "relatieId": 3, "nummer": "Hosting 1", "inEx": "EX", "emailSjabloonId": 6}),
            "emailSjabloonId",
        ),
    ] {
        let fake = with_subscriptions(2).await;
        let id = fake.talk().await.call(SUBSCRIPTIONS, json!({})).await.id();
        fake.answer(key, value);
        assert!(fake.state.approvals.decide(id, true, 1));
        let now = waits_again(&fake.state, id).await;
        let asked = fake.asked.lock().unwrap().clone();
        assert!(
            !asked.iter().any(|one| one == TRIED),
            "{told}: it went to e-Boekhouden"
        );
        assert!(
            format!("{:?}", now.stopped).contains(told),
            "{told}: {:?}",
            now.stopped
        );
    }
}

/// What the words say, with each of the invoices and hours it is about.
#[tokio::test]
async fn the_words_say_what_decides_the_money() {
    let words = |fake: &Fake, id: u64| -> Vec<String> {
        let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
        lines
            .iter()
            .map(|line| format!("{}: {}", line.label, line.value))
            .collect()
    };
    let has = |words: &[String], one: &str| {
        assert!(words.iter().any(|line| line == one), "{one}: {words:#?}")
    };

    let (fake, folder) = with_debits().await;
    let id = fake
        .talk()
        .await
        .call(COLLECT, on_the_day(&folder))
        .await
        .id();
    let said = words(&fake, id);
    has(
        &said,
        &format!("Factuur «F00012»: 121,00 van «Houthandel De Eik», van rekening «{EIK}»"),
    );
    has(
        &said,
        &format!("Factuur «F00013»: 60,50 van «Bakkerij Oost», van rekening «{OOST}»"),
    );
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(files(&folder), 1, "a file that is right is kept");

    let fake = with_hours().await;
    let id = fake
        .talk()
        .await
        .call(HOURS, json!({"factuurnummer": "F00012", "uur_ids": [7]}))
        .await
        .id();
    let said = words(&fake, id);
    has(
        &said,
        "Urenregel 7: 2 uur à 80,00, 10 km à 0,23, 10-11-2026, «Lisa», «Website», «Ontwerp», «Overleg»",
    );
    has(
        &said,
        "Totaal volgens tarief: 162,30, zonder btw: 2 uur en 10 km",
    );
    has(&said, "Nu op de factuur: 121,00 incl. btw");

    let fake = with_subscriptions(2).await;
    let id = fake.talk().await.call(SUBSCRIPTIONS, json!({})).await.id();
    let said = words(&fake, id);
    has(
        &said,
        "Regels van abonnement 2: 1 x voor 12,50 per stuk excl. btw: «Hosting van de website»",
    );
    has(&said, &format!("Incasso van abonnement 1: «{EIK}»"));
}

/// Of more than can be read: a direct debit is not made, and the invoices of subscriptions say what the yes is not for.
#[tokio::test]
async fn more_than_can_be_read_is_said() {
    let (fake, folder) = with_debits().await;
    let many: Vec<Value> = (1..=21)
        .map(|n| json!([format!("F{n}"), "De Eik", 1.0, ""]))
        .collect();
    fake.answer(
        "GET factuur/incassoinfo",
        json!({"aantal": 21, "bedrag": 21.0}),
    );
    fake.answer(
        "GET factuur/machtiginggrid",
        grid(
            &["nummer", "bedrijf", "bedrag", "machtigingMessage"],
            json!(many),
        ),
    );
    let said = fake.talk().await.call(COLLECT, on_the_day(&folder)).await;
    assert!(
        said.error && said.text.contains("hoogstens 20"),
        "{}",
        said.text
    );

    let fake = with_subscriptions(16).await;
    let said = fake.talk().await.call(SUBSCRIPTIONS, json!({})).await;
    let why = &said.text;
    assert!(
        said.error && why.contains("Er zijn 16 abonnementen") && why.contains("hoogstens 15"),
        "{why}"
    );
    let asked = fake.asked.lock().unwrap();
    assert!(!asked.iter().any(|one| one.starts_with("GET abonnement/1")));
}

/// Of whom it is collected has to be known.
#[tokio::test]
async fn a_debit_of_nobody_knows_whom_is_not_made() {
    for (key, value, says) in [
        (
            "GET relatie/4",
            json!({"id": 4, "bedrijf": "Bakkerij Oost"}),
            "geen IBAN",
        ),
        (
            "GET factuur/13",
            json!({"id": 13, "nummer": "F00013", "relatieId": 4, "totaal": 60.5, "rekening": EIK}),
            "Zet de goede op beide plekken",
        ),
        (
            "GET factuur/machtiginggrid",
            grid(
                &["nummer", "bedrijf", "bedrag", "machtigingMessage"],
                json!([
                    ["F00012", "De Eik", 200.0, ""],
                    ["F00013", "Oost", -18.5, ""]
                ]),
            ),
            "niet te incasseren",
        ),
        (
            "GET factuur/normaal/gridtable",
            grid(&["id", "nummer"], json!([[12, "F00012"]])),
            "F00013",
        ),
        (
            "GET factuur/normaal/gridtable",
            grid(
                &["id", "nummer"],
                json!([[12, "F00012"], [13, "F00013"], [14, "f00013"]]),
            ),
            "2 verkoopfacturen",
        ),
        (
            "GET factuur/machtiginggrid",
            grid(
                &["nummer", "bedrijf", "bedrag", "machtigingMessage"],
                json!([
                    ["F00012", "De Eik", 121.0, "Machtiging ontbreekt"],
                    ["F00013", "Oost", 60.5, ""]
                ]),
            ),
            "Machtiging ontbreekt",
        ),
    ] {
        let (fake, folder) = with_debits().await;
        fake.answer(key, value);
        let said = fake.talk().await.call(COLLECT, on_the_day(&folder)).await;
        assert!(
            said.error && said.text.contains(says),
            "{says}: {}",
            said.text
        );
        assert!(fake.state.approvals.list().is_empty());
    }
}

/// Another invoice is ready while the accounts are read: what is shown would not be what goes in the file.
#[tokio::test]
async fn a_list_that_changes_while_it_is_read_is_not_shown() {
    let (fake, folder) = with_debits().await;
    fake.meanwhile(
        "GET relatie/4",
        1,
        "GET factuur/machtiginggrid",
        grid(
            &["nummer", "bedrijf", "bedrag", "machtigingMessage"],
            json!([
                ["F00012", "Houthandel De Eik", 121.0, ""],
                ["F00014", "Bakkerij Oost", 60.5, ""]
            ]),
        ),
    );
    let said = fake.talk().await.call(COLLECT, on_the_day(&folder)).await;
    assert!(
        said.error && said.text.contains("veranderden terwijl"),
        "{}",
        said.text
    );
    assert!(fake.state.approvals.list().is_empty());
}

/// The invoice has the account of its mandate, and its relatie none.
#[tokio::test]
async fn the_account_can_stand_with_the_invoice() {
    let (fake, folder) = with_debits().await;
    fake.answer(
        "GET relatie/4",
        json!({"id": 4, "bedrijf": "Bakkerij Oost"}),
    );
    fake.answer(
        "GET factuur/13",
        json!({"id": 13, "nummer": "F00013", "relatieId": 4, "totaal": 60.5, "rekening": "NL02 ABNA 0123 4567 89"}),
    );
    let call = json!({"map": folder, "uitvoerdatum": "2099-12-30"});
    let id = fake.talk().await.call(COLLECT, call).await.id();
    assert!(fake.state.approvals.decide(id, true, 1));
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Done);
    assert_eq!(files(&folder), 1);
}

/// The file has the bank collect on another day than was shown: it is not kept, and the user reads why in what came of the change.
#[tokio::test]
async fn a_file_of_another_day_is_not_kept() {
    for (made, why) in [
        (
            debits(OWN, CONTRACT, &[(EIK, "121.00"), (OOST, "60.50")]),
            "zou incasseren op «2099-12-30», en niet op 29-12-2099",
        ),
        (
            debits(OWN, CONTRACT, &[(EIK, "121.00"), (OOST, "60.50")])
                .replace("<ReqdColltnDt>2099-12-30</ReqdColltnDt>", ""),
            "niet bij elke incasso een datum",
        ),
    ] {
        let (fake, folder) = with_debits().await;
        fake.answer(
            "GET incassobestand/download/incasso.xml",
            json!({"__raw": made}),
        );
        let call = json!({"map": folder, "uitvoerdatum": "2099-12-29"});
        let id = fake.talk().await.call(COLLECT, call).await.id();
        assert!(fake.state.approvals.decide(id, true, 1));
        let ended = fake.ended(id).await;
        assert_eq!(ended.status, Status::Failed);
        let said = format!("{:?}", ended.error);
        assert!(
            said.contains(why) && said.contains("niet opgeslagen"),
            "{said}"
        );
        assert_eq!(files(&folder), 0);
    }
}

/// A user who may not see the relaties: of subscriptions that is said, and a debit file is not made, with the reason.
#[tokio::test]
async fn who_may_not_see_the_relaties_hears_that() {
    // To whom it goes, from whom it is collected, and who gets a copy.
    for (key, says) in [
        ("GET relatie/3", "mag de relatie niet zien"),
        ("GET emailsjabloonab", "wie er een kopie krijgt"),
    ] {
        let fake = with_subscriptions(2).await;
        fake.answer(key, json!({"__status": 403}));
        let said = fake.talk().await.call(SUBSCRIPTIONS, json!({})).await;
        assert!(
            said.error && said.text.contains(says),
            "{key}: {}",
            said.text
        );
        assert!(said.text.contains("Er is niets gemaakt"), "{}", said.text);
        assert_eq!(fake.state.approvals.list().len(), 0);
    }
    let (fake, folder) = with_debits().await;
    fake.answer("GET relatie/4", json!({"__status": 403}));
    let said = fake.talk().await.call(COLLECT, on_the_day(&folder)).await;
    assert!(
        said.error && said.text.contains("mag de relaties niet zien"),
        "{}",
        said.text
    );
}

/// The most subscriptions there can be, each of another relatie, with as many calls a minute as the program itself may.
async fn the_most() -> Fake {
    let fake = with_subscriptions(15).await;
    for id in 1..=15 {
        let relatie = 100 + id;
        fake.answer(&format!("GET abonnement/{id}"), json!({"id": id, "relatieId": relatie, "nummer": format!("Hosting {id}"), "inEx": "EX", "emailSjabloonId": 5}));
        fake.answer(
            &format!("GET relatie/{relatie}"),
            json!({"id": relatie, "bedrijf": "De Eik", "email": "info@deeik.example", "iban": EIK}),
        );
    }
    fake.state.client.at_most(crate::ebapi::PER_MINUTE);
    fake
}

/// How long a minute is in these two: what waits for a turn is as patient for its part.
/// Long enough to tell three quarters of it from all of it on a slow machine.
const MINUTE: Duration = Duration::from_secs(12);

/// A yes at once. The look reads all of it again in the same minute: it waits until there is room for all of that, and then goes at its first try.
#[tokio::test]
async fn the_most_and_a_yes_at_once() {
    let fake = the_most().await;
    fake.state.client.minute_is(MINUTE);
    // What decides would be too old with a wait in the middle of it.
    fake.state.set_fresh(MINUTE / 2);
    let start = std::time::Instant::now();
    let id = fake.talk().await.call(SUBSCRIPTIONS, json!({})).await.id();
    let looks = || {
        fake.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|one| *one == "GET relatie/115")
            .count()
    };
    assert_eq!(looks(), 1);
    assert!(fake.state.approvals.decide(id, true, 1));
    let tried = || fake.asked.lock().unwrap().iter().any(|one| one == TRIED);
    while !tried() {
        let status = fake.state.approvals.get(id).unwrap().record.status;
        assert_eq!(status, Status::Running, "it did not go");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        start.elapsed() > MINUTE * 9 / 10,
        "it had to wait: {:?}",
        start.elapsed()
    );
    assert_eq!(looks(), 2, "one look was enough");
}

/// The look before a question is not that patient: it comes before an app gives up on the call.
#[tokio::test]
async fn the_most_and_the_question_at_once() {
    let fake = the_most().await.serve(true).await;
    fake.state.client.minute_is(MINUTE);
    let talk = fake.talk_of(json!({"elicitation": {}})).await;
    let start = std::time::Instant::now();
    let id = talk
        .asked(SUBSCRIPTIONS, json!({}), "cancel", || {})
        .await
        .id();
    let again = json!({"voorstel_id": id});
    let said = talk
        .asked("akkoord_opnieuw_vragen", again, "cancel", || {})
        .await;
    assert_eq!(said.questions.len(), 1, "{}", said.text);
    // From the first call on: a patient one waits until all of a minute is over since then.
    let waited = start.elapsed();
    assert!(waited > MINUTE / 2 && waited < MINUTE, "{waited:?}");
}

/// The most there can be, each of another relatie: it fits in what a minute has.
#[tokio::test]
async fn the_most_subscriptions_fit_in_a_minute() {
    let fake = with_subscriptions(15).await;
    for id in 1..=15 {
        let relatie = 100 + id;
        fake.answer(&format!("GET abonnement/{id}"), json!({"id": id, "relatieId": relatie, "nummer": format!("Hosting {id}"), "inEx": "EX", "emailSjabloonId": 5}));
        fake.answer(
            &format!("GET relatie/{relatie}"),
            json!({"id": relatie, "bedrijf": "De Eik", "email": "info@deeik.example", "iban": EIK}),
        );
    }
    let id = fake.talk().await.call(SUBSCRIPTIONS, json!({})).await.id();
    let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    assert!(
        lines
            .iter()
            .any(|line| line.label == "Regels van abonnement 15")
    );
    let asked = fake.asked.lock().unwrap().len();
    assert!(asked <= 55, "{asked}");
}

/// An hour without a price is not one that costs nothing.
#[tokio::test]
async fn hours_without_a_price_have_no_total() {
    let fake = with_hours().await;
    let mut list = hours(80.0);
    list["data"][0][8] = json!(null);
    fake.answer("GET uur/factureren/gridtable", list);
    let call = json!({"factuurnummer": "F00012", "uur_ids": [7]});
    let id = fake.talk().await.call(HOURS, call).await.id();
    let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    let said = |label: &str| {
        let line = lines.iter().find(|line| line.label == label);
        line.unwrap().value.to_string()
    };
    assert!(said("Urenregel 7").starts_with("2 uur à onbekend tarief, 10 km à 0,23"));
    assert_eq!(
        said("Totaal volgens tarief"),
        "onbekend, zonder btw: 2 uur en 10 km"
    );
}

#[tokio::test]
async fn a_checked_collection_file_that_cannot_be_saved_is_only_partly_done() {
    let (fake, folder) = with_debits().await;
    let id = fake
        .talk()
        .await
        .call(COLLECT, on_the_day(&folder))
        .await
        .id();
    *fake.state.after_turn.lock().unwrap() = Some(Box::new(move || {
        std::fs::remove_dir(&folder).unwrap();
    }));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let record = fake.ended(id).await;
    assert_eq!(record.status, Status::Done);
    assert_eq!(
        crate::owner::tries::how_it_stands(&fake.state.approvals, id),
        crate::yes::Ended::NOT_KNOWN
    );
    let note = record.note.unwrap();
    assert!(
        note.contains("niet opgeslagen") && note.contains("Oude incassobestanden"),
        "{note}"
    );
}
