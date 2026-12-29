//! e-Boekhouden's own form writes 0 as the total of an invoice. The list of invoices has it then, and what stands nowhere is not known.

use super::goes_out::{example, of};
use super::*;

const LIST: &str = "GET factuur/normaal/gridtable";

/// The answer of the list, for an invoice with this id.
type List<'a> = &'a dyn Fn(u64) -> Value;

fn list(id: u64, total: Value) -> Value {
    // Another invoice with that number: it goes by the id.
    let other = json!([99, "F00012", 9_999.0]);
    grid(
        &["id", "nummer", "bedragIncl"],
        json!([other, [id, "F00012", total]]),
    )
}

/// What each tool that says a total says when the invoice has none, with this in the list.
async fn totals(rows: List<'_>, regels: Option<Value>) -> Vec<String> {
    let mut said = Vec::new();
    for (tool, label) in [
        ("factuur_mailen", "Totaal van de factuur"),
        ("facturen_mailen", "Factuur «F00012»"),
        ("peppol_versturen", "Totaal incl. btw"),
        ("uren_bij_factuur", "Nu op de factuur"),
        ("factuur_verwijderen", "Totaal incl. btw"),
    ] {
        let (fake, call) = example(tool, 0).await;
        let id = match tool {
            "uren_bij_factuur" => {
                let found = fake.answers.lock().unwrap()["GET factuur/searchexisting"].clone();
                found[0]["factuurId"].as_u64().unwrap()
            }
            _ => 12,
        };
        fake.with(&format!("GET factuur/{id}"), "totaal", json!(0));
        fake.answer(LIST, rows(id));
        if let Some(regels) = &regels {
            fake.answer(&format!("GET factuuritem/griditems {id}"), regels.clone());
        }
        let (_, lines) = fake.says(tool, call).await;
        said.push(of(&lines, label).unwrap().to_owned());
        let asked = fake.asked.lock().unwrap();
        let many = asked.iter().filter(|key| *key == LIST).count();
        assert_eq!(many, 1, "{tool}: one call more");
        // It decides nothing, so it is read before what does.
        let at = |one: &str| asked.iter().rposition(|key| key == one).unwrap();
        assert!(at(LIST) < at(&format!("GET factuur/{id}")), "{tool}");
    }
    said
}

fn all_say(said: &[String], what: &str) {
    assert_eq!(said.len(), 5);
    assert!(
        said.iter().all(|one| one.starts_with(what)),
        "{what}: {said:#?}"
    );
}

#[tokio::test]
async fn the_list_has_the_total() {
    all_say(&totals(&|id| list(id, json!(345.67)), None).await, "345,67");
}

#[tokio::test]
async fn a_true_zero_is_a_total() {
    // The list has none, and the lines take each other away.
    let line = |many: i64, off: i64| json!({"id": 1, "aantal": many, "prijsIncl": 121.0, "prijsExcl": 100.0, "korting": off, "omschrijving": "Advies"});
    let nothing = json!([line(1, 10), line(-1, 10)]);
    let zero = totals(&|id| list(id, json!(0)), Some(nothing.clone())).await;
    all_say(&zero, "0,00");
    // One without a line.
    let empty = totals(&|id| list(id, json!(0)), Some(json!([]))).await;
    all_say(&empty, "0,00");
    all_say(
        &totals(&|_| list(13, json!(5)), Some(nothing)).await,
        "0,00",
    );
}

#[tokio::test]
async fn what_stands_nowhere_is_not_known() {
    let elsewhere = |_: u64| list(13, json!(5));
    let cases: [(List, Option<Value>); 12] = [
        (&elsewhere, None),
        (&|id| list(id, json!(null)), None),
        (&|_| json!({"__status": 500}), None),
        (&|_| json!("no list"), None),
        // They come to something, and that is not worked out here.
        (
            &elsewhere,
            Some(json!([{"id": 1, "aantal": 1, "prijsIncl": 121.0, "omschrijving": "Advies"}])),
        ),
        (&elsewhere, Some(json!([]))),
        // A 0 in the list, and lines that cost something: one of the two is not true.
        (
            &|id| list(id, json!(0)),
            Some(json!([{"id": 1, "aantal": 1, "prijsIncl": 121.0, "omschrijving": "Advies"}])),
        ),
        // A 0 in the list, and lines that cannot be worked out: a discount as an amount, a price that is not there.
        (
            &|id| list(id, json!(0)),
            Some(
                json!([{"id": 1, "aantal": 1, "prijsIncl": 121.0, "korting": 100, "kortingIsPerc": false, "omschrijving": "Advies"}]),
            ),
        ),
        (
            &|id| list(id, json!(0)),
            Some(json!([{"id": 1, "aantal": 1, "omschrijving": "Advies"}])),
        ),
        // The price with btw is 0 and the one without is not, whatever the list says.
        (
            &|id| list(id, json!(0)),
            Some(
                json!([{"id": 1, "aantal": 1, "prijsIncl": 0, "prijsExcl": 100.0, "omschrijving": "Advies"}]),
            ),
        ),
        (
            &elsewhere,
            Some(
                json!([{"id": 1, "aantal": 1, "prijsIncl": 0, "prijsExcl": 100.0, "omschrijving": "Advies"}]),
            ),
        ),
        // A discount as an amount: whether it goes off each or off all is not known.
        (
            &elsewhere,
            Some(
                json!([{"id": 1, "aantal": 1, "prijsIncl": 121.0, "korting": 100, "kortingIsPerc": false, "omschrijving": "Advies"}]),
            ),
        ),
    ];
    for (rows, regels) in cases {
        for said in totals(rows, regels).await {
            assert!(said.contains("onbekend"), "{said}");
        }
    }
}

/// An invoice that has its own total costs no call more.
#[tokio::test]
async fn its_own_total_is_enough() {
    let (fake, call) = example("factuur_mailen", 0).await;
    let (_, said) = fake.says("factuur_mailen", call).await;
    assert_eq!(of(&said, "Totaal van de factuur"), Some("121,00"));
    assert!(!fake.asked.lock().unwrap().iter().any(|key| key == LIST));
}

/// Of a long list the newest invoices are at one end of it, and which end is not known.
#[tokio::test]
async fn a_long_list_is_looked_at_from_both_ends() {
    const END: &str = "GET factuur/normaal/gridtable +3000";
    let long = |id: u64| {
        let mut list = list(id, json!(345.67));
        list["rowCount"] = json!(5_000);
        list
    };
    for (first, last, says, second) in [
        (long(12), long(13), "345,67", false),
        (long(13), long(12), "345,67", true),
        (long(13), long(14), "onbekend", true),
    ] {
        let (fake, call) = example("factuur_mailen", 0).await;
        fake.with("GET factuur/12", "totaal", json!(0));
        fake.answer(LIST, first);
        fake.answer(END, last);
        let (_, said) = fake.says("factuur_mailen", call).await;
        let total = of(&said, "Totaal van de factuur").unwrap();
        assert!(total.starts_with(says), "{total}");
        let asked = fake.asked.lock().unwrap();
        let many = |key: &str| asked.iter().filter(|one| *one == key).count();
        assert_eq!((many(LIST), many(END)), (1, usize::from(second)));
    }
}

/// A yes for "onbekend" is carried out when the list still cannot be read, and another amount than was shown is asked anew.
#[tokio::test]
async fn a_yes_does_not_wait_for_the_list() {
    let broken = json!({"__status": 500});
    for (first, then, goes) in [
        (broken.clone(), broken.clone(), true),
        (list(12, json!(345.67)), list(12, json!(345.67)), true),
        (list(12, json!(345.67)), list(12, json!(345.68)), false),
        (list(12, json!(345.67)), broken, false),
    ] {
        let (fake, call) = example("factuur_mailen", 0).await;
        fake.with("GET factuur/12", "totaal", json!(0));
        fake.answer(
            "POST factuur/mail",
            json!({"sendCount": 1, "errorCount": 0}),
        );
        fake.answer(LIST, first);
        let (id, _) = fake.says("factuur_mailen", call).await;
        fake.answer(LIST, then.clone());
        assert!(fake.state.approvals.decide(id, true, 1));
        if goes {
            assert_eq!(fake.ended(id).await.status, Status::Done);
        } else {
            let now = waits_again(&fake.state, id).await;
            assert!(format!("{:?}", now.stopped).contains("345,67"));
        }
        assert_eq!(fake.sent().len(), usize::from(goes), "{then}");
    }
}

/// The list is read before the moment the ten seconds count from, so an answer of it never takes of them.
#[test]
fn the_list_is_read_before_what_decides() {
    for (source, tool, decides) in [
        (
            include_str!("../../tools.rs"),
            "factuur_mailen",
            ".whole_invoice(",
        ),
        (
            include_str!("../../tools.rs"),
            "factuur_verwijderen",
            "run.deciding()",
        ),
        (
            include_str!("../../tools/uren_beheer.rs"),
            "uren_bij_factuur",
            "run.deciding()",
        ),
        (
            include_str!("../../tools/verkoop.rs"),
            "peppol_versturen",
            ".whole_invoice(",
        ),
        (
            include_str!("../../tools/verkoop.rs"),
            "facturen_mailen",
            ".whole_invoice(",
        ),
    ] {
        let body = source.split(&format!("async fn {tool}(")).nth(1).unwrap();
        let body = body.split("\n    #[tool(").next().unwrap();
        let list = body.find(".factuur_rij").unwrap();
        let first = body.find(decides).unwrap();
        assert!(list < first, "{tool}");
        assert_eq!(body.matches(".factuur_rij").count(), 1, "{tool}");
    }
}

/// The card of an invoice in the chat.
#[tokio::test]
async fn an_invoice_that_is_shown_has_it_too() {
    let (fake, _) = example("factuur_mailen", 0).await;
    fake.with("GET factuur/12", "totaal", json!(0));
    fake.answer(LIST, list(12, json!(345.67)));
    let card = fake
        .talk()
        .await
        .call("factuur_tonen", json!({"id": 12}))
        .await;
    assert!(!card.error && card.text.contains("345,67"), "{}", card.text);
}
