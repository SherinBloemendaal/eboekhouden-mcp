//! A discount on a line of what is sent: without it the lines do not come to the total and nothing says why. Where the lines are in the words it
//! stands with its line; one mail has them beside the words, so there it is said apart. Each way a yes is asked has it: the question of the client, what Gideon gets, and the card in the chat.

use super::socket::Open;
use super::*;

fn regels() -> Value {
    let regel = |id: u64, korting: Value, percent: bool| json!({"id": id, "omschrijving": format!("Regel {id}"), "aantal": 1, "btw": "HOOG_VERK_21", "prijsExcl": 100.0, "prijsIncl": 121.0, "korting": korting, "kortingIsPerc": percent});
    json!([
        regel(1, json!(10), true),
        regel(2, json!(0), true),
        regel(3, json!(15), false)
    ])
}

/// What the words of a proposal say of a discount.
fn said(one: &Value) -> Vec<(String, String)> {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let words = one["words"].as_array().unwrap().iter();
    words
        .map(|line| (text(&line["label"]), text(&line["value"])))
        .filter(|(label, _)| label.starts_with("Korting"))
        .collect()
}

/// Asks with this call, closes the question, and gives it with what Gideon and the card say of the same proposal.
async fn asked(fake: Fake, tool: &str, call: Value) -> (String, Value, Value) {
    let open = Open::new(fake).await;
    let talk = open.fake.talk().await;
    let mut question = talk.asked(tool, call, "cancel", || {}).await;
    let id = question.id();
    assert_eq!(question.questions.len(), 1);
    let card = talk
        .call("voorstel_tonen", json!({"voorstel_id": id}))
        .await;
    assert!(!card.error, "{}", card.text);
    assert!(open.fake.sent().is_empty(), "{:?}", open.fake.sent());
    (
        question.questions.remove(0),
        open.proposal(id).await,
        json!(card.text),
    )
}

/// Every one of `is` stands in the question, in the words for Gideon and on the card, and no other discount does.
fn everywhere((question, gideon, card): &(String, Value, Value), is: &[(&str, &str)]) {
    let is: Vec<(String, String)> = is
        .iter()
        .map(|(label, much)| ((*label).to_owned(), (*much).to_owned()))
        .collect();
    assert_eq!(said(gideon), is);
    let card = card.as_str().unwrap();
    for (label, much) in &is {
        assert!(
            card.contains(&format!("{label}: {much}")),
            "{label} on the card: {card}"
        );
        assert!(
            question.contains(&format!("{label}: {much}")),
            "{label} in the question: {question}"
        );
    }
    for text in [question.as_str(), card] {
        assert_eq!(text.matches("Korting op regel").count(), is.len(), "{text}");
    }
}

/// The lines themselves are in the words, each with its discount, in the question, for Gideon and on the card.
fn with_its_line((question, gideon, card): &(String, Value, Value), label: &str) {
    let each = [
        "1 x voor 100,00 per stuk excl. btw, korting 10%: «Regel 1»",
        "1 x voor 100,00 per stuk excl. btw: «Regel 2»",
        "1 x voor 100,00 per stuk excl. btw, korting 15,00: «Regel 3»",
    ];
    // Of one invoice each line on its own, of several those of one together.
    let is: Vec<(String, String)> = match label {
        "Regel" => (1..)
            .zip(each)
            .map(|(at, one)| (format!("Regel {at}"), one.to_owned()))
            .collect(),
        _ => vec![(label.to_owned(), each.join("; "))],
    };
    let words = gideon["words"].as_array().unwrap();
    for (label, one) in is {
        let line = words.iter().find(|line| line["label"] == label.as_str());
        assert_eq!(line.unwrap()["value"], one.as_str());
        for text in [question.as_str(), card.as_str().unwrap()] {
            assert!(
                text.contains(&label) && text.contains(&one),
                "{label} in {text}"
            );
        }
    }
}

const BOTH: [(&str, &str); 2] = [
    ("Korting op regel 1", "10%"),
    ("Korting op regel 3", "15,00"),
];

#[tokio::test]
async fn one_mail_says_its_discount() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.answer("GET factuuritem/griditems", regels());
    everywhere(&asked(fake, "factuur_mailen", mail()).await, &BOTH);
    // Gideon draws what stands beside the letter, and has the words behind a tap: so it is there as well, and the UBL with it.
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.answer("GET factuuritem/griditems", regels());
    let mut call = mail();
    call["ubl"] = json!(true);
    let with_ubl = asked(fake, "factuur_mailen", call).await;
    everywhere(&with_ubl, &BOTH);
    let notes = with_ubl.1["mail"]["notes"].as_array().unwrap();
    let labels: Vec<&str> = notes
        .iter()
        .map(|note| note["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Bijlage", BOTH[0].0, BOTH[1].0]);
    assert!(
        notes[0]["value"]
            .as_str()
            .unwrap()
            .contains("als pdf en als UBL")
    );
    for note in notes {
        assert!(
            with_ubl.1["words"].as_array().unwrap().contains(note),
            "the same as in the words: {note}"
        );
    }
    assert_eq!(
        with_ubl.2.as_str().unwrap().matches("en als UBL").count(),
        1,
        "once on the card"
    );
    // And without one nothing is said of it.
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let plain = asked(fake, "factuur_mailen", mail()).await;
    everywhere(&plain, &[]);
    assert_eq!(plain.1["mail"]["notes"], json!([]));
}

/// With several, which invoice it is of.
#[tokio::test]
async fn many_mails_say_whose_discount_it_is() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    two_invoices(&fake);
    fake.answer("GET factuuritem/griditems 13", regels());
    let it = asked(fake, "facturen_mailen", bulk()).await;
    with_its_line(&it, "Regels van factuur «F00013»");
}

/// The same for what goes another way: over Peppol, and a quote.
#[tokio::test]
async fn peppol_and_a_quote_say_it_too() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.answer("GET factuuritem/griditems", regels());
    fake.answer(
        "GET relatie/3",
        json!({"id": 3, "bedrijf": "De Eik", "email": "info@deeik.example", "kvkNummer": "87654321", "obNummer": "NL1", "peppolId": "0106:12345678"}),
    );
    fake.answer("GET peppol/getpeppolaccount", json!({"id": 1}));
    fake.answer("GET factuur/haspeppolverzending/12", json!(false));
    with_its_line(
        &asked(fake, "peppol_versturen", json!({"id": 12})).await,
        "Regel",
    );

    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.answer(
        "GET offerte/7",
        json!({"id": 7, "nummer": "O-7", "relatieId": 3}),
    );
    fake.answer("GET offerteregel/getbyofferteid/7", regels());
    let mut call = json!({"id": 7, "onderwerp": "Offerte", "bericht": "Hierbij"});
    with_its_line(&asked(fake, "offerte_mailen", call.clone()).await, "Regel");
    // The quote does not go along: then nothing is said of its lines.
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.answer(
        "GET offerte/7",
        json!({"id": 7, "nummer": "O-7", "relatieId": 3}),
    );
    fake.answer("GET offerteregel/getbyofferteid/7", regels());
    call["pdf"] = json!(false);
    let without = asked(fake, "offerte_mailen", call).await;
    let words = without.1["words"].to_string();
    assert!(
        !words.contains("Regel 1") && !words.contains("Totaal"),
        "{words}"
    );
}

/// One yes is enough when nothing changed, and another discount asks again and says which it was.
#[tokio::test]
async fn a_yes_is_for_the_discount_that_was_shown() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET factuuritem/griditems", regels());
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1);

    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET factuuritem/griditems", regels());
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let mut other = regels();
    other[0]["korting"] = json!(50);
    fake.answer("GET factuuritem/griditems", other);
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let now = waits_again(&fake.state, id).await;
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    let words = format!("{:?}", now.lines);
    assert!(words.contains("was 10%, is nu 50%"), "{words}");
}

/// What an answer tells of it names the lines as the proposal does.
#[tokio::test]
async fn a_change_of_more_lines_is_told_as_it_was_shown() {
    let all = |korting: u64| -> Value {
        let mut regels = regels();
        regels.as_array_mut().unwrap().iter_mut().for_each(|regel| {
            regel["korting"] = json!(korting);
            regel["kortingIsPerc"] = json!(true);
        });
        regels
    };
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET factuuritem/griditems", all(10));
    let talk = fake.talk().await;
    let id = talk.call("factuur_mailen", mail()).await.id();
    fake.answer("GET factuuritem/griditems", all(50));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    waits_again(&fake.state, id).await;
    let status = talk
        .call("akkoord_status", json!({"voorstel_id": id}))
        .await;
    assert!(
        status.text.contains("Korting op regels 1 t/m 3"),
        "{}",
        status.text
    );
    assert!(!status.text.contains("van Korting"), "{}", status.text);
    let open = Open::new(fake).await;
    let one = open.proposal(id).await;
    let differs = one["stopped"]["differs"].as_array().unwrap();
    let discount = differs.iter().find(|one| one["was"] == "10%").unwrap();
    assert_eq!(
        (&discount["label"], &discount["now"]),
        (&json!("Korting op regels 1 t/m 3"), &json!("50%"))
    );
}
