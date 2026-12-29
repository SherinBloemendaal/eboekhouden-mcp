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
    assert_eq!(card["knop"]["tekst"], "Boeken in de chat");
    let sentence = card["knop"]["zin"].as_str().unwrap();
    assert!(
        sentence.contains(&format!("voorstel {id}, versie {revision}"))
            && sentence.contains("e_boekhouden__akkoord_opnieuw_vragen"),
        "{sentence}"
    );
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
    assert_eq!(
        talk.call("voorstel_tonen", json!({})).await.text,
        "Er wacht niets op akkoord."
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
        assert!(
            card["kaarten"][1]["kaart"]["knop"]["zin"]
                .as_str()
                .unwrap()
                .contains(&second.to_string())
        );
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
