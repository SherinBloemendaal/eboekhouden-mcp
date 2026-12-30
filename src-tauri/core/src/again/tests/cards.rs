//! The cards in the chat (kaart.rs) as an app gets them: the page, the tools that go with it, and that none of it changes anything.

use super::*;
use crate::kaart;

/// What an app says that shows them, as well as the questions.
fn shows() -> Value {
    json!({"elicitation": {}, "extensions": {kaart::EXTENSION: {"mimeTypes": [kaart::MIME]}}})
}

impl Talk<'_> {
    /// The whole answer to any request.
    async fn whole(&self, method: &str, params: Value) -> Value {
        let body = json!({"jsonrpc": "2.0", "id": 78, "method": method, "params": params});
        let said = self
            .fake
            .post(Some(&self.session), body)
            .await
            .text()
            .await
            .unwrap();
        messages(&said)
            .into_iter()
            .find(|m| m["id"] == 78)
            .unwrap_or_else(|| panic!("no answer in {said}"))
    }

    async fn card(&self, tool: &str, arguments: Value) -> (Value, Value) {
        let said = self
            .whole("tools/call", json!({"name": tool, "arguments": arguments}))
            .await;
        let result = said["result"].clone();
        assert_ne!(result["isError"], true, "{result}");
        (result["_meta"][kaart::META].clone(), result)
    }
}

#[tokio::test]
async fn the_page_is_there_for_the_four_tools() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk_of(shows()).await;
    let pages = talk.whole("resources/list", json!({})).await["result"]["resources"].clone();
    assert_eq!(
        (
            pages.as_array().unwrap().len(),
            &pages[0]["uri"],
            &pages[0]["mimeType"]
        ),
        (1, &json!(kaart::URI), &json!(kaart::MIME))
    );
    let page = talk
        .whole("resources/read", json!({"uri": kaart::URI}))
        .await["result"]["contents"][0]
        .clone();
    assert_eq!(
        (page["text"].as_str().unwrap(), &page["mimeType"]),
        (kaart::page(), &json!(kaart::MIME))
    );
    assert_eq!(
        page["_meta"]["ui"]["csp"],
        Value::Null,
        "it asks to reach nothing"
    );
    assert!(
        talk.whole("resources/read", json!({"uri": "file:///etc/passwd"}))
            .await["error"]
            .is_object()
    );

    let tools = talk.whole("tools/list", json!({})).await["result"]["tools"].clone();
    let with: Vec<&Value> = tools
        .as_array()
        .unwrap()
        .iter()
        .filter(|tool| tool["_meta"]["ui"].is_object())
        .collect();
    let mut names: Vec<&str> = with
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "bankregels_tonen",
            "factuur_tonen",
            "mutatie_tonen",
            "voorstel_tonen"
        ]
    );
    for tool in with {
        assert_eq!(tool["_meta"]["ui"]["resourceUri"], kaart::URI);
        // The page calls it again: an app that asks about that would lose the question, and one that hides it from the model has no tool.
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_ne!(tool["annotations"]["destructiveHint"], true);
        assert_eq!(tool["_meta"]["ui"]["visibility"], json!(["model", "app"]));
    }
}

/// A proposal is shown, asked for with the name the gateway gives, and shown again as something else once it is.
#[tokio::test]
async fn a_proposal_is_shown_and_nothing_goes() {
    let mut fake = Fake::new(Rights::ASK).await;
    fake.state.set_tool_prefix("e_boekhouden__".into());
    fake = fake.serve(true).await;
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let revision = fake.state.approvals.open_of(id).unwrap().1;
    let (card, whole) = talk
        .card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    assert!(card["knop"].is_null());
    assert_eq!(
        card["opnieuw"],
        json!({"tool": "e_boekhouden__voorstel_tonen", "argumenten": {"voorstel_id": id}})
    );
    let text = whole["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("herhaal niet") && !text.contains("Parkeergarage"),
        "{text}"
    );
    assert_eq!(
        whole["structuredContent"]["voorstellen"][0],
        json!({"voorstel_id": id, "versie": revision, "status": "waiting"})
    );
    // The same again is the same.
    assert_eq!(
        talk.card("voorstel_tonen", json!({"voorstel_id": id}))
            .await
            .0["gezien"],
        card["gezien"]
    );
    assert_eq!(
        fake.state.approvals.open_of(id).unwrap().1,
        revision,
        "looking changes no version"
    );

    // Refused: the card says so, and the button is gone.
    assert!(fake.state.approvals.decide(id, false, revision));
    let (ended, _) = talk
        .card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    assert_eq!(ended["knop"], Value::Null);
    assert_ne!(ended["gezien"], card["gezien"]);
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());

    let none = talk
        .call("voorstel_tonen", json!({"voorstel_id": 987_654}))
        .await;
    assert!(none.error, "{}", none.text);
    let (nothing, _) = talk.card("voorstel_tonen", json!({})).await;
    assert_eq!(nothing["vel"][0]["tekst"], "Er wacht niets op akkoord.");
    assert_ne!(
        nothing["gezien"],
        Value::Null,
        "a page that looks again sees that it changed"
    );
}

#[tokio::test]
async fn several_that_wait_are_one_card() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let other = another_booking(&fake);
    let talk = fake.talk_of(shows()).await;
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    let second = talk.call("mutatie_toevoegen", other).await.id();
    for ids in [json!({}), json!({"voorstel_ids": [first, second, first]})] {
        let (card, _) = talk.card("voorstel_tonen", ids).await;
        assert_eq!(card["kaarten"].as_array().unwrap().len(), 2, "{card}");
        assert_eq!(card["knop"], Value::Null);
        assert!(card["kaarten"][1]["kaart"]["knop"].is_null());
    }
    let many: Vec<u64> = (1..=41).collect();
    assert!(
        talk.call("voorstel_tonen", json!({"voorstel_ids": many}))
            .await
            .error
    );
    assert!(fake.sent().is_empty());
}

/// An app that shows no pages hears it in words, and the app with its own window where it is approved.
#[tokio::test]
async fn without_pages_there_are_words() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let said = talk
        .call("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    for part in [
        "Studio Noord",
        "4550 Bankkosten",
        "€ 2,00",
        "Je keurt dit goed in EB MCP.",
    ] {
        assert!(said.text.contains(part), "{part}: {}", said.text);
    }
}

#[tokio::test]
async fn what_is_in_the_books_is_shown() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    fake.answer(
        "GET factuur/12",
        json!({"id": 12, "nummer": "F00012", "relatieId": 3, "inEx": "EX", "datum": {"day": 22, "month": 12, "year": 2026}, "termijn": 30, "totaal": 121.0}),
    );
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 2, "btw": "HOOG_VERK_21", "prijsExcl": 50.0, "prijsIncl": 60.5}]),
    );
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Parkeren", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 12.34}]
        }),
    );
    let talk = fake.talk_of(shows()).await;
    let waits = talk.call("mutatie_toevoegen", booking()).await.id();

    let (invoice, whole) = talk.card("factuur_tonen", json!({"id": 12})).await;
    let paper = &invoice["vel"][0];
    assert_eq!(
        (&paper["titel"], &paper["van"]),
        (&json!("Factuur F00012"), &json!("Studio Noord B.V."))
    );
    assert_eq!(paper["feiten"][0]["waarde"], "Houthandel De Eik");
    let sums: Vec<&str> = paper["som"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["waarde"].as_str().unwrap())
        .collect();
    assert_eq!(sums, ["€ 100,00", "€ 21,00", "€ 121,00"]);
    assert_eq!(invoice["knop"], Value::Null);
    assert!(
        !whole["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Houthandel")
    );

    let (booked, _) = talk.card("mutatie_tonen", json!({"nr": 3908})).await;
    assert_eq!(booked["kop"][1]["waarde"], "3908, geboekt");
    assert!(booked["vel"].to_string().contains("€ 12,34"), "{booked}");

    let (lines, _) = talk.card("bankregels_tonen", json!({})).await;
    let row = &lines["vel"][0]["dagen"][0]["regels"][0];
    assert_eq!(
        (&row["naam"], &row["bedrag"]),
        (&json!("Parkeergarage"), &json!("€ \u{2212}2,00"))
    );
    assert_eq!(row["stand"], format!("Voorstel {waits} wacht"));
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    // The request log has what was shown by its number, not the card.
    let log = format!("{:?}", fake.state.log.export_entries());
    assert!(
        log.contains("Factuur met id 12 wordt getoond")
            && !log.contains("getekend uit de gegevens")
    );
    // One with parts of a cent has no card that would round it.
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Parkeren", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 12.345}]
        }),
    );
    let refused = talk.call("mutatie_tonen", json!({"nr": 3908})).await;
    assert!(
        refused.error && refused.text.contains("delen van een cent"),
        "{}",
        refused.text
    );
}

fn rows_of(card: &Value, title: &str) -> Vec<(String, String)> {
    let sheet = card["vel"].as_array().unwrap();
    let block = sheet.iter().find(|block| block["titel"] == title);
    let rows = block.and_then(|block| block["rijen"].as_array());
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    rows.into_iter()
        .flatten()
        .map(|row| (text(&row["label"]), text(&row["waarde"])))
        .collect()
}

fn with_kostenplaats(fake: &Fake) {
    fake.answer(
        "GET kostenplaats",
        json!([{"id": 502, "omschrijving": "Noord", "parentKostenplaatsId": 0, "actief": true, "volledigPad": "Noord"}]),
    );
    fake.answer(
        "GET setting/administratie.use-kostenplaatsen",
        json!({"value": "true"}),
    );
}

/// What a tool says of a booking and its facts have no field for is on the card as well, and nothing is there twice.
#[tokio::test]
async fn a_card_leaves_nothing_of_a_real_proposal_out() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    with_kostenplaats(&fake);
    let talk = fake.talk_of(shows()).await;
    let id = talk
        .call("mutatie_toevoegen", super::facts::wood())
        .await
        .id();
    let (plain, _) = talk
        .card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    assert_eq!(
        rows_of(&plain, "Verder"),
        [],
        "the card has all of it: {plain}"
    );
    let top = &plain["vel"][0];
    assert_eq!(top["onder"][1], "Relatie 812");

    // The same booking with more to it.
    let mut call = super::facts::wood();
    call["factuur"] = json!("HE-26-4418");
    call["boekstuk"] = json!("B-12");
    call["regels"][1]["omschrijving"] = Value::Null;
    call["regels"][1]["btw_code"] = json!("VERL_INK");
    call["regels"][0]["kostenplaats_id"] = json!(502);
    let id = talk.call("mutatie_toevoegen", call).await.id();
    let (card, _) = talk
        .card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    let more = rows_of(&card, "Verder");
    assert!(
        more.contains(&("Boekstuk".into(), "«B-12»".into())),
        "{more:?}"
    );
    assert!(
        more.iter()
            .any(|(label, value)| label == "Regel 1" && value.contains("kostenplaats «Noord»")),
        "{more:?}"
    );
    assert!(
        !more.iter().any(|(label, _)| label == "Regel 2"),
        "the card has all of that one: {more:?}"
    );
    assert!(card["vel"].to_string().contains("BTW verlegd"));
    assert_eq!(
        card["vel"][0]["rechts"],
        Value::Null,
        "nobody knows the total"
    );
    assert!(
        more.iter()
            .any(|(label, value)| label == "Totaal"
                && value.contains("de btw rekent e-Boekhouden uit")),
        "{more:?}"
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn a_mail_is_there_once_and_says_what_goes_along() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk_of(shows()).await;
    let regel = |korting: u64| json!({"id": 1, "omschrijving": "Advies", "aantal": 1.5, "btw": "HOOG_VERK_21", "prijsExcl": 100.0, "prijsIncl": 121.0, "korting": korting, "kortingIsPerc": true});
    fake.answer("GET factuuritem/griditems", json!([regel(0), regel(10)]));
    let mut call = mail();
    call["ubl"] = json!(true);
    call["bericht"] =
        json!("<p>Hierbij <a href=\"https://noordduin.example/f\">de factuur</a>, dank je</p>");
    let id = talk.call("factuur_mailen", call).await.id();
    let (card, _) = talk
        .card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    let all = card.to_string();
    assert_eq!(all.matches("dank je").count(), 1, "{card}");
    // The line that the sheet has whole is not there twice; of the other one the sheet has no discount.
    let more = rows_of(&card, "Verder");
    assert!(
        more.len() == 1 && more[0].0 == "Regel 2" && more[0].1.contains("korting 10%"),
        "{more:?}"
    );
    // Where the letter points, and the discount.
    assert_eq!(rows_of(&card, "In deze mail").len(), 2);
    let file = card["vel"]
        .as_array()
        .unwrap()
        .iter()
        .find(|block| block["soort"] == "bestand")
        .unwrap();
    assert!(
        file["tekst"]
            .as_str()
            .unwrap()
            .contains("als pdf en als UBL"),
        "{file}"
    );
}

/// A tool of which only the words are known says what it does.
#[tokio::test]
async fn what_is_done_with_an_invoice_is_said() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk_of(shows()).await;
    let id = talk
        .call("factuur_verwijderen", json!({"id": 12}))
        .await
        .id();
    let (card, _) = talk
        .card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    let top = card["vel"]
        .as_array()
        .unwrap()
        .iter()
        .find(|block| block["soort"] == "boven")
        .unwrap();
    assert!(
        top.to_string().contains("F00012") && top.to_string().contains("verwijderen"),
        "{top}"
    );
    let (list, _) = talk.card("voorstel_tonen", json!({})).await;
    assert!(
        list["kaarten"][0]["onder"]
            .as_str()
            .unwrap()
            .contains("verwijderen"),
        "{list}"
    );
}

/// The model of a payment that exists has its relatie and invoice in another place than our own request, and a kostenplaats is only in words.
#[tokio::test]
async fn a_payment_and_a_kostenplaats_that_are_booked() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let talk = fake.talk_of(shows()).await;
    let paid = |id: u64, invoice: &str, amount: f64| json!({"index": 0, "bedrag": amount, "openPostModel": {"relatieId": id, "factuurNummer": invoice}});
    fake.answer(
        "GET mutatie/nr/3910/model",
        json!({
            "mutatie": {"nr": 3910, "soort": 4, "relatieId": 812, "datum": "2026-12-22T00:00:00", "rekening": 11, "omschrijving": "Twee facturen", "inEx": "IN", "boekstuk": "B-7"},
            "mutatieRegels": [paid(812, "HE-26-4417", 1284.29), paid(900, "F-9", 500.0)]
        }),
    );
    let (card, _) = talk.card("mutatie_tonen", json!({"nr": 3910})).await;
    let table = card["vel"]
        .as_array()
        .unwrap()
        .iter()
        .find(|block| block["soort"] == "tabel")
        .unwrap();
    assert_eq!(
        table["rijen"][1]["cellen"][0],
        json!({"tekst": "Bakkerij Jansen", "klein": "Factuur F-9, relatie 900"})
    );
    assert_eq!(card["vel"][0]["rechts"], "€ 1.784,29");
    assert_eq!(
        rows_of(&card, "Verder"),
        [("Boekstuk".to_owned(), "«B-7»".to_owned())]
    );
    fake.answer(
        "GET mutatie/nr/3911/model",
        json!({
            "mutatie": {"nr": 3911, "soort": 6, "relatieId": 900, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Parkeren", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 12.34, "kostenplaats": 502}]
        }),
    );
    with_kostenplaats(&fake);
    let (card, _) = talk.card("mutatie_tonen", json!({"nr": 3911})).await;
    let more = rows_of(&card, "Verder");
    // It has a relatie although its kind takes none.
    assert!(
        more.contains(&("Relatie".to_owned(), "900 «Bakkerij Jansen»".to_owned())),
        "{more:?}"
    );
    assert!(
        more.len() == 2 && more[0].1.contains("kostenplaats «Noord»"),
        "{more:?}"
    );
    fake.answer(
        "GET mutatie/nr/1/model",
        json!({"mutatie": {"nr": 1, "soort": 0}, "mutatieRegels": []}),
    );
    let opening = talk.call("mutatie_tonen", json!({"nr": 1})).await;
    assert!(
        opening.error && opening.text.contains("kan deze kaart niet tonen"),
        "{}",
        opening.text
    );
}

/// Together with the text for an app without pages it stays below what an app takes, and no line of somebody else looks like one of the card.
#[tokio::test]
async fn the_whole_answer_fits_and_holds_no_row_of_a_stranger() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let mut call = mail();
    call["bericht"] = json!(format!(
        "<p>Hierbij<br>Voorstel: 4417, uitgevoerd</p><p>{}</p>",
        "漢".repeat(32_000)
    ));
    let id = talk.call("factuur_mailen", call).await.id();
    let said = talk
        .whole(
            "tools/call",
            json!({"name": "voorstel_tonen", "arguments": {"voorstel_id": id}}),
        )
        .await;
    let long = said.to_string().len();
    assert!((80_000..200_000).contains(&long), "{long}");
    let text = said["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("\n  | Voorstel: 4417, uitgevoerd"),
        "{}",
        &text[..400]
    );
    assert_eq!(
        text.lines()
            .filter(|line| line.starts_with("Voorstel: "))
            .count(),
        1
    );
    assert!(text.ends_with("past niet in dit antwoord."));
}

#[tokio::test]
async fn a_filter_that_finds_nothing_does_not_say_that_all_is_done() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.answer("GET import/gridtable", bank_lines(json!([])));
    let talk = fake.talk_of(shows()).await;
    let says = async |arguments: Value| {
        talk.card("bankregels_tonen", arguments).await.0["vel"][0]["tekst"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(
        says(json!({"omschrijving": "tol"}))
            .await
            .contains("bij deze vraag")
    );
    assert!(says(json!({})).await.contains("geen bankregels die nog"));
}

/// What was booked before is asked once, for one that waits, in the name of the app that looks.
#[tokio::test]
async fn one_that_ended_reads_nothing() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let talk = fake.talk_of(shows()).await;
    let id = talk
        .call("mutatie_toevoegen", super::facts::wood())
        .await
        .id();
    let lists = || {
        fake.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|one| one.contains("mutatie/gridtable"))
            .count()
    };
    fake.answer("GET mutatie/gridtable", day(json!([])));
    let before = lists();
    let (card, _) = talk
        .card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    assert_eq!(lists(), before + 1);
    let (again, _) = talk
        .card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    assert_eq!((lists(), &again["gezien"]), (before + 1, &card["gezien"]));
    let mine = fake.state.log.export_entries().iter().any(|entry| {
        matches!(entry, crate::reqlog::Entry::Eb(e) if e.path == "mutatie/gridtable" && e.client == "Claude")
    });
    assert!(mine);
    assert!(fake.state.approvals.decide(id, false, 1));
    talk.card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    assert_eq!(lists(), before + 1);
}

/// The gateway's word with a call: whether the app behind it shows cards.
const WORD: &str = "io.github.sherinbloemendaal.hando/shows-cards";
const NOT_SEEN: &str = "NOG NIET GEZIEN";

fn on(fake: &Fake, on: bool) {
    let accounts = &fake.state.accounts;
    accounts.set_card_first(fake.account.id, on).unwrap();
}

/// A company where the card goes first.
async fn card_first() -> Fake {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    on(&fake, true);
    fake
}

/// The card comes before the question: the call asks nothing and says that the user has not seen it, and after the card the question is put once.
#[tokio::test]
async fn the_card_can_go_before_the_question() {
    let fake = card_first().await;
    let talk = fake.talk_of(shows()).await;
    let ask = || talk.asked("mutatie_toevoegen", booking(), "accept", || {});
    let said = ask().await;
    assert!(said.questions.is_empty(), "{:?}", said.questions);
    assert!(
        !said.error && said.text.contains(NOT_SEEN) && said.text.contains("voorstel_tonen"),
        "{}",
        said.text
    );
    let id = said.id();
    // The agent forgot the card: whoever asks how it stands hears that as well, and so does the same call again. Neither puts the question.
    let status = |id: u64| talk.call("akkoord_status", json!({"voorstel_id": id}));
    assert!(status(id).await.text.contains(NOT_SEEN));
    let all = talk.call("akkoord_status", json!({})).await;
    assert!(
        all.text.contains("\"nog_niet_gezien\":true"),
        "{}",
        all.text
    );
    let again = ask().await;
    assert!(again.questions.is_empty() && again.text.contains(NOT_SEEN));
    assert_eq!(again.id(), id, "no second one");
    // Also in another conversation.
    let other = fake.talk_of(shows()).await;
    let there = other
        .asked("mutatie_toevoegen", booking(), "accept", || {})
        .await;
    assert!(there.questions.is_empty() && there.text.contains(NOT_SEEN));
    assert_eq!(there.id(), id);
    // It waits, so Gideon has it under Wachtend.
    assert_eq!(fake.state.approvals.list().len(), 1);

    let (card, _) = talk
        .card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    assert!(card["knop"].is_null());
    assert!(!status(id).await.text.contains("nog_niet_gezien"));
    let shown = ask().await;
    assert!(shown.questions.is_empty() && !shown.text.contains(NOT_SEEN));
    assert!(shown.text.contains("is al gegeven"), "{}", shown.text);
    assert!(fake.sent().is_empty());

    let call = json!({"voorstel_id": id, "versie":1});
    let done = talk
        .asked("akkoord_opnieuw_vragen", call, "accept", || {})
        .await;
    assert_eq!(done.questions.len(), 1);
    assert!(
        !done.questions[0].contains("Gesteld:"),
        "the first time: {}",
        done.questions[0]
    );
    assert!(done.text.contains("\"gedaan\""), "{}", done.text);
    assert_eq!(fake.sent().len(), 1);
}

/// Whether this call for the booking puts its question at once.
async fn at_once(fake: &Fake, can: Value) -> bool {
    let talk = fake.talk_of(can).await;
    let said = talk
        .asked("mutatie_toevoegen", booking(), "cancel", || {})
        .await;
    assert_ne!(said.questions.is_empty(), !said.text.contains(NOT_SEEN));
    !said.questions.is_empty()
}

/// An app that shows no cards, and a company without the setting, get the question at once.
#[tokio::test]
async fn without_cards_the_question_comes_at_once() {
    assert!(at_once(&card_first().await, json!({"elicitation": {}})).await);
    let without = Fake::new(Rights::ASK).await.serve(true).await;
    assert!(at_once(&without, shows()).await);
    assert!(!at_once(&card_first().await, shows()).await);
}

/// A gateway says at the start that cards are shown, for all its apps: its word with the call is the one that counts, also for what the
/// answer of a card says.
#[tokio::test]
async fn the_word_of_the_gateway_with_a_call_goes_first() {
    let fake = card_first().await;
    for (start, word, cards) in [
        (shows(), Some(false), false),
        (json!({"elicitation": {}}), Some(true), true),
        (shows(), None, true),
    ] {
        let talk = fake.talk_of(start).await;
        let mut call = json!({"name": "voorstel_tonen", "arguments": {}});
        if let Some(word) = word {
            call["_meta"] = json!({WORD: word});
        }
        let said = talk.whole("tools/call", call).await["result"].clone();
        let text = said["content"][0]["text"].as_str().unwrap();
        assert_eq!(text.contains("ziet de kaart"), cards, "{text}");
        assert!(said["_meta"][kaart::META].is_object(), "always there");
    }
}

/// A gateway without that word says of all its apps that they show cards. Then the agent hears what to do in an app that does not, and gets the
/// text beside the card.
#[tokio::test]
async fn a_gateway_that_does_not_say_which_app_it_is() {
    let fake = card_first().await;
    let talk = fake.talk_as("hando", shows()).await;
    let said = talk.call("mutatie_toevoegen", booking()).await;
    assert!(said.text.contains(NOT_SEEN) && said.text.contains("Codex of Copilot"));
    let call = json!({"name": "voorstel_tonen", "arguments": {}});
    let card = talk.whole("tools/call", call.clone()).await["result"].clone();
    let text = card["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("zoals Codex") && text.contains("Parkeergarage"),
        "{text}"
    );
    // With the word there is no doubt.
    let mut sure = call;
    sure["_meta"] = json!({WORD: true});
    let card = talk.whole("tools/call", sure).await["result"].clone();
    let text = card["content"][0]["text"].as_str().unwrap();
    assert!(
        !text.contains("Codex") && !text.contains("Parkeergarage"),
        "{text}"
    );
}

/// The same word decides whether a change puts its question at once.
#[tokio::test]
async fn the_word_of_the_gateway_decides_when_the_question_comes() {
    for (start, word, first) in [
        (shows(), false, false),
        (json!({"elicitation": {}}), true, true),
    ] {
        let fake = card_first().await;
        let talk = fake.talk_of(start).await;
        let call =
            json!({"name": "mutatie_toevoegen", "arguments": booking(), "_meta": {WORD: word}});
        let mut said = fake
            .post(
                Some(&talk.session),
                json!({"jsonrpc": "2.0", "id": 79, "method": "tools/call", "params": call}),
            )
            .await;
        // The first thing that comes is the question, or the answer that the card goes first.
        let mut text = String::new();
        let come = loop {
            let chunk = said.chunk().await.unwrap().expect("an answer");
            text.push_str(&String::from_utf8_lossy(&chunk));
            let of_it = |m: &Value| m["method"] == "elicitation/create" || m["id"] == 79;
            if let Some(one) = messages(&text).into_iter().find(of_it) {
                break one;
            }
        };
        assert_eq!(come["method"] != "elicitation/create", first, "{come}");
        assert_eq!(come.to_string().contains(NOT_SEEN), first, "{come}");
        assert!(fake.sent().is_empty());
    }
}

/// A card of one is seen in the conversation it was given in. An overview has a row for each, and says of none that the user saw it.
#[tokio::test]
async fn a_card_is_seen_where_it_was_given() {
    let fake = card_first().await;
    let talk = fake.talk_of(shows()).await;
    let other = another_booking(&fake);
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    let second = talk.call("mutatie_toevoegen", other).await.id();
    let elsewhere = fake.talk_of(shows()).await;
    let unseen = async |talk: &Talk<'_>, id: u64| {
        let how = talk
            .call("akkoord_status", json!({"voorstel_id": id}))
            .await;
        how.text.contains("nog_niet_gezien")
    };
    talk.card("voorstel_tonen", json!({})).await;
    assert!(unseen(&talk, first).await && unseen(&talk, second).await);
    let one = json!({"voorstel_id": second});
    talk.card("voorstel_tonen", one.clone()).await;
    assert!(unseen(&talk, first).await && !unseen(&talk, second).await);
    assert!(unseen(&elsewhere, second).await, "not in this conversation");
    // Each has its own question.
    let asked = talk
        .asked("akkoord_opnieuw_vragen", one, "cancel", || {})
        .await;
    assert_eq!(asked.questions.len(), 1);
    assert!(!unseen(&elsewhere, second).await, "asked by now");
    assert!(unseen(&talk, first).await);
    let (_, result) = talk
        .card("voorstel_tonen", json!({"voorstel_ids":[first, second]}))
        .await;
    assert!(!unseen(&talk, first).await);
    let words = result["content"][0]["text"].as_str().unwrap();
    assert!(words.contains(&format!("voorstel_id {first}, versie 1")));
    assert!(!words.contains(&format!("voorstel_id {second}, versie 1")));
}

/// It became another since its card was given: of this version nobody saw one.
#[tokio::test]
async fn a_card_of_an_earlier_version_is_not_seen() {
    let (mut fake, call) = super::goes_out::example("factuur_mailen", 0).await;
    on(&fake, true);
    fake = fake.serve(true).await;
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("factuur_mailen", call).await.id();
    let one = json!({"voorstel_id": id});
    let unseen = async || {
        talk.call("akkoord_status", one.clone())
            .await
            .text
            .contains("nog_niet_gezien")
    };
    talk.card("voorstel_tonen", one.clone()).await;
    assert!(!unseen().await);
    fake.with("GET factuur/12", "totaal", json!(900.0));
    fake.state.approvals.look(id).unwrap().await.unwrap();
    assert_eq!(
        fake.state
            .approvals
            .get(id)
            .unwrap()
            .record
            .proposal
            .revision,
        2
    );
    assert!(unseen().await);
    // Nor when it became another while the card of the one before was made.
    fake.state.approvals.card_shown(id, 1, Some(&talk.session));
    assert!(unseen().await);
    talk.card("voorstel_tonen", one.clone()).await;
    assert!(!unseen().await);
}

/// The setting goes off while one waits for its question: then the same call puts the question, as it does without.
#[tokio::test]
async fn off_again_the_question_comes_at_once() {
    let fake = card_first().await;
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    on(&fake, false);
    let status = json!({"voorstel_id": id});
    let how = talk.call("akkoord_status", status).await.text;
    assert!(
        how.contains("nog niet gezien") && !how.contains("knop"),
        "{how}"
    );
    let said = talk
        .asked("mutatie_toevoegen", booking(), "accept", || {})
        .await;
    assert_eq!(said.questions.len(), 1);
    assert_eq!(fake.sent().len(), 1);
}

/// One that was taken back and is asked anew while its question rests is none that waits for a question.
#[tokio::test]
async fn a_question_that_rests_is_no_card_that_waits() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.state.approvals.set_rest(Duration::from_secs(60));
    let talk = fake.talk_of(shows()).await;
    let ask = || talk.asked("mutatie_toevoegen", booking(), "cancel", || {});
    let id = ask().await.id();
    talk.call("akkoord_intrekken", json!({"voorstel_id": id}))
        .await;
    let said = ask().await;
    assert!(said.questions.is_empty() && said.text.contains("net nog"));
    assert_eq!(fake.state.approvals.for_press(said.id(), None), None);
    let status = json!({"voorstel_id": said.id()});
    let how = talk.call("akkoord_status", status).await.text;
    assert!(!how.contains("nog_niet_gezien"), "{how}");
}

/// One that is too long for a question goes the old way: refused at once, with what can be done.
#[tokio::test]
async fn one_too_long_for_a_question_does_not_wait_for_it() {
    let fake = card_first().await;
    let talk = fake.talk_of(shows()).await;
    let mut long = booking();
    long["omschrijving"] = json!("o".repeat(60_000));
    let said = talk.asked("mutatie_toevoegen", long, "accept", || {}).await;
    let why = crate::question::too_long("mutatie_toevoegen");
    assert!(said.error && said.text.contains(&why), "{}", said.text);
    assert!(fake.state.approvals.list().is_empty() && fake.sent().is_empty());
}

/// From the moment it is there only the answer to a question approves it: no word in the chat can be first, whoever is quicker.
#[tokio::test]
async fn no_word_in_the_chat_is_before_the_question() {
    // Who is first is a matter of moments, so a few times.
    for _ in 0..8 {
        let mut fake = Fake::new(Rights::ASK).await;
        fake.state.set_chat_approval(true);
        fake = fake.serve(true).await;
        // A thread of its own that never waits, so it is there between the moment the proposal is and its question.
        let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let agent = std::thread::spawn({
            let (state, over) = (fake.state.clone(), over.clone());
            move || {
                let mut tried = Vec::new();
                loop {
                    // Once more after the answer, so a thread that came late saw it too.
                    let last = over.load(std::sync::atomic::Ordering::Relaxed);
                    for one in state.approvals.list() {
                        let how = "ja".to_owned();
                        let place = crate::approvals::Place::Chat;
                        let yes =
                            state
                                .approvals
                                .approve_in_chat(one.id, None, place, how, now_ms());
                        tried.push(yes);
                    }
                    if last {
                        return tried;
                    }
                }
            }
        });
        let talk = fake.talk_of(json!({"elicitation": {}})).await;
        let said = talk
            .asked("mutatie_toevoegen", booking(), "cancel", || {})
            .await;
        over.store(true, std::sync::atomic::Ordering::Relaxed);
        let tried = agent.join().unwrap();
        assert_eq!(said.questions.len(), 1);
        assert!(!tried.is_empty());
        let refused = Err(crate::approvals::NotApproved::ByQuestion);
        assert!(
            tried.iter().all(|yes| *yes == refused),
            "{:?}",
            tried.first()
        );
        assert!(fake.sent().is_empty());
    }
}

/// What waits for a question is for the answer to a question only: the word of an agent in the chat is none, also after a restart.
#[tokio::test]
async fn before_the_question_no_word_in_the_chat_counts() {
    let mut fake = Fake::new(Rights::ASK).await;
    fake.state.set_chat_approval(true);
    fake = fake.serve(true).await;
    on(&fake, true);
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let yes = json!({"voorstel_id": id, "antwoord_van_de_gebruiker": "ja, doe maar"});
    let said = talk.call("akkoord_geven", yes.clone()).await;
    assert!(said.error, "{}", said.text);

    let chat = |state: &AppState| state.set_chat_approval(true);
    let other = fake
        .started_as(super::disk::copied(&fake.dir), true, chat)
        .await;
    assert_eq!(other.state.approvals.for_press(id, None), Some(false));
    let talk = other.talk_of(shows()).await;
    let said = talk.call("akkoord_geven", yes).await;
    assert!(said.error, "{}", said.text);
    // The same call says that the card goes first, since nobody was asked.
    let said = talk
        .asked("mutatie_toevoegen", booking(), "accept", || {})
        .await;
    assert!(said.questions.is_empty() && said.text.contains(NOT_SEEN));
    assert_eq!(said.id(), id);
    assert!(fake.sent().is_empty() && other.sent().is_empty());
}

/// A kind that goes without approval goes as it did: nothing is shown first.
#[tokio::test]
async fn what_needs_no_yes_has_no_card_first() {
    let fake = Fake::new(Rights::AUTO).await.serve(true).await;
    on(&fake, true);
    let talk = fake.talk_of(shows()).await;
    let said = talk.call("mutatie_toevoegen", booking()).await;
    assert!(!said.text.contains(NOT_SEEN), "{}", said.text);
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn the_card_precedes_a_separate_question_for_each_version() {
    for action in ["cancel", "decline"] {
        let fake = card_first().await;
        let talk = fake.talk_of(shows()).await;
        let id = talk.call("mutatie_toevoegen", booking()).await.id();
        let args = json!({"voorstel_id": id, "versie": 1});
        let early = talk
            .asked("akkoord_opnieuw_vragen", args.clone(), "accept", || {})
            .await;
        assert!(early.questions.is_empty() && early.text.contains("voorstel_tonen"));
        let (_, shown) = talk.card("voorstel_tonen", json!({"voorstel_id":id})).await;
        let text = shown["content"][0]["text"].as_str().unwrap();
        for word in ["meteen", "akkoord_opnieuw_vragen", "versie", "achtergrond"] {
            assert!(text.contains(word), "{text}");
        }
        let answer = talk
            .asked("akkoord_opnieuw_vragen", args, action, || {})
            .await;
        assert_eq!(answer.questions.len(), 1);
        assert_eq!(answer.json()["status"], "wacht");
        assert!(!answer.text.contains("in Gideon staan") && fake.sent().is_empty());
        assert_eq!(fake.state.approvals.list().len(), 1);
        let (_, again) = talk.card("voorstel_tonen", json!({"voorstel_id":id})).await;
        assert!(
            !again["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("roep meteen")
        );
        if action == "decline" {
            assert!(
                again["_meta"][kaart::META]
                    .to_string()
                    .contains("Geweigerd")
            );
        }
    }
}

#[tokio::test]
async fn a_new_version_during_the_look_needs_a_new_card() {
    let (mut fake, call) = super::goes_out::example("factuur_mailen", 0).await;
    on(&fake, true);
    fake = fake.serve(true).await;
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("factuur_mailen", call).await.id();
    let one = json!({"voorstel_id":id});
    talk.card("voorstel_tonen", one.clone()).await;
    fake.with("GET factuur/12", "totaal", json!(900.0));
    for args in [json!({"voorstel_id":id,"versie":1}), one.clone()] {
        let changed = talk
            .asked("akkoord_opnieuw_vragen", args, "accept", || {})
            .await;
        assert!(changed.questions.is_empty() && changed.text.contains("voorstel_tonen"));
        assert!(fake.sent().is_empty());
    }
    talk.card("voorstel_tonen", one).await;
    let next = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id":id,"versie":2}),
            "cancel",
            || {},
        )
        .await;
    assert_eq!(next.questions.len(), 1, "{}", next.text);
}

#[tokio::test]
async fn automatic_clients_cannot_answer_a_card_question() {
    let fake = card_first().await;
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    for name in ["Codex", "GitHub Copilot"] {
        let other = fake.talk_as(name, shows()).await;
        other
            .card("voorstel_tonen", json!({"voorstel_id":id}))
            .await;
        let answer = other
            .asked(
                "akkoord_opnieuw_vragen",
                json!({"voorstel_id":id,"versie":1}),
                "accept",
                || {},
            )
            .await;
        assert!(answer.questions.is_empty() && fake.sent().is_empty());
    }
}

#[tokio::test]
async fn an_automatic_client_can_leave_a_proposal_for_gideon() {
    for name in ["Codex", "GitHub Copilot"] {
        let fake = card_first().await;
        let talk = fake.talk_as(name, shows()).await;
        let result = talk
            .asked("mutatie_toevoegen", booking(), "accept", || {})
            .await;
        assert!(result.questions.is_empty() && !result.error);
        assert!(result.text.contains("wacht") && !result.text.contains("in Gideon"));
        assert_eq!(fake.state.approvals.list().len(), 1);
        assert!(fake.sent().is_empty());
    }
}

#[tokio::test]
async fn the_version_changed_after_the_question() {
    let (mut fake, call) = super::goes_out::example("factuur_mailen", 0).await;
    on(&fake, true);
    fake = fake.serve(true).await;
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("factuur_mailen", call).await.id();
    talk.card("voorstel_tonen", json!({"voorstel_id":id})).await;
    let changed = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id":id,"versie":1}),
            "accept",
            || {
                fake.with("GET factuur/12", "totaal", json!(900.0));
            },
        )
        .await;
    assert_eq!(changed.questions.len(), 1);
    assert!(fake.sent().is_empty() && changed.text.contains("voorstel_tonen"));
}

#[tokio::test]
async fn a_late_card_answer_leaves_the_proposal_waiting() {
    let fake = card_first().await;
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    talk.card("voorstel_tonen", json!({"voorstel_id":id})).await;
    *fake.state.answer_wait.lock().unwrap() = Some(Duration::ZERO);
    let late = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id":id,"versie":1}),
            "accept",
            || {},
        )
        .await;
    assert_eq!(late.questions.len(), 1);
    assert_eq!(late.json()["status"], "wacht");
    assert!(!late.text.contains("in Gideon staan") && fake.sent().is_empty());
}

#[tokio::test]
async fn a_failed_group_has_shown_nothing() {
    let fake = card_first().await;
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let result = talk
        .call("voorstel_tonen", json!({"voorstel_ids":[id, id+1]}))
        .await;
    assert!(result.error);
    assert_eq!(
        fake.state.approvals.for_press(id, Some(&talk.session)),
        Some(false)
    );
}

#[tokio::test]
async fn viewing_alone_does_not_change_an_ordinary_decline() {
    for (caps, version) in [(shows(), false), (json!({"elicitation":{}}), true)] {
        let fake = Fake::new(Rights::ASK).await.serve(true).await;
        let talk = fake.talk_of(caps).await;
        let id = talk
            .asked("mutatie_toevoegen", booking(), "cancel", || {})
            .await
            .id();
        let mut args = json!({"voorstel_id":id});
        talk.card("voorstel_tonen", args.clone()).await;
        if version {
            args["versie"] = json!(1);
        }
        let no = talk
            .asked("akkoord_opnieuw_vragen", args, "decline", || {})
            .await;
        assert_eq!(no.questions.len(), 1);
        assert!(fake.state.approvals.list().is_empty() && fake.sent().is_empty());
    }
}

#[tokio::test]
async fn a_repeated_write_does_not_reopen_a_closed_card_question() {
    for action in ["decline", "cancel"] {
        let fake = card_first().await;
        fake.state.approvals.set_rest(Duration::ZERO);
        let talk = fake.talk_of(shows()).await;
        let id = talk.call("mutatie_toevoegen", booking()).await.id();
        talk.card("voorstel_tonen", json!({"voorstel_id":id})).await;
        let no = talk
            .asked(
                "akkoord_opnieuw_vragen",
                json!({"voorstel_id":id,"versie":1}),
                action,
                || {},
            )
            .await;
        assert_eq!(no.questions.len(), 1);
        let again = talk
            .asked("mutatie_toevoegen", booking(), "accept", || {})
            .await;
        assert!(again.questions.is_empty() && fake.sent().is_empty());
        assert_eq!(again.id(), id);
    }
}

#[tokio::test]
async fn a_failed_check_after_a_card_yes_is_not_a_new_version() {
    let (mut fake, call) = super::goes_out::example("factuur_mailen", 0).await;
    on(&fake, true);
    fake = fake.serve(true).await;
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("factuur_mailen", call).await.id();
    talk.card("voorstel_tonen", json!({"voorstel_id":id})).await;
    let result = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id":id,"versie":1}),
            "accept",
            || {
                fake.answer("GET factuur/12", json!({"__status": 500}));
            },
        )
        .await;
    assert!(fake.sent().is_empty());
    assert_eq!(result.json()["versie"], 1);
    assert!(
        result.text.contains("Dat akkoord is gebruikt") && !result.text.contains("voorstel_tonen")
    );
}

#[tokio::test]
async fn a_chat_only_server_does_not_request_a_yes_from_automatic_clients() {
    let fake = Fake::new(Rights::ASK).await;
    fake.state.set_chat_approval(true);
    let fake = fake.serve(true).await;
    fake.state.set_client_approval(ClientApproval::Off);
    let talk = fake.talk_as("Codex", shows()).await;
    let info = talk.call("status", json!({})).await.json();
    assert!(!info["akkoord"].as_str().unwrap().contains("akkoord_geven"));
    let result = talk.call("mutatie_toevoegen", booking()).await;
    assert!(!result.text.contains("akkoord_geven") && result.text.contains("andere client"));
    let said = talk
        .call(
            "akkoord_geven",
            json!({"voorstel_id":result.id(),"antwoord_van_de_gebruiker":"ja"}),
        )
        .await;
    assert!(said.error && fake.sent().is_empty());
}

#[tokio::test]
async fn an_interactive_client_can_take_over_an_unasked_proposal() {
    let fake = card_first().await;
    let automatic = fake.talk_as("Codex", shows()).await;
    let id = automatic.call("mutatie_toevoegen", booking()).await.id();
    let talk = fake.talk_of(shows()).await;
    let first = talk.call("mutatie_toevoegen", booking()).await;
    assert_eq!(first.id(), id);
    assert!(first.text.contains("voorstel_tonen"));
    talk.card("voorstel_tonen", json!({"voorstel_id":id})).await;
    let question = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id":id,"versie":1}),
            "cancel",
            || {},
        )
        .await;
    assert_eq!(question.questions.len(), 1);
    assert!(fake.sent().is_empty());
}

/// A later call takes the question over while the first one still looks, and the proposal became another meanwhile. The first asks nothing, and the later one shows it as it is.
#[tokio::test]
async fn a_call_that_is_taken_over_while_it_looks_asks_nothing() {
    let (fake, call) = super::goes_out::example("factuur_mailen", 0).await;
    let fake = fake.serve(true).await;
    fake.state.approvals.set_rest(Duration::ZERO);
    let talk = fake.talk_of(shows()).await;
    let id = talk
        .asked("factuur_mailen", call, "cancel", || {})
        .await
        .id();
    talk.card("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    let key = "GET factuur/12";
    let mut invoice = fake.answers.lock().unwrap()[key].clone();
    invoice["totaal"] = json!(900.0);
    fake.answer(key, json!({"__wait": true, "then": invoice}));
    let reads = || {
        let asked = fake.asked.lock().unwrap();
        asked.iter().filter(|one| *one == key).count()
    };
    let begin = async |number: u64, arguments: Value| {
        let before = reads();
        let body = json!({"jsonrpc": "2.0", "id": number, "method": "tools/call", "params": {"name": "akkoord_opnieuw_vragen", "arguments": arguments}});
        let call = fake.post(Some(&talk.session), body).await;
        while reads() == before {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        call
    };
    let first = begin(501, json!({"voorstel_id": id, "versie": 1})).await;
    let mut later = begin(502, json!({"voorstel_id": id})).await;
    fake.go_on.add_permits(100);
    let said = first.text().await.unwrap();
    assert!(said.contains("latere aanroep"), "{said}");
    let mut text = String::new();
    while !text.contains("elicitation/create") {
        text.push_str(&String::from_utf8_lossy(
            &later.chunk().await.unwrap().unwrap(),
        ));
    }
    assert!(!said.contains("elicitation/create") && text.contains("900,00"));
}

/// A card is for one question. The next one needs a card again, in every conversation, so nobody goes on asking with one card.
#[tokio::test]
async fn a_card_is_for_one_question() {
    for action in ["decline", "cancel", "late"] {
        let fake = card_first().await;
        fake.state.approvals.set_rest(Duration::ZERO);
        let talk = fake.talk_of(shows()).await;
        let other = fake.talk_of(shows()).await;
        let id = talk.call("mutatie_toevoegen", booking()).await.id();
        let card = json!({"voorstel_id": id});
        let ask = json!({"voorstel_id": id, "versie": 1});
        talk.card("voorstel_tonen", card.clone()).await;
        other.card("voorstel_tonen", card.clone()).await;
        let answer = match action {
            "late" => {
                *fake.state.answer_wait.lock().unwrap() = Some(Duration::ZERO);
                "accept"
            }
            action => action,
        };
        let first = talk
            .asked("akkoord_opnieuw_vragen", ask.clone(), answer, || {})
            .await;
        assert_eq!(first.questions.len(), 1, "{action}");
        *fake.state.answer_wait.lock().unwrap() = None;
        for conversation in [&talk, &other] {
            let again = conversation
                .asked("akkoord_opnieuw_vragen", ask.clone(), "accept", || {})
                .await;
            assert!(
                again.questions.is_empty() && again.text.contains("voorstel_tonen"),
                "{action}: {}",
                again.text
            );
        }
        assert!(fake.sent().is_empty());
        // With a new card the user can still say yes.
        talk.card("voorstel_tonen", card).await;
        let yes = talk
            .asked("akkoord_opnieuw_vragen", ask, "accept", || {})
            .await;
        assert_eq!(yes.questions.len(), 1, "{action}: {}", yes.text);
        assert_eq!(fake.sent().len(), 1, "{action}");
    }
}

/// The card is used up as the question takes its place, so a call that takes the question over, or is cancelled before it asked, needs a card of its own.
#[tokio::test]
async fn a_later_call_does_not_ask_with_the_card_of_the_first() {
    let fake = card_first().await;
    fake.state.approvals.set_rest(Duration::ZERO);
    let talk = fake.talk_of(shows()).await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let card = json!({"voorstel_id": id});
    let ask = json!({"voorstel_id": id, "versie": 1});
    let approvals = &fake.state.approvals;
    let here = Some(talk.session.as_str());
    assert!(approvals.begin_question_of_card(id, 1, here).is_none());
    talk.card("voorstel_tonen", card.clone()).await;
    assert!(approvals.begin_question_of_card(id, 2, here).is_none());
    let open = approvals.begin_question_of_card(id, 1, here).unwrap();
    let second = talk
        .asked("akkoord_opnieuw_vragen", ask.clone(), "accept", || {})
        .await;
    assert!(second.questions.is_empty() && second.text.contains("voorstel_tonen"));
    assert!(!open.is_taken_over() && fake.sent().is_empty());
    // With a new card it has the question, also while the first one is still open: its client may be gone.
    talk.card("voorstel_tonen", card).await;
    let third = talk
        .asked("akkoord_opnieuw_vragen", ask, "accept", || {})
        .await;
    assert_eq!(third.questions.len(), 1, "{}", third.text);
    assert!(open.is_taken_over());
    assert_eq!(fake.sent().len(), 1);
}
