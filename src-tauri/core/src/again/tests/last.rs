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
        &[
            "aanmaning_versturen 0",
            "aanmaning_versturen 1",
            "aanmaning_versturen 2",
        ],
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
    ("GET factuur/110", &["incassobestand_maken 0"]),
    ("GET factuur/111", &["incassobestand_maken 0"]),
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
            "grootboekrekening_toevoegen 0",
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
    (
        "GET icpopgave/regels/2026K3/1A/gridtable",
        &["icp_regel_verwijderen 0", "icp_regel_wijzigen 0"],
    ),
    (
        "GET icpopgave/regels/2026K3/1A/gridtable +200",
        &["icp_regel_verwijderen 0", "icp_regel_wijzigen 0"],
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
    (
        "GET rekeninggroep",
        &[
            "grootboekrekening_wijzigen 0",
            "rekeninggroep_toevoegen 0",
            "rekeninggroep_verwijderen 0",
            "rekeninggroep_wijzigen 0",
        ],
    ),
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
        &["artikel_toevoegen 0", "artikel_wijzigen 0"],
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
    ("GET factuur/normaal/gridtable", &["uren_bij_factuur 0"]),
    ("GET folder/1/koppel", &["archief_verwijderen 0"]),
    (
        "GET kostenplaats/GetByArtikelId/31",
        &["artikel_wijzigen 0"],
    ),
    ("GET peppol/getpeppolaccount", &["peppol_versturen 0"]),
];

fn all_of(list: &[(&str, &[&str])]) -> Vec<String> {
    let of = |(key, examples): &(&str, &[&str])| -> Vec<String> {
        examples.iter().map(|one| format!("{one}: {key}")).collect()
    };
    list.iter().flat_map(of).collect()
}

/// Of these nothing was tried. The layout of an invoice goes by the editor, a site of its own that this stand-in has not, and it gives one answer to the four
/// searches of the beginbalans.
const LEFT_OUT: &[&str] = &[
    "beginbalans_wijzigen 0: no proposal comes of it here",
    "sjabloon_wijzigen 0: no proposal comes of it here",
];

/// Whether this one changes something, or leaves for somebody. e-Boekhouden makes a debit file, an ICP-opgave and a link to pay on a GET; the second is
/// what another tool only reads.
fn leaves(tool: &str, one: &str) -> bool {
    const OPENS: [&str; 3] = [
        "icp_opgave_openen",
        "icp_opgave_wijzigen",
        "icp_regel_toevoegen",
    ];
    !one.starts_with("GET ") && !one.contains("auth")
        || one == "GET incassobestand/create"
        || one.starts_with("GET aangifte/pay/")
        || OPENS.contains(&tool) && one.starts_with("GET icpopgave/20")
}

fn left(tool: &str, asked: &[String]) -> usize {
    asked.iter().filter(|one| leaves(tool, one)).count()
}

/// What e-Boekhouden answers from the nth time on, where that is more than `true`: with this each example goes on to its end.
const TAKEN: &[(&str, &str, usize, &str)] = &[
    (
        "aanmaning_versturen 0",
        "POST OpenPost/aanmaning",
        1,
        r#"{"noEmail": 0, "sendEmails": 1}"#,
    ),
    (
        "aanmaning_versturen 1",
        "POST OpenPost/aanmaning",
        1,
        r#"{"noEmail": 0, "sendEmails": 1}"#,
    ),
    (
        "aanmaning_versturen 2",
        "POST OpenPost/aanmaning",
        1,
        r#"{"noEmail": 0, "sendEmails": 5}"#,
    ),
    (
        "aanmaning_versturen 2",
        "POST OpenPost/aanmaning",
        2,
        r#"{"noEmail": 0, "sendEmails": 2}"#,
    ),
    ("offerte_toevoegen", "POST offerte", 1, r#"{"id": 9}"#),
    ("offerte_toevoegen", "POST offerteregel", 1, "true"),
    (
        "offerte_toevoegen",
        "GET offerte/9",
        1,
        r#"{"id": 9, "nummer": "OF-00009"}"#,
    ),
    ("offerte_wijzigen", "PUT offerte", 1, "true"),
    ("offerte_wijzigen", "POST offerteregel", 1, "true"),
    ("offerte_wijzigen", "DELETE offerteregel/71", 1, "true"),
    ("offerte_wijzigen", "DELETE offerteregel/72", 1, "true"),
    (
        "factuur_verwerken",
        "POST factuur/bulkverwerk",
        1,
        r#"{"verwerkt": 1}"#,
    ),
    (
        "mutatie_verwijderen",
        "POST mutatie/bulk/delete",
        1,
        r#"{"removedIds": [777]}"#,
    ),
    (
        "openpost_afboeken",
        "POST openpost/wegboeken",
        1,
        r#"{"successIds": ["F001"], "errorIds": []}"#,
    ),
    (
        "openposten_verrekenen",
        "POST openpost/verrekenen",
        1,
        r#"{"mutatieNummer1": 5001, "mutatieNummer2": 5002}"#,
    ),
    // The files themselves this stand-in has not: then the change is done, with a note.
    (
        "betaalbestand_maken",
        "POST openpost/export/betaalbestand",
        1,
        r#"{"fileId": 4411, "succesCount": 1}"#,
    ),
    (
        "incassobestand_maken",
        "GET incassobestand/create",
        1,
        r#""incasso.xml""#,
    ),
    (
        "btwaangifte_betaallink",
        "GET aangifte/pay/5",
        1,
        r#"{"startPaymentUrl": "https://betalen.example/5"}"#,
    ),
    ("icp_opgave_openen", "GET icpopgave/2026/K/3", 1, OPGAVE),
    (
        "icp_opgave_openen",
        "GET icpopgave/regels/2026K3/1A/gridtable",
        1,
        NO_ROWS,
    ),
    (
        "icp_opgave_openen",
        "GET icpopgave/regels/2026K3/1B/gridtable",
        1,
        NO_ROWS,
    ),
    (
        "icp_opgave_openen",
        "GET icpopgave/regels/2026K3/2/gridtable",
        1,
        NO_ROWS,
    ),
    (
        "icp_opgave_openen",
        "GET icpopgave/regels/2026K3/3A/gridtable",
        1,
        NO_ROWS,
    ),
    (
        "icp_opgave_openen",
        "GET icpopgave/regels/2026K3/3B/gridtable",
        1,
        NO_ROWS,
    ),
    (
        "icp_opgave_openen",
        "GET icpopgave/regels/2026K3/4/gridtable",
        1,
        NO_ROWS,
    ),
    (
        "icp_opgave_openen",
        "GET aangifte/2026K3/gridtable",
        1,
        NO_ROWS,
    ),
    ("icp_opgave_wijzigen", "GET icpopgave/2026/K/3", 1, OPGAVE),
    ("icp_opgave_wijzigen", "PUT icpopgave", 1, "true"),
    ("icp_regel_toevoegen", "GET icpopgave/2026/K/3", 1, OPGAVE),
    ("icp_regel_toevoegen", "POST icpopgave/regels", 1, "true"),
    (
        "afschrift_inlezen",
        "POST importfile/uploadfile",
        1,
        r#"{"fileId": 5, "customFileId": 6}"#,
    ),
    (
        "afschrift_inlezen",
        "GET importfile/csv/response",
        1,
        r#"{"request": {}, "response": {"requiredTargetColumns": ["Datum", "Omschrijving", "Bedrag"]}}"#,
    ),
];
const NO_ROWS: &str = r#"{"colMetadata": [], "data": [], "rowCount": 0}"#;
const OPGAVE: &str = r#"{"id": 55, "bedrijf": "Studio Noord", "btwNummer": "NL001234567B01", "contactpersoon": "Lisa", "eaPeriod": "2026K3",
    "jaar": 2026, "onderdeelFiscaleEenheid": "", "period": 3, "periodType": "K", "telefoon": ""}"#;

/// All of them end as done, but for these two: a job over the hub, of which this stand-in has only the first call.
const NOT_DONE: &[(&str, Status)] = &[
    ("abonnementen_factureren 0", Status::Waiting),
    ("afschrift_inlezen 0", Status::Failed),
];

/// The examples that go in more than one request, in how many, and how they end here.
const SEVERAL: &[(&str, usize, Status)] = &[
    ("aanmaning_versturen 2", 2, Status::Done),
    ("afschrift_inlezen 0", 2, Status::Failed),
    ("facturen_mailen 0", 3, Status::Done),
    ("icp_opgave_wijzigen 0", 2, Status::Done),
    ("icp_regel_toevoegen 0", 2, Status::Done),
    ("mutatie_toevoegen 0", 3, Status::Done),
    ("mutatie_toevoegen 2", 3, Status::Done),
    ("offerte_toevoegen 0", 2, Status::Done),
    ("offerte_wijzigen 0", 3, Status::Done),
];

/// How often something was another, in all: once at its last read, and once only after that.
const TRIED: usize = 417;

/// There is nothing in it that can be another.
#[derive(Debug)]
struct Empty;

/// Says yes to this example, with another answer to the nth time after it that `key` is asked, and to each after that. The stand-in itself counts them, so it
/// is not by chance. What was asked after the yes.
async fn yes(
    tool: &str,
    nth: usize,
    change: Option<(&str, usize)>,
) -> Option<Result<(Vec<String>, Status), Empty>> {
    let (fake, mut call) = example(tool, nth).await;
    // This is about what is read, and not about how long that takes (`clock`): on a slow machine a look that took more than ten seconds is made once more,
    // and then the last time that something is read is another one.
    fake.state.set_fresh(Duration::from_secs(60 * 60));
    // To the BANK it goes by the old site, that this stand-in has not.
    call.as_object_mut().unwrap().remove("naar_bank");
    fake.answer(ANY_CHANGE, json!(true));
    for (_, key, from, answer) in TAKEN
        .iter()
        .filter(|(of, ..)| *of == tool || *of == format!("{tool} {nth}"))
    {
        let answer = serde_json::from_str(answer).unwrap();
        match from {
            1 => fake.answer(key, answer),
            _ => fake.from(key, *from, answer),
        }
    }
    let said = fake.talk().await.call(tool, call).await;
    if said.error {
        return None;
    }
    let id = said.id();
    if let Some((key, from)) = change {
        let was = fake.answers.lock().unwrap().get(key).cloned()?;
        let now = another(&was, key == "GET factuursetting");
        if now == was {
            return Some(Err(Empty));
        }
        fake.from(key, from, now);
    }
    let so_far = fake.asked.lock().unwrap().len();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    for _ in 0..12_000 {
        let status = fake.state.approvals.get(id).unwrap().record.status;
        if status != Status::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let asked = fake.asked.lock().unwrap();
    let status = fake.state.approvals.get(id).unwrap().record.status;
    Some(Ok((asked[so_far..].to_vec(), status)))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_another_at_the_last_read_goes_nowhere() {
    let all: Value = serde_json::from_str(include_str!("../../hostile/tools.json")).unwrap();
    let mut tries = tokio::task::JoinSet::new();
    for (tool, examples) in all.as_object().unwrap() {
        for nth in 0..examples.as_array().unwrap().len() {
            let tool = tool.clone();
            tries.spawn(async move {
                // At the last read, and only after it.
                let mut tried = [0, 0];
                let (mut went, mut empty) = (Vec::new(), Vec::new());
                let mut other: Vec<String> = Vec::new();
                let mut held: Vec<String> = Vec::new();
                let out = |why: &str| {
                    (
                        [0, 0],
                        Vec::new(),
                        Vec::new(),
                        Some(format!("{tool} {nth}: {why}")),
                        None,
                        Vec::new(),
                        None,
                        Vec::new(),
                    )
                };
                let Some(Ok((asked, status))) = yes(&tool, nth, None).await else {
                    return out("no proposal comes of it here");
                };
                let all_left = left(&tool, &asked);
                if all_left == 0 {
                    return out("nothing leaves here");
                }
                // Before each request that leaves, the first and those after it: a second mail, the next group.
                let mut from = 0;
                for (sent, until) in (0..asked.len())
                    .filter(|at| leaves(&tool, &asked[*at]))
                    .enumerate()
                {
                    let reads = &asked[from..until];
                    for (at, key) in reads.iter().enumerate() {
                        // The last time it is read, and what is read before that.
                        if reads[at + 1..].contains(key) {
                            continue;
                        }
                        // Which time that is, of all after the yes. Two go at a time, and in what order those come in does not matter to it.
                        let last = asked[..=from + at].iter().filter(|one| *one == key).count();
                        let is = match sent {
                            0 => format!("{tool} {nth}: {key}"),
                            _ => format!("{tool} {nth} after {sent}: {key}"),
                        };
                        match yes(&tool, nth, Some((key, last))).await {
                            Some(Ok((asked, ends))) => {
                                tried[0] += 1;
                                let holds = left(&tool, &asked) <= sent;
                                // It waits for another yes, or when a part of it went it ends there and says so.
                                let expect = match (holds, sent) {
                                    (true, 0) => Status::Waiting,
                                    (true, _) => Status::Failed,
                                    (false, _) => status,
                                };
                                other.extend((ends != expect).then(|| format!("{is}: {ends:?}")));
                                went.extend((!holds).then_some(is.clone()));
                            }
                            // Or a page further on, that this stand-in answers from the first.
                            _ => {
                                empty.push(is);
                                continue;
                            }
                        }
                        // And the other way: what becomes another only after that answer stops nothing of this request. So it is by that answer that it stops.
                        let after = yes(&tool, nth, Some((key, last + 1))).await;
                        let Some(Ok((asked, ends))) = after else {
                            continue;
                        };
                        // As without it, unless a request after this one is held by it.
                        let expect = match left(&tool, &asked) < all_left {
                            true => Status::Failed,
                            false => status,
                        };
                        other.extend((ends != expect).then(|| format!("{is}, after it: {ends:?}")));
                        tried[1] += 1;
                        held.extend((left(&tool, &asked) <= sent).then_some(is));
                    }
                    from = until + 1;
                }
                let several = (all_left > 1).then(|| (format!("{tool} {nth}"), all_left, status));
                let not_done = (status != Status::Done).then(|| (format!("{tool} {nth}"), status));
                (tried, went, empty, None, several, held, not_done, other)
            });
        }
    }
    let (mut tried, mut went, mut empty, mut out) = ([0, 0], Vec::new(), Vec::new(), Vec::new());
    let (mut several, mut held, mut not_done) = (Vec::new(), Vec::new(), Vec::new());
    let mut other = Vec::new();
    while let Some(one) = tries.join_next().await {
        let (many, these, nothing, left_out, more, stopped, unfinished, ends) = one.unwrap();
        other.extend(ends);
        not_done.extend(unfinished);
        held.extend(stopped);
        several.extend(more);
        tried = [tried[0] + many[0], tried[1] + many[1]];
        went.extend(these);
        empty.extend(nothing);
        out.extend(left_out);
    }
    // Exactly these: one that decides nothing any more has to go from the list as well.
    for (found, listed, what) in [
        (
            went,
            all_of(DECIDES_NOTHING),
            "it went although this was another",
        ),
        (empty, all_of(IS_EMPTY), "there is nothing in it to change"),
        (
            out,
            LEFT_OUT.iter().map(|one| (*one).to_owned()).collect(),
            "it was left out",
        ),
    ] {
        let new: Vec<_> = found.iter().filter(|one| !listed.contains(one)).collect();
        let old: Vec<_> = listed.iter().filter(|one| !found.contains(one)).collect();
        assert!(
            new.is_empty() && old.is_empty(),
            "{what}: {new:?}, and not any more: {old:?}"
        );
    }
    not_done.sort_by(|a, b| a.0.cmp(&b.0));
    let listed = NOT_DONE
        .iter()
        .map(|(one, ends)| ((*one).to_owned(), *ends));
    assert_eq!(
        not_done,
        listed.collect::<Vec<_>>(),
        "it did not go on to its end"
    );
    several.sort_by(|a, b| a.0.cmp(&b.0));
    let listed = SEVERAL
        .iter()
        .map(|(one, many, ends)| ((*one).to_owned(), *many, *ends));
    assert_eq!(several, listed.collect::<Vec<_>>());
    assert_eq!(
        held,
        Vec::<String>::new(),
        "it was held by what became another after its last read"
    );
    assert_eq!(
        other,
        Vec::<String>::new(),
        "it was held or went, and ended another way than it should"
    );
    assert_eq!(tried, [TRIED, TRIED]);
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
