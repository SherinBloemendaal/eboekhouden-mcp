//! What is read last before a request leaves. Whatever of it is another then than what the yes was for, nothing goes: not of one tool or another, but of
//! every tool in `hostile/tools.json`.

use super::goes_out::example;
use super::*;

/// The same with other words and numbers in it. An id stays, so that it still is about the same thing; in a setting it is what was chosen (`ids`).
fn another(value: &Value, ids: bool) -> Value {
    match value {
        Value::Object(map) => {
            let is_id = |key: &str| !ids && (key == "id" || key.ends_with("Id")) || key == "name";
            let each = |(key, value): (&String, &Value)| match is_id(key) {
                true => (key.clone(), value.clone()),
                false => (key.clone(), another(value, ids)),
            };
            Value::Object(map.iter().map(each).collect())
        }
        // The first of a row in a list is its id.
        Value::Array(all) if all.first().is_some_and(Value::is_u64) => {
            let (id, rest) = all.split_first().unwrap();
            Value::Array(
                [id.clone()]
                    .into_iter()
                    .chain(rest.iter().map(|one| another(one, ids)))
                    .collect(),
            )
        }
        Value::Array(all) => Value::Array(all.iter().map(|one| another(one, ids)).collect()),
        Value::Number(number) => match number.as_u64() {
            Some(whole) => json!(whole + 1),
            None => json!(number.as_f64().unwrap() + 1.0),
        },
        Value::Bool(is) => json!(!is),
        // The last digit, so a day stays a day and a number a number; else a letter more.
        Value::String(text) => match text.rfind(|c: char| c.is_ascii_digit()) {
            Some(at) => {
                let next = (text.as_bytes()[at] - b'0' + 1) % 10;
                json!(format!("{}{next}{}", &text[..at], &text[at + 1..]))
            }
            None => json!(format!("{text}x")),
        },
        other => other.clone(),
    }
}

/// What a tool reads to choose from, to find a name with or to take something from that these arguments do not ask for. It is another, and nothing of that is in
/// the request or its words. Per example: the same list can decide something in another one.
const DECIDES_NOTHING: &[(&str, &[&str])] = &[
    (
        "GET aanmaansjabloon/soort/E",
        &["aanmaning_versturen 0", "aanmaning_versturen 1"],
    ),
    ("GET artikelgroep", &["artikel_wijzigen 0"]),
    (
        "GET btwinfo/all",
        &[
            "abonnement_wijzigen 0",
            "abonnement_wijzigen 4",
            "abonnementen_factureren 0",
            "factuur_crediteren 0",
            "factuur_verwerken 0",
            "factuur_wijzigen 0",
            "mutatie_toevoegen 3",
            "mutatie_toevoegen 5",
            "standaardfactuur_wijzigen 0",
        ],
    ),
    ("GET btwinfo/btwplichtig", &["standaardfactuur_wijzigen 0"]),
    ("GET btwinfo/info", &["importregel_wijzigen 0"]),
    ("GET btwinfo/info/VERK", &["activiteit_wijzigen 0"]),
    ("GET eenheid", &["artikel_wijzigen 0"]),
    (
        "GET emailsjabloonab/forfactuur",
        &["standaardfactuur_wijzigen 0", "standaardfactuur_wijzigen 1"],
    ),
    (
        "GET factuur/nextfactuurnummer",
        &["abonnement_toevoegen 0", "abonnement_toevoegen 1"],
    ),
    (
        "GET factuuritem/griditems 501",
        &["standaardfactuur_wijzigen 0", "standaardfactuur_wijzigen 1"],
    ),
    (
        "GET factuursetting",
        &["standaardfactuur_wijzigen 0", "standaardfactuur_wijzigen 1"],
    ),
    (
        "GET factuursjabloon/active",
        &["standaardfactuur_wijzigen 0", "standaardfactuur_wijzigen 1"],
    ),
    (
        "GET grootboekrekening/categories",
        &["grootboekrekening_wijzigen 0"],
    ),
    (
        "GET grootboekrekening/gridtable",
        &[
            "abonnement_wijzigen 0",
            "abonnement_wijzigen 4",
            "artikel_toevoegen 0",
            "artikel_wijzigen 0",
            "factuur_crediteren 0",
            "factuur_wijzigen 0",
            "rekeninggroep_wijzigen 0",
            "standaardfactuur_wijzigen 0",
        ],
    ),
    (
        "GET grootboekrekening/search",
        &["activiteit_wijzigen 0", "importregel_wijzigen 0"],
    ),
    (
        "GET grootboekrekening/selectlist/BAL",
        &["vastactief_wijzigen 0"],
    ),
    (
        "GET grootboekrekening/selectlist/VW",
        &["vastactief_wijzigen 0"],
    ),
    (
        "GET grootboekrekening/selectlist/actief/VWBAL",
        &["artikel_wijzigen 0"],
    ),
    ("GET mutatie/nr/16/model", &["archief_koppelen 0"]),
    (
        "GET offerteagenda/gridtable/7",
        &["offerte_agenda_verwijderen 0", "offerte_agenda_wijzigen 0"],
    ),
    (
        "GET offertevoortgang/gridtable/7",
        &[
            "offerte_voortgang_verwijderen 0",
            "offerte_voortgang_wijzigen 0",
        ],
    ),
    ("GET rekeninggroep", &["grootboekrekening_wijzigen 0"]),
    ("GET relatie/5", &["project_wijzigen 0"]),
    (
        "GET setting/administratie.niet-btw-plichtig",
        &["activiteit_toevoegen 0", "activiteit_wijzigen 0"],
    ),
    (
        "GET setting/administratie.use-extended-btwcodes",
        &[
            "importregel_toevoegen 0",
            "importregel_verwijderen 0",
            "importregel_wijzigen 0",
        ],
    ),
    (
        "GET setting/administratie.use-kostenplaatsen",
        &["activiteit_wijzigen 0"],
    ),
    (
        "GET setting/administratie.use-voorraad",
        &["artikel_wijzigen 0"],
    ),
    ("GET user", &["offerte_toevoegen 0"]),
    (
        "GET user/selectlist",
        &["offerte_agenda_wijzigen 0", "project_wijzigen 0"],
    ),
    ("GET vasteactivagroep", &["vastactief_wijzigen 0"]),
    (
        "GET voortgangsoort/selectlist",
        &["offerte_voortgang_wijzigen 0"],
    ),
];

/// Of these examples there is nothing in the answer that can be another.
const IS_EMPTY: &[(&str, &[&str])] = &[
    ("GET folder/1/koppel", &["archief_verwijderen 0"]),
    (
        "GET kostenplaats/GetByArtikelId/31",
        &["artikel_wijzigen 0"],
    ),
];

fn all_of(list: &[(&str, &[&str])]) -> Vec<String> {
    let of = |(key, examples): &(&str, &[&str])| -> Vec<String> {
        examples.iter().map(|one| format!("{one}: {key}")).collect()
    };
    list.iter().flat_map(of).collect()
}

/// What was asked after the yes, until the first request that changes something.
fn before_it_left(asked: &[String]) -> Option<&[String]> {
    let leaves = |one: &String| {
        !one.starts_with("GET ") && !one.contains("auth") || one == "GET incassobestand/create"
    };
    asked.iter().position(leaves).map(|at| &asked[..at])
}

/// There is nothing in it that can be another.
#[derive(Debug)]
struct Empty;

/// Says yes to this example, with something of it changed right before the last read of `key`. What was asked after the yes.
async fn yes(
    tool: &str,
    nth: usize,
    key: Option<(&str, usize, &str)>,
) -> Option<Result<Vec<String>, Empty>> {
    let (fake, call) = example(tool, nth).await;
    let said = fake.talk().await.call(tool, call).await;
    if said.error {
        return None;
    }
    let id = said.id();
    if let Some((before, times, key)) = key {
        let was = fake.answers.lock().unwrap().get(key).cloned()?;
        let now = another(&was, key == "GET factuursetting");
        if now == was {
            return Some(Err(Empty));
        }
        fake.meanwhile(before, times, key, now);
    }
    let so_far = fake.asked.lock().unwrap().len();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    for _ in 0..2_000 {
        let status = fake.state.approvals.get(id).unwrap().record.status;
        if status != Status::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let asked = fake.asked.lock().unwrap();
    Some(Ok(asked[so_far..].to_vec()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_another_at_the_last_read_goes_nowhere() {
    let all: Value = serde_json::from_str(include_str!("../../hostile/tools.json")).unwrap();
    let mut tries = tokio::task::JoinSet::new();
    for (tool, examples) in all.as_object().unwrap() {
        for nth in 0..examples.as_array().unwrap().len() {
            let tool = tool.clone();
            tries.spawn(async move {
                let (mut tried, mut went, mut empty) = (0, Vec::new(), Vec::new());
                let Some(Ok(asked)) = yes(&tool, nth, None).await else {
                    return (tried, went, empty);
                };
                let reads = before_it_left(&asked).unwrap_or_default();
                for (at, key) in reads.iter().enumerate().skip(1) {
                    // The last time it is read, and what is read before that.
                    if reads[at + 1..].contains(key) {
                        continue;
                    }
                    // Two go at a time, so the one right before it can be answered after it.
                    let earlier = reads[..at].iter().rposition(|one| one == key);
                    let from = at.saturating_sub(3).max(earlier.unwrap_or(0));
                    let before = &reads[from];
                    let times = reads[..=from].iter().filter(|one| *one == before).count();
                    let is = format!("{tool} {nth}: {key}");
                    match yes(&tool, nth, Some((before, times, key))).await {
                        Some(Ok(asked)) => {
                            tried += 1;
                            went.extend(before_it_left(&asked).map(|_| is));
                        }
                        Some(Err(Empty)) => empty.push(is),
                        // A page further on, that this stand-in answers from the first.
                        None => {}
                    }
                }
                (tried, went, empty)
            });
        }
    }
    let (mut tried, mut went, mut empty) = (0, Vec::new(), Vec::new());
    while let Some(one) = tries.join_next().await {
        let (many, these, nothing) = one.unwrap();
        tried += many;
        went.extend(these);
        empty.extend(nothing);
    }
    // Exactly these: one that decides nothing any more has to go from the list as well.
    for (found, listed, what) in [
        (
            went,
            all_of(DECIDES_NOTHING),
            "it went although this was another",
        ),
        (empty, all_of(IS_EMPTY), "there is nothing in it to change"),
    ] {
        let new: Vec<_> = found.iter().filter(|one| !listed.contains(one)).collect();
        let old: Vec<_> = listed.iter().filter(|one| !found.contains(one)).collect();
        assert!(
            new.is_empty() && old.is_empty(),
            "{what}: {new:?}, and not any more: {old:?}"
        );
    }
    assert!(tried > 250, "only {tried} were tried");
}

/// The booking of an invoice names only its id. The list is read last, and says by then that it is of another day, for another one or of another amount.
#[tokio::test]
async fn an_invoice_is_booked_as_it_was_shown_or_not() {
    const TOOL: &str = "factuur_verwerken";
    const LIST: &str = "GET factuur/normaal/gridtable";
    for (at, now) in [
        (2, json!("2026-10-01T00:00:00")),
        (3, json!("F00099")),
        (4, json!("Iemand anders")),
        (5, json!(900.0)),
        (6, json!(1089.0)),
    ] {
        let (fake, call) = example(TOOL, 0).await;
        let id = fake.talk().await.call(TOOL, call).await.id();
        let mut list = fake.answers.lock().unwrap()[LIST].clone();
        list["data"][0][at] = now;
        // After everything else of it was read.
        fake.meanwhile("GET factuuritem/griditems 12", 1, LIST, list);
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let waits = waits_again(&fake.state, id).await;
        assert!(waits.stopped.is_some(), "{at}: {:?}", waits.lines[0]);
        assert!(fake.sent().is_empty(), "{at}: {:?}", fake.sent());
    }
}

/// The 0 of an invoice that was made in e-Boekhouden's own form is no amount, in the list neither.
#[tokio::test]
async fn an_invoice_that_is_booked_has_no_total_on_a_guess() {
    const TOOL: &str = "factuur_verwerken";
    let (fake, call) = example(TOOL, 0).await;
    fake.with("GET factuur/12", "totaal", json!(0));
    let mut list = fake.answers.lock().unwrap()["GET factuur/normaal/gridtable"].clone();
    (list["data"][0][5], list["data"][0][6]) = (json!(0), json!(0));
    fake.answer("GET factuur/normaal/gridtable", list);
    let (id, said) = fake.says(TOOL, call).await;
    let total = super::goes_out::of(&said, "Totaal incl. btw").unwrap();
    assert!(total.starts_with("onbekend"), "{said:?}");
    assert_eq!(super::goes_out::of(&said, "Totaal excl. btw"), None);
    let facts = fake.state.approvals.whole(id).unwrap().facts.unwrap();
    assert_eq!(facts.total, None);
}
