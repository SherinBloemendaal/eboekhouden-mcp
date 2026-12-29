//! A reminder that takes the invoices along as pdf. The request names only their numbers, and e-Boekhouden makes the pdf while it sends:
//! so each invoice is read, said and part of what a yes is for.

use super::*;

pub(super) const REMINDER: &str = "aanmaning_versturen";

fn open_posts(numbers: &[&str]) -> Value {
    let row = |number: &&str| json!([number, 7, "Bakkerij Jansen", 121.0, 121.0, "01-10-2026"]);
    grid(
        &[
            "mutFactuur",
            "relatieId",
            "bedrijf",
            "sBedrag",
            "teOntvangen",
            "sVervaldatum",
        ],
        numbers.iter().map(row).collect(),
    )
}

fn invoices(rows: &[(u64, &str)]) -> Value {
    let row = |(id, number): &(u64, &str)| {
        json!([
            id,
            null,
            "2026-09-01T00:00:00",
            number,
            "Bakkerij Jansen",
            100.0,
            121.0
        ])
    };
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
        rows.iter().map(row).collect(),
    )
}

fn lines(price: f64, discount: u64) -> Value {
    json!([{"id": 1, "omschrijving": "Brood", "aantal": 1, "btw": "HOOG_VERK_21", "prijsExcl": price, "korting": discount, "kortingIsPerc": true}])
}

pub(super) async fn with_reminders(numbers: &[&str]) -> Fake {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET openpost/gridtable/openpost", open_posts(numbers));
    fake.answer(
        "GET relatie/7",
        json!({"id": 7, "bedrijf": "Bakkerij Jansen", "email": "info@jansen.example"}),
    );
    fake.answer(
        "GET aanmaansjabloon/soort/E",
        json!([{"id": 5, "naam": "Eerste", "soort": "E"}]),
    );
    fake.answer(
        "GET aanmaansjabloon/5",
        json!({"id": 5, "naam": "Eerste", "onderwerp": "Herinnering", "tekstEmail": "<p>Beste klant</p>"}),
    );
    fake.answer(
        "POST OpenPost/aanmaning",
        json!({"sendEmails": 1, "noEmail": 0}),
    );
    // One of somebody else with a number that is like it stands before.
    fake.answer(
        "GET factuur/normaal/gridtable",
        invoices(&[(20, "F0010"), (21, "F001"), (22, "F002")]),
    );
    for (id, number) in [(21, "F001"), (22, "F002")] {
        fake.answer(
            &format!("GET factuur/{id}"),
            json!({"id": id, "nummer": number, "relatieId": 7, "inEx": "EX", "datum": {"day": 1, "month": 9, "year": 2026}, "termijn": 30, "totaal": 121.0}),
        );
        fake.answer(&format!("GET factuuritem/griditems {id}"), lines(100.0, 0));
    }
    fake
}

pub(super) fn reminder(numbers: &[&str], along: bool) -> Value {
    let post = |number: &&str| json!({"factuur": number, "relatie_id": 7});
    json!({"posten": numbers.iter().map(post).collect::<Vec<_>>(), "facturen_als_bijlage": along})
}

/// Somebody changes the invoice between the question and the yes. It would go out as it is then, and nobody saw that.
#[tokio::test]
async fn an_invoice_that_goes_along_and_changed_is_asked_anew() {
    let fake = with_reminders(&["F001", "F002"]).await;
    let talk = fake.talk().await;
    let id = talk
        .call(REMINDER, reminder(&["F001", "F002"], true))
        .await
        .id();
    fake.answer("GET factuuritem/griditems 22", lines(9000.0, 0));
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    assert!(
        format!("{:?}", now.stopped).contains("F002"),
        "{:?}",
        now.stopped
    );
}

/// Each pdf is named with what stands on it, also the discounts, and one yes sends the reminder once when nothing changed.
#[tokio::test]
async fn what_goes_along_is_said() {
    let fake = with_reminders(&["F001", "F002"]).await;
    fake.answer("GET factuuritem/griditems 22", lines(100.0, 10));
    let id = fake
        .talk()
        .await
        .call(REMINDER, reminder(&["F001", "F002"], true))
        .await
        .id();
    let words = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    let said = |label: &str| {
        let line = words.iter().find(|line| line.label == label);
        line.map(|line| line.value.to_string()).unwrap_or_default()
    };
    assert_eq!(
        said("Pdf van factuur «F001»"),
        "«Bakkerij Jansen», totaal 121,00, van 01-09-2026"
    );
    assert_eq!(
        said("Pdf van factuur «F002»"),
        "«Bakkerij Jansen», totaal 121,00, van 01-09-2026"
    );
    assert!(!said("Regels van factuur «F001»").contains("korting"));
    let second = said("Regels van factuur «F002»");
    assert!(second.contains("korting 10%"), "{second}");
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    let sent = fake.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].1["FactuurAlsBijlage"], true);
}

/// Whatever is on the invoice counts, and so does what the codes of the text are filled with.
#[tokio::test]
async fn anything_that_goes_out_and_changed_is_asked_anew() {
    let invoice = |term: u64| json!({"id": 21, "nummer": "F001", "relatieId": 7, "inEx": "EX", "datum": {"day": 1, "month": 9, "year": 2026}, "termijn": term, "totaal": 121.0});
    let relatie = json!({"id": 7, "bedrijf": "Bakkerij Jansen", "contactpersoon": "Iemand anders", "email": "info@jansen.example"});
    let template = json!({"id": 5, "naam": "Eerste", "onderwerp": "Herinnering", "tekstEmail": "<p>Beste klant</p>", "aanhef": "Anders"});
    for (along, key, value) in [
        (true, "GET factuur/21", invoice(14)),
        (true, "GET relatie/7", relatie.clone()),
        (false, "GET relatie/7", relatie),
        (false, "GET aanmaansjabloon/5", template),
    ] {
        let fake = with_reminders(&["F001"]).await;
        let id = fake
            .talk()
            .await
            .call(REMINDER, reminder(&["F001"], along))
            .await
            .id();
        fake.answer(key, value);
        assert!(fake.state.approvals.decide(id, true, 1));
        waits_again(&fake.state, id).await;
        assert!(fake.sent().is_empty(), "{key}: {:?}", fake.sent());
    }
}

/// Which pdf goes along has to be known: with none or two that it could be, nothing is proposed, and it says how the rest can go.
#[tokio::test]
async fn an_invoice_that_cannot_be_named_goes_with_no_reminder() {
    let invoice = |id: u64, number: &str, relatie: u64| {
        (
            format!("GET factuur/{id}"),
            json!({"id": id, "nummer": number, "relatieId": relatie, "totaal": 50.0}),
        )
    };
    for (list, invoice, says) in [
        (invoices(&[(20, "F0010")]), None, "geen verkoopfactuur"),
        // Its only one is of somebody else.
        (
            invoices(&[(21, "F001")]),
            Some(invoice(21, "F001", 8)),
            "niet van relatie 7",
        ),
        (
            invoices(&[(20, "F001"), (21, "F001")]),
            Some(invoice(20, "F001", 7)),
            "2 verkoopfacturen",
        ),
        // How e-Boekhouden looks it up is not known: one that differs only in case is another one it could be.
        (
            invoices(&[(20, "f001"), (21, "F001")]),
            Some(invoice(20, "f001", 7)),
            "2 verkoopfacturen",
        ),
    ] {
        let fake = with_reminders(&["F001"]).await;
        fake.answer("GET factuur/normaal/gridtable", list);
        if let Some((key, value)) = invoice {
            fake.answer(&key, value);
        }
        let talk = fake.talk().await;
        let said = talk.call(REMINDER, reminder(&["F001"], true)).await;
        assert!(
            said.error && said.text.contains(says) && said.text.contains("F001"),
            "{}",
            said.text
        );
        assert!(
            said.text.contains("zonder facturen_als_bijlage"),
            "{}",
            said.text
        );
        assert!(fake.state.approvals.list().is_empty());
        // Without them it can go: then no invoice is read.
        let before = fake.asked.lock().unwrap().len();
        talk.call(REMINDER, reminder(&["F001"], false)).await.id();
        let asked = fake.asked.lock().unwrap()[before..].to_vec();
        assert!(
            !asked.iter().any(|one| one.contains("factuur")),
            "{asked:?}"
        );
    }
}

/// Of two relaties with one number each has its own, and a change of the second is told as what it is.
#[tokio::test]
async fn one_number_at_two_relaties() {
    let fake = with_reminders(&["F001"]).await;
    let both = json!([
        ["F001", 7, "Bakkerij Jansen", 121.0, 121.0, "01-10-2026"],
        ["F001", 8, "Molen De Hoop", 121.0, 121.0, "01-10-2026"]
    ]);
    fake.answer(
        "GET openpost/gridtable/openpost",
        grid(
            &[
                "mutFactuur",
                "relatieId",
                "bedrijf",
                "sBedrag",
                "teOntvangen",
                "sVervaldatum",
            ],
            both,
        ),
    );
    fake.answer(
        "GET relatie/8",
        json!({"id": 8, "bedrijf": "Molen De Hoop", "email": "info@hoop.example"}),
    );
    fake.answer(
        "GET factuur/normaal/gridtable",
        invoices(&[(21, "F001"), (22, "F001")]),
    );
    fake.answer(
        "GET factuur/22",
        json!({"id": 22, "nummer": "F001", "relatieId": 8, "totaal": 121.0}),
    );
    let call = json!({"posten": [{"factuur": "F001", "relatie_id": 7}, {"factuur": "F001", "relatie_id": 8}], "facturen_als_bijlage": true});
    let id = fake.talk().await.call(REMINDER, call).await.id();
    fake.answer("GET factuuritem/griditems 22", lines(9000.0, 0));
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    let stopped = format!("{:?}", now.stopped);
    assert!(
        stopped.contains("F001 van relatie 8") && stopped.contains("9.000,00"),
        "{stopped}"
    );
}

/// The invoices are read last, after everything else: what goes out is as old as they are.
#[tokio::test]
async fn the_invoices_are_read_right_before_it_goes() {
    let fake = with_reminders(&["F001", "F002"]).await;
    let id = fake
        .talk()
        .await
        .call(REMINDER, reminder(&["F001", "F002"], true))
        .await
        .id();
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    let asked = fake.asked.lock().unwrap().clone();
    let end = asked
        .iter()
        .position(|one| one == "POST OpenPost/aanmaning")
        .unwrap();
    // The invoices two at a time, so in no order of their own.
    let mut last = asked[end - 4..end].to_vec();
    last.sort();
    assert_eq!(asked[end - 5], "GET openpost/gridtable/openpost");
    assert_eq!(
        last,
        [
            "GET factuur/21",
            "GET factuur/22",
            "GET factuuritem/griditems 21",
            "GET factuuritem/griditems 22",
        ]
    );
}

#[tokio::test]
async fn with_their_invoices_only_a_few_go_at_once() {
    let numbers = ["F1", "F2", "F3", "F4", "F5", "F6"];
    let fake = with_reminders(&numbers).await;
    let talk = fake.talk().await;
    let said = talk.call(REMINDER, reminder(&numbers, true)).await;
    assert!(
        said.error && said.text.contains("hoogstens 5"),
        "{}",
        said.text
    );
    assert!(
        fake.asked.lock().unwrap().is_empty(),
        "before anything is read"
    );
    talk.call(REMINDER, reminder(&numbers, false)).await.id();
}

/// The list of invoices comes in pages.
#[tokio::test]
async fn an_invoice_on_a_later_page_is_found() {
    let fake = with_reminders(&["F001", "F002"]).await;
    let mut first = invoices(&[(20, "F0010"), (21, "F001")]);
    first["rowCount"] = json!(4);
    fake.answer("GET factuur/normaal/gridtable", first);
    fake.meanwhile(
        "GET factuur/normaal/gridtable",
        1,
        "GET factuur/normaal/gridtable",
        {
            // A row that was moved on by a new one comes twice.
            let mut last = invoices(&[(21, "F001"), (22, "F002")]);
            last["rowCount"] = json!(4);
            last
        },
    );
    let id = fake
        .talk()
        .await
        .call(REMINDER, reminder(&["F001", "F002"], true))
        .await
        .id();
    let words = format!(
        "{:?}",
        fake.state.approvals.get(id).unwrap().record.proposal.lines
    );
    assert!(words.contains("Pdf van factuur «F002»"), "{words}");
}

/// The list was read to find the invoices, and has the total of one that has none itself.
#[tokio::test]
async fn the_total_of_a_pdf_can_come_from_the_list() {
    let fake = with_reminders(&["F001"]).await;
    let mut answers = fake.answers.lock().unwrap().clone();
    answers.get_mut("GET factuur/21").unwrap()["totaal"] = json!(0);
    let list = answers.get_mut("GET factuur/normaal/gridtable").unwrap();
    for (at, total) in [(0, 1.0), (1, 345.67), (2, 2.0)] {
        list["data"][at][6] = json!(total);
    }
    *fake.answers.lock().unwrap() = answers;
    let call = reminder(&["F001"], true);
    let id = fake.talk().await.call(REMINDER, call).await.id();
    let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    let pdf = lines
        .iter()
        .find(|line| line.label == "Pdf van factuur «F001»");
    let said = pdf.unwrap().value.to_string();
    assert!(said.contains("totaal 345,67"), "{said}");
}

/// Where the invoices stand can take many pages to find. The text, the address and what is open are read after that, right before it goes.
#[tokio::test]
async fn what_decides_is_read_after_the_search() {
    let fake = with_reminders(&["F001", "F002"]).await;
    let call = reminder(&["F001", "F002"], true);
    let id = fake.talk().await.call(REMINDER, call).await.id();
    fake.asked.lock().unwrap().clear();
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    let asked = fake.asked.lock().unwrap().clone();
    let first = |key: &str| asked.iter().position(|one| one == key).unwrap();
    let search = asked
        .iter()
        .rposition(|one| one == "GET factuur/normaal/gridtable")
        .unwrap();
    for key in [
        "GET relatie/7",
        "GET aanmaansjabloon/5",
        "GET factuur/21",
        "GET factuuritem/griditems 22",
    ] {
        assert!(search < first(key), "{key}: {asked:?}");
    }
    let open = asked
        .iter()
        .rposition(|one| one == "GET openpost/gridtable/openpost")
        .unwrap();
    assert!(search < open, "{asked:?}");
}
