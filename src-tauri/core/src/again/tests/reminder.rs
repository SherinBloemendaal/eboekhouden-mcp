//! A reminder that takes the invoices along as pdf. The request names only their numbers, and e-Boekhouden makes the pdf while it sends:
//! so each invoice is read, said and part of what a yes is for.

use super::*;

pub(super) const REMINDER: &str = "aanmaning_versturen";
const POSTS: &str = "GET openpost/gridtable/openpost";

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

/// Twelve relaties with a post each, in three groups.
async fn twelve() -> (Fake, Value) {
    let numbers: Vec<String> = (1..=12).map(|n| format!("F{n:03}")).collect();
    let fake = with_reminders(&["F001"]).await;
    let row = |n: usize| {
        json!([
            numbers[n - 1],
            100 + n,
            format!("Klant {n}"),
            121.0,
            121.0,
            "01-10-2026"
        ])
    };
    let mut posts = open_posts(&["F001"]);
    posts["data"] = (1..=12).map(row).collect();
    fake.answer(POSTS, posts);
    for n in 1..=12 {
        let relatie = json!({"id": 100 + n, "bedrijf": format!("Klant {n}"), "email": format!("klant{n}@example.nl")});
        fake.answer(&format!("GET relatie/{}", 100 + n), relatie);
    }
    fake.answer(
        "POST OpenPost/aanmaning",
        json!({"sendEmails": 5, "noEmail": 0}),
    );
    // The last group is of two.
    fake.from(
        "POST OpenPost/aanmaning",
        3,
        json!({"sendEmails": 2, "noEmail": 0}),
    );
    let post = |n: usize| json!({"factuur": numbers[n - 1], "relatie_id": 100 + n});
    (
        fake,
        json!({"posten": (1..=12).map(post).collect::<Vec<_>>()}),
    )
}

fn went_to(fake: &Fake) -> Vec<Vec<u64>> {
    let of = |(_, body): &(String, Value)| -> Vec<u64> {
        let posts = body["OpenPosten"].as_array().unwrap();
        posts
            .iter()
            .map(|post| post["relatieId"].as_u64().unwrap())
            .collect()
    };
    fake.sent().iter().map(of).collect()
}

/// To more than can be read right before one request they go in groups, under one yes, and each group is read once more right before it.
#[tokio::test]
async fn many_go_in_groups_each_read_right_before_it() {
    let (fake, call) = twelve().await;
    let id = fake.talk().await.call(REMINDER, call).await.id();
    let words = format!(
        "{:?}",
        fake.state.approvals.get(id).unwrap().record.proposal.lines
    );
    assert!(words.contains("van hoogstens 5 relaties"), "{words}");
    let so_far = fake.asked.lock().unwrap().len();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Done, "{ended:?}");
    let all: Vec<u64> = (101..=112).collect();
    let groups: Vec<Vec<u64>> = all.chunks(5).map(<[u64]>::to_vec).collect();
    assert_eq!(went_to(&fake), groups);
    let asked = fake.asked.lock().unwrap()[so_far..].to_vec();
    let sent: Vec<usize> = asked
        .iter()
        .enumerate()
        .filter(|(_, one)| *one == "POST OpenPost/aanmaning")
        .map(|(at, _)| at)
        .collect();
    for (nth, at) in sent.iter().enumerate() {
        let from = if nth == 0 {
            at - 2 * groups[0].len() - 1
        } else {
            sent[nth - 1] + 1
        };
        let right_before = &asked[from..*at];
        for id in &groups[nth] {
            assert!(
                right_before.contains(&format!("GET relatie/{id}")),
                "{nth}: {right_before:?}"
            );
        }
        assert!(right_before.contains(&"GET aanmaansjabloon/5".to_owned()));
    }
}

/// An address of the second group is another when the first is on its way: the second does not go, and neither does the third.
#[tokio::test]
async fn a_group_that_changed_stops_it_there() {
    let other = json!({"id": 107, "bedrijf": "Klant 7", "email": "iemand@anders.example"});
    let template = json!({"id": 5, "naam": "Eerste", "onderwerp": "Laatste kans", "tekstEmail": "<p>Beste klant</p>"});
    // The customer paid a part meanwhile.
    let mut posts = twelve().await.0.answers.lock().unwrap()[POSTS].clone();
    posts["data"][6][4] = json!(21.0);
    for (key, value) in [
        ("GET relatie/107", other),
        ("GET aanmaansjabloon/5", template),
        (POSTS, posts),
    ] {
        let (fake, call) = twelve().await;
        let id = fake.talk().await.call(REMINDER, call).await.id();
        fake.meanwhile("POST OpenPost/aanmaning", 1, key, value);
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ended = fake.ended(id).await;
        assert_eq!(went_to(&fake), [[101, 102, 103, 104, 105]], "{key}");
        let why = ended.error.clone().unwrap_or_default() + &ended.note.clone().unwrap_or_default();
        assert!(
            why.contains("Verstuurd voor de facturen: «F001» van «Klant 1»"),
            "{key}: {ended:?}"
        );
        assert!(why.contains("intussen veranderd"), "{key}: {why}");
        assert!(
            why.contains("Niet geprobeerd: «F011» van «Klant 11», «F012» van «Klant 12»"),
            "{key}: {why}"
        );
        assert_ne!(ended.status, Status::Done);
        // It is over: nothing sends the first group once more.
        assert!(!fake.state.approvals.decide(id, true, now_ms()));
    }
}

/// Of a group nobody knows whether it went, so what comes after it stays, and so does the word that it is not known.
#[tokio::test]
async fn a_group_without_a_clear_answer_stops_it_there() {
    for answer in [json!({"__cut": true}), json!({}), json!({"__status": 502})] {
        let (fake, call) = twelve().await;
        let id = fake.talk().await.call(REMINDER, call).await.id();
        fake.meanwhile(
            "POST OpenPost/aanmaning",
            1,
            "POST OpenPost/aanmaning",
            answer.clone(),
        );
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ended = fake.ended(id).await;
        assert_eq!(ended.status, Status::Unknown, "{answer}: {ended:?}");
        assert_eq!(went_to(&fake).len(), 2, "{answer}");
        let why = format!("{ended:?}");
        assert!(
            why.contains("mogelijk verstuurd") && why.contains("«F011»"),
            "{answer}: {why}"
        );
    }
}

/// With the sixty calls of a real minute each group waits until there is room for all it reads, and none is too old when it goes.
#[tokio::test]
async fn many_groups_go_over_more_than_a_minute() {
    let (fake, call) = twelve().await;
    fake.state.client.at_most(crate::ebapi::PER_MINUTE);
    let minute = Duration::from_secs(4);
    fake.state.client.minute_is(minute);
    fake.state.set_fresh(minute / 2);
    let id = fake.talk().await.call(REMINDER, call).await.id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Done, "{ended:?}");
    assert_eq!(went_to(&fake).len(), 3);
}

/// It stopped halfway, and the agent asks the same once more: the words say that a part went and which, for the yes would send that again. The same for
/// what is left of it.
#[tokio::test]
async fn what_went_before_it_stopped_is_told_the_next_time() {
    let (fake, call) = twelve().await;
    let talk = fake.talk().await;
    let id = talk.call(REMINDER, call.clone()).await.id();
    let other = json!({"id": 107, "bedrijf": "Klant 7", "email": "iemand@anders.example"});
    fake.meanwhile("POST OpenPost/aanmaning", 1, "GET relatie/107", other);
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Failed);
    let mut rest = call.clone();
    rest["posten"] = json!(call["posten"].as_array().unwrap()[4..].to_vec());
    for again in [call, rest] {
        let id = talk.call(REMINDER, again).await.id();
        let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
        let told = lines[0].value.to_string();
        assert!(
            told.contains("gingen er al herinneringen uit, en toen stopte het"),
            "{told}"
        );
        assert!(
            told.contains("Verstuurd voor de facturen: F001 van Klant 1, F002 van Klant 2")
                && !told.contains("[U+"),
            "{told}"
        );
        fake.state.approvals.decide(id, false, now_ms());
    }
}

/// Of nobody e-Boekhouden has an address: nothing went, so it does not say that something did. And of a group it leaves some out without a word.
#[tokio::test]
async fn nothing_sent_is_not_sent() {
    for (none, ends) in [
        (5, Status::Failed),
        // It says nothing of the others, so of nobody it is known.
        (3, Status::Unknown),
        (0, Status::Unknown),
    ] {
        let (fake, call) = twelve().await;
        fake.from(
            "POST OpenPost/aanmaning",
            1,
            json!({"sendEmails": 0, "noEmail": none}),
        );
        // The last group has two.
        if none == 5 {
            let last = json!({"sendEmails": 0, "noEmail": 2});
            fake.from("POST OpenPost/aanmaning", 3, last);
        }
        let id = fake.talk().await.call(REMINDER, call).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ended = fake.ended(id).await;
        assert_eq!(ended.status, ends, "{ended:?}");
        assert_eq!(went_to(&fake).len(), if none == 5 { 3 } else { 1 });
        assert!(!fake.state.approvals.get(id).unwrap().some_done, "{none}");
    }
}

/// The right goes while the first group is on its way: each group stands by itself, so the others stay.
#[tokio::test]
async fn a_right_that_goes_stops_the_next_group() {
    let (fake, call) = twelve().await;
    let id = fake.talk().await.call(REMINDER, call).await.id();
    fake.answer(
        "POST OpenPost/aanmaning",
        json!({"__wait": true, "then": {"sendEmails": 5, "noEmail": 0}}),
    );
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    while went_to(&fake).is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let account = fake.state.accounts.list()[0].id;
    let off = Rights {
        send: Level::Off,
        ..Rights::ASK
    };
    fake.state
        .accounts
        .set_rights(account, |_| Ok(off))
        .unwrap();
    fake.go_on.add_permits(3);
    let ended = fake.ended(id).await;
    assert_eq!(went_to(&fake).len(), 1, "{ended:?}");
    let why = ended.error.unwrap();
    assert!(
        why.contains("Niet geprobeerd: «F011» van «Klant 11»")
            && why.contains("wat nog kwam is niet gedaan")
            && !why.contains("Er is niets"),
        "{why}"
    );
}

/// To thirty relaties: more reads than a minute has, so the call takes longer, and does not fail.
#[tokio::test]
async fn a_reminder_to_very_many_can_be_asked() {
    let (fake, _) = twelve().await;
    let row = |n: usize| {
        json!([
            format!("F{n:03}"),
            100 + n,
            format!("Klant {n}"),
            121.0,
            121.0,
            "01-10-2026"
        ])
    };
    let mut posts = fake.answers.lock().unwrap()[POSTS].clone();
    posts["data"] = (1..=30).map(row).collect();
    fake.answer(POSTS, posts);
    for n in 13..=30 {
        fake.answer(
            &format!("GET relatie/{}", 100 + n),
            json!({"id": 100 + n, "bedrijf": format!("Klant {n}"), "email": "klant@example.nl"}),
        );
    }
    fake.state.client.at_most(crate::ebapi::PER_MINUTE);
    fake.state.client.minute_is(Duration::from_secs(1));
    let post = |n: usize| json!({"factuur": format!("F{n:03}"), "relatie_id": 100 + n});
    let call = json!({"posten": (1..=30).map(post).collect::<Vec<_>>()});
    let said = fake.talk().await.call(REMINDER, call).await;
    assert!(!said.error, "{}", said.text);
}

/// The right goes before the first group does: nothing went, so the change is refused with that reason.
#[tokio::test]
async fn a_right_that_goes_before_the_first_group_refuses_it() {
    let (fake, call) = twelve().await;
    let id = fake.talk().await.call(REMINDER, call).await.id();
    // The last thing the look reads, before the groups begin.
    let answer = fake.answers.lock().unwrap()["GET aanmaansjabloon/5"].clone();
    fake.answer(
        "GET aanmaansjabloon/5",
        json!({"__wait": true, "then": answer}),
    );
    fake.state.client.minute_is(Duration::from_secs(2));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let read = || {
        fake.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|one| *one == "GET aanmaansjabloon/5")
            .count()
    };
    while read() < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // From now on the minute is full, so the first group waits for room while the right goes.
    fake.state.client.at_most(1);
    fake.go_on.add_permits(1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let account = fake.state.accounts.list()[0].id;
    let off = Rights {
        send: Level::Off,
        ..Rights::ASK
    };
    fake.state
        .accounts
        .set_rights(account, |_| Ok(off))
        .unwrap();
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Refused, "{ended:?}");
    assert!(went_to(&fake).is_empty());
}

/// What went is what e-Boekhouden said of it, not what EB MCP expects by the addresses it knows. It gives numbers and no names.
#[tokio::test]
async fn what_went_is_what_e_boekhouden_said() {
    let first = "«F001» van «Klant 1», «F002» van «Klant 2», «F003» van «Klant 3», «F004» van «Klant 4», «F005» van «Klant 5»";
    for (sent, none, says) in [
        (5, 0, format!("Verstuurd voor de facturen: {first}.")),
        (
            0,
            5,
            format!("Niet verstuurd: {first}. e-Boekhouden meldt er 5 zonder e-mailadres."),
        ),
        (
            4,
            1,
            format!(
                "Onbekend welke wel en welke niet: {first}. e-Boekhouden meldt 4 verstuurd en 1 zonder"
            ),
        ),
    ] {
        let (fake, call) = twelve().await;
        fake.answer(
            "POST OpenPost/aanmaning",
            json!({"sendEmails": sent, "noEmail": none}),
        );
        let id = fake.talk().await.call(REMINDER, call).await.id();
        let other = json!({"id": 107, "bedrijf": "Klant 7", "email": "iemand@anders.example"});
        fake.meanwhile("POST OpenPost/aanmaning", 1, "GET relatie/107", other);
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let why = fake.ended(id).await.error.unwrap();
        assert!(why.contains(&says), "{sent} {none}: {why}");
        assert_eq!(
            why.contains("Verstuurd voor de facturen: geen"),
            sent == 0,
            "{why}"
        );
        assert_eq!(fake.state.approvals.get(id).unwrap().some_done, sent > 0);
    }
}

/// The right goes while the second group is read, or right before its request: it does not leave, and neither does the second of three mails. What is
/// said does not say that nothing was changed.
#[tokio::test]
async fn a_right_that_goes_holds_every_request() {
    fn off(state: &AppState) {
        let account = state.accounts.list()[0].id;
        let off = Rights {
            send: Level::Off,
            ..Rights::ASK
        };
        state.accounts.set_rights(account, |_| Ok(off)).unwrap();
    }
    for (tool, at_its_turn) in [
        (REMINDER, false),
        (REMINDER, true),
        ("facturen_mailen", false),
        ("facturen_mailen", true),
    ] {
        let (fake, call, last) = match tool {
            REMINDER => {
                let (fake, call) = twelve().await;
                (fake, call, "GET relatie/110")
            }
            _ => {
                let (fake, call) = super::goes_out::example(tool, 0).await;
                fake.answer(
                    "POST factuur/mail",
                    json!({"sendCount": 1, "errorCount": 0}),
                );
                (fake, call, "GET factuur/15")
            }
        };
        let id = fake.talk().await.call(tool, call).await.id();
        let state = Arc::downgrade(&fake.state);
        let turns = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        if at_its_turn {
            *fake.state.at_turn.lock().unwrap() = Some(Box::new(move || {
                // The first request goes, and the right with it.
                if turns.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                    off(&state.upgrade().unwrap());
                }
            }));
        }
        let answer = fake.answers.lock().unwrap()[last].clone();
        let reads = || {
            fake.asked
                .lock()
                .unwrap()
                .iter()
                .filter(|one| *one == last)
                .count()
        };
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        if !at_its_turn {
            while fake.sent().is_empty() {
                tokio::task::yield_now().await;
            }
            // While it is read for the second one. It can be there already: then it is the same as at its turn.
            fake.answer(last, json!({"__wait": true, "then": answer}));
            let so_far = reads();
            for _ in 0..40 {
                if reads() > so_far {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            off(&fake.state);
            fake.go_on.add_permits(9);
        }
        let ended = fake.ended(id).await;
        *fake.state.at_turn.lock().unwrap() = None;
        let why = ended.error.clone().unwrap_or_default();
        assert_eq!(fake.sent().len(), 1, "{tool} {at_its_turn}: {ended:?}");
        assert_eq!(
            ended.status,
            Status::Failed,
            "{tool} {at_its_turn}: {ended:?}"
        );
        assert!(why.contains("wat nog kwam is niet gedaan"), "{tool}: {why}");
        assert!(!why.contains("Er is niets"), "{tool}: {why}");
    }
}

/// The answer to a group falls away: it may have gone, so it does not say beside that that nothing went. Not for the first group, and not after one of
/// which e-Boekhouden said that none went.
#[tokio::test]
async fn an_answer_that_falls_away_is_not_none() {
    for before in [0, 1] {
        let (fake, call) = twelve().await;
        let cut = json!({"__cut": true});
        match before {
            0 => fake.answer("POST OpenPost/aanmaning", cut),
            _ => {
                fake.answer(
                    "POST OpenPost/aanmaning",
                    json!({"sendEmails": 0, "noEmail": 5}),
                );
                fake.meanwhile("POST OpenPost/aanmaning", 1, "POST OpenPost/aanmaning", cut);
            }
        }
        let id = fake.talk().await.call(REMINDER, call).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ended = fake.ended(id).await;
        assert_eq!(went_to(&fake).len(), before + 1);
        assert_eq!(ended.status, Status::Unknown, "{ended:?}");
        let why = format!("{:?} {:?}", ended.error, ended.note);
        assert!(why.contains("mogelijk verstuurd"), "{before}: {why}");
        assert!(
            !why.contains("Verstuurd voor de facturen: geen"),
            "{before}: {why}"
        );
        assert_eq!(why.contains("Niet verstuurd: "), before == 1, "{why}");
    }
}

/// Of a group e-Boekhouden says of each what became of it, and not of which what: the others go on. Numbers that come to neither the relaties nor the invoices
/// say nothing of who got one, and after those no group goes any more.
#[tokio::test]
async fn numbers_that_do_not_come_to_all_stop_the_rest() {
    for (sent, none, goes_on, says) in [
        (5, 0, true, None),
        (4, 1, true, Some("Onbekend welke wel en welke niet")),
        (
            3,
            0,
            false,
            Some(
                "onbekend, mogelijk verstuurd (e-Boekhouden meldt 3 verstuurd en 0 zonder e-mailadres, en het gaat om 5 relaties)",
            ),
        ),
        (7, 0, false, Some("e-Boekhouden meldt 7 verstuurd")),
        (
            2,
            5,
            false,
            Some("e-Boekhouden meldt 2 verstuurd en 5 zonder"),
        ),
    ] {
        let (fake, call) = twelve().await;
        fake.answer(
            "POST OpenPost/aanmaning",
            json!({"sendEmails": sent, "noEmail": none}),
        );
        // The last one is of two relaties, and goes whole.
        fake.meanwhile(
            "POST OpenPost/aanmaning",
            1,
            "POST OpenPost/aanmaning",
            json!({"sendEmails": 5, "noEmail": 0}),
        );
        let id = fake.talk().await.call(REMINDER, call.clone()).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ends = match goes_on {
            true => Status::Done,
            false => Status::Unknown,
        };
        let ended = fake.ended(id).await;
        assert_eq!(ended.status, ends, "{sent} {none}: {ended:?}");
        assert_eq!(went_to(&fake).len(), if goes_on { 3 } else { 1 });
        let detail = fake.state.approvals.get(id).unwrap();
        let result = detail.result.clone().unwrap().to_string();
        let first = "«F001» van «Klant 1», «F002» van «Klant 2»";
        assert_eq!(result.contains(first), says.is_some(), "{result}");
        assert!(says.is_none_or(|says| result.contains(says)), "{result}");
        // And of whom it is known, when there is something to say.
        let known = "Verstuurd voor de facturen: «F006» van «Klant 6»";
        assert_eq!(
            result.contains(known),
            goes_on && says.is_some(),
            "{result}"
        );
        let untried = "Niet geprobeerd: «F006» van «Klant 6»";
        assert_eq!(result.contains(untried), !goes_on, "{result}");
        // Whoever may have got one is told of the next time, and who was not tried is not.
        for (n, told) in [(1, true), (6, goes_on)] {
            let line = first_line(&fake, json!([call["posten"][n - 1]])).await;
            assert_eq!(line.contains("Let op"), told, "{sent} {none} {n}: {line}");
        }
    }
}

/// To five or fewer it goes in one request, and that says as much: all of them, some of them and it is not known which, or none and why.
#[tokio::test]
async fn one_request_says_whom_it_did_not_reach() {
    let first = "«F001» van «Klant 1», «F002» van «Klant 2», «F003» van «Klant 3»";
    for (many, sent, none, says) in [
        (3, 3, 0, None),
        (
            3,
            2,
            0,
            Some(
                "e-Boekhouden meldt 2 verstuurd en 0 zonder e-mailadres, en het gaat om 3 relaties"
                    .to_owned(),
            ),
        ),
        (
            3,
            2,
            1,
            Some(format!("Onbekend welke wel en welke niet: {first}")),
        ),
        (
            3,
            4,
            0,
            Some("e-Boekhouden meldt 4 verstuurd".to_owned()),
        ),
        // Of one relatie with one invoice there is one.
        (1, 1, 0, None),
        (
            1,
            2,
            0,
            Some(
                "e-Boekhouden meldt 2 verstuurd en 0 zonder e-mailadres, en het gaat om 1 relatie met 1 factuur"
                    .to_owned(),
            ),
        ),
        (
            1,
            1,
            1,
            Some("e-Boekhouden meldt 1 verstuurd en 1 zonder e-mailadres".to_owned()),
        ),
    ] {
        let (fake, mut call) = twelve().await;
        call["posten"] = json!(call["posten"].as_array().unwrap()[..many].to_vec());
        fake.answer(
            "POST OpenPost/aanmaning",
            json!({"sendEmails": sent, "noEmail": none}),
        );
        let id = fake.talk().await.call(REMINDER, call).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ended = fake.ended(id).await;
        assert_eq!(went_to(&fake).len(), 1);
        let ends = match sent + none == many as i32 {
            true => Status::Done,
            false => Status::Unknown,
        };
        assert_eq!(ended.status, ends, "{many} {sent} {none}: {ended:?}");
        let note = ended.note.unwrap_or_default();
        match says {
            Some(says) => assert!(
                note.contains(&says) && !note.contains("aanmaning_historie"),
                "{sent} {none}: {note}"
            ),
            None => assert_eq!(note, "", "{many} {sent}"),
        }
    }
    for (none, ends) in [
        (3, Status::Failed),
        (2, Status::Unknown),
        (0, Status::Unknown),
    ] {
        let (fake, mut call) = twelve().await;
        call["posten"] = json!(call["posten"].as_array().unwrap()[..3].to_vec());
        fake.answer(
            "POST OpenPost/aanmaning",
            json!({"sendEmails": 0, "noEmail": none}),
        );
        let id = fake.talk().await.call(REMINDER, call).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ended = fake.ended(id).await;
        assert_eq!(ended.status, ends, "{none}: {ended:?}");
        assert!(!fake.state.approvals.get(id).unwrap().some_done, "{none}");
    }
}

/// It is not known whom it reached, and the agent sends the same again, or a part of it: the words say so first. Where all were told of they say when it went.
#[tokio::test]
async fn what_may_have_gone_is_told_the_next_time() {
    for (sent, unknown) in [(2, true), (3, false), (4, false)] {
        let (fake, mut call) = twelve().await;
        call["posten"] = json!(call["posten"].as_array().unwrap()[..3].to_vec());
        // The third relatie has two invoices.
        let mut posts = fake.answers.lock().unwrap()[POSTS].clone();
        let mut second = posts["data"][2].clone();
        second[0] = json!("F099");
        posts["data"].as_array_mut().unwrap().push(second);
        fake.answer(POSTS, posts);
        let more = json!({"factuur": "F099", "relatie_id": 103});
        call["posten"].as_array_mut().unwrap().push(more);
        fake.answer(
            "POST OpenPost/aanmaning",
            json!({"sendEmails": sent, "noEmail": 0}),
        );
        let talk = fake.talk().await;
        let id = talk.call(REMINDER, call.clone()).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ends = if unknown {
            Status::Unknown
        } else {
            Status::Done
        };
        let ended = fake.ended(id).await;
        assert_eq!(ended.status, ends, "{sent}");
        // As many as there are invoices can be all of them, and it can be another count: that is said.
        let note = ended.note.unwrap_or_default();
        assert_eq!(
            note.contains("3 relaties met 4 facturen")
                && (unknown || note.contains("Onbekend welke")),
            sent != 3,
            "{sent}: {note}"
        );
        let mut part = call.clone();
        part["posten"] = json!([call["posten"][1]]);
        for again in [call, part] {
            let id = talk.call(REMINDER, again).await.id();
            let first = fake
                .state
                .approvals
                .get(id)
                .unwrap()
                .record
                .proposal
                .lines
                .remove(0);
            let says = match unknown {
                true => "Let op, al eerder verstuurd",
                false => "Let op, al gedaan",
            };
            assert_eq!(first.label.as_str(), says, "{sent}: {first:?}");
            assert!(
                first.value.contains("«Klant 2» (factuur «F002»)"),
                "{first:?}"
            );
            // Once, and not in the words for other changes as well.
            assert!(!first.value.contains("een deel hiervan"), "{first:?}");
            fake.state.approvals.decide(id, false, now_ms());
        }
    }
}

/// Of one relatie with three invoices it is known who got something, and not about which of them. So the number has to be of the relatie or of all of its
/// invoices, and with a copy of each mail that can be in it. Else it is not known how it ended, and who asks for a part of it again is told so first.
#[tokio::test]
async fn one_relatie_with_more_invoices() {
    let copy = Some("boekhouder@example.nl");
    for (sent, none, copy, ends, says) in [
        (1, 0, None, Status::Done, false),
        (3, 0, None, Status::Done, false),
        (2, 0, None, Status::Unknown, true),
        (4, 0, None, Status::Unknown, true),
        (6, 0, None, Status::Unknown, true),
        // Of all three something is said, and not of which what.
        (2, 1, None, Status::Done, true),
        (1, 1, None, Status::Unknown, true),
        (1, 0, copy, Status::Done, false),
        (3, 0, copy, Status::Done, false),
        (2, 0, copy, Status::Done, false),
        (6, 0, copy, Status::Done, false),
        (4, 0, copy, Status::Unknown, true),
        (5, 0, copy, Status::Unknown, true),
        (2, 0, Some(" "), Status::Unknown, true),
    ] {
        let numbers = ["F001", "F002", "F003"];
        let fake = with_reminders(&numbers).await;
        fake.answer(
            "POST OpenPost/aanmaning",
            json!({"sendEmails": sent, "noEmail": none}),
        );
        let mut call = reminder(&numbers, false);
        call["kopie_naar"] = json!(copy);
        let of = format!("{sent} {none} {copy:?}");
        let talk = fake.talk().await;
        let id = talk.call(REMINDER, call.clone()).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ended = fake.ended(id).await;
        assert_eq!(went_to(&fake), [[7, 7, 7]], "{of}");
        assert_eq!(ended.status, ends, "{of}: {ended:?}");
        let note = ended.note.unwrap_or_default();
        assert_eq!(
            note.contains("en het gaat om 1 relatie met 3 facturen")
                && (ends == Status::Unknown
                    || note.contains("Onbekend welke wel en welke niet: «F001» van")),
            says,
            "{of}: {note}"
        );
        assert_eq!(note.is_empty(), !says, "{of}: {note}");
        for again in [call, reminder(&["F002"], false)] {
            let id = talk.call(REMINDER, again).await.id();
            let whole = fake.state.approvals.get(id).unwrap();
            let first = &whole.record.proposal.lines[0];
            let label = match ends {
                Status::Unknown => "Let op, al eerder verstuurd",
                _ => "Let op, al gedaan",
            };
            assert_eq!(first.label.as_str(), label, "{of}: {first:?}");
            fake.state.approvals.decide(id, false, now_ms());
        }
    }
}

/// The last group is of one relatie with two invoices, and it goes by the same rule.
#[tokio::test]
async fn the_last_group_is_one_relatie_with_more_invoices() {
    for (sent, copy, ends) in [
        (1, false, Status::Done),
        (2, false, Status::Done),
        (3, false, Status::Unknown),
        (4, false, Status::Unknown),
        (4, true, Status::Done),
        (3, true, Status::Unknown),
    ] {
        let (fake, mut call) = twelve().await;
        let mut posts = fake.answers.lock().unwrap()[POSTS].clone();
        let mut second = posts["data"][5].clone();
        second[0] = json!("F099");
        posts["data"].as_array_mut().unwrap().push(second);
        fake.answer(POSTS, posts);
        let mut asked = call["posten"].as_array().unwrap()[..6].to_vec();
        asked.push(json!({"factuur": "F099", "relatie_id": 106}));
        call["posten"] = json!(asked);
        if copy {
            call["kopie_naar"] = json!("boekhouder@example.nl");
        }
        fake.from(
            "POST OpenPost/aanmaning",
            2,
            json!({"sendEmails": sent, "noEmail": 0}),
        );
        let id = fake.talk().await.call(REMINDER, call).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ended = fake.ended(id).await;
        assert_eq!(went_to(&fake).len(), 2);
        assert_eq!(ended.status, ends, "{sent} {copy}: {ended:?}");
        let note = ended.note.unwrap_or_default();
        assert_eq!(
            note.contains("het gaat om 1 relatie met 2 facturen"),
            ends == Status::Unknown,
            "{sent} {copy}: {note}"
        );
    }
}

/// The copies are counted in it for one relatie alone: of three with a copy, six can be all of them, and also not.
#[tokio::test]
async fn copies_hide_somebody_among_more_relaties() {
    let (fake, mut call) = twelve().await;
    call["posten"] = json!(call["posten"].as_array().unwrap()[..3].to_vec());
    call["kopie_naar"] = json!("boekhouder@example.nl");
    fake.answer(
        "POST OpenPost/aanmaning",
        json!({"sendEmails": 6, "noEmail": 0}),
    );
    let id = fake.talk().await.call(REMINDER, call).await.id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Unknown, "{ended:?}");
    let note = ended.note.unwrap();
    assert!(note.contains("het gaat om 3 relaties"), "{note}");
}

/// That none went is certain, whatever it counts without an address: in the last group as in a request of its own.
#[tokio::test]
async fn a_last_group_of_which_none_went_is_not_unknown() {
    let (fake, mut call) = twelve().await;
    let mut posts = fake.answers.lock().unwrap()[POSTS].clone();
    for number in ["F098", "F099"] {
        let mut another = posts["data"][5].clone();
        another[0] = json!(number);
        posts["data"].as_array_mut().unwrap().push(another);
    }
    fake.answer(POSTS, posts);
    let mut asked = call["posten"].as_array().unwrap()[..6].to_vec();
    for number in ["F098", "F099"] {
        asked.push(json!({"factuur": number, "relatie_id": 106}));
    }
    call["posten"] = json!(asked);
    fake.from(
        "POST OpenPost/aanmaning",
        2,
        json!({"sendEmails": 0, "noEmail": 3}),
    );
    let id = fake.talk().await.call(REMINDER, call).await.id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Done, "{ended:?}");
    let note = ended.note.unwrap();
    assert!(
        note.contains("Niet verstuurd: «F006» van «Klant 6»") && !note.contains("Onbekend"),
        "{note}"
    );
}

/// The first line of a new proposal for reminders, that is refused again.
async fn first_line(fake: &Fake, posten: Value) -> String {
    let talk = fake.talk().await;
    let id = talk.call(REMINDER, json!({"posten": posten})).await.id();
    let line = fake.state.approvals.get(id).unwrap().record.proposal.lines[0].clone();
    fake.state.approvals.decide(id, false, now_ms());
    format!("{}: {}", line.label, line.value)
}

/// Whoever got a reminder in the last week, or perhaps, is named before the next one, however the first ended. Who surely got none is not.
#[tokio::test]
async fn who_got_one_this_week_is_told_first() {
    let (fake, mut call) = twelve().await;
    // The first relatie has another invoice open.
    let mut posts = fake.answers.lock().unwrap()[POSTS].clone();
    let mut other = posts["data"][0].clone();
    other[0] = json!("F090");
    posts["data"].as_array_mut().unwrap().push(other);
    fake.answer(POSTS, posts);
    let of = |n: usize| json!({"factuur": format!("F{n:03}"), "relatie_id": 100 + n});
    let other = json!({"factuur": "F090", "relatie_id": 101});
    call["posten"] = json!((1..=6).map(of).collect::<Vec<_>>());
    // Five went, and the sixth has no address.
    fake.from(
        "POST OpenPost/aanmaning",
        2,
        json!({"sendEmails": 0, "noEmail": 1}),
    );
    // One that was asked before that, and waits.
    let waits = fake
        .talk()
        .await
        .call(REMINDER, json!({"posten": [of(2), of(7)]}))
        .await
        .id();
    let id = fake.talk().await.call(REMINDER, call.clone()).await.id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Done);
    assert!(ended.note.unwrap().contains("Niet verstuurd: «F006» van"));

    let proposal = fake.state.approvals.get(waits).unwrap().record.proposal;
    assert_eq!(
        proposal.revision, 2,
        "a yes to it without that counts no more"
    );
    let line = proposal.lines[0].value.to_string();
    assert!(
        line.contains("«Klant 2» (factuur «F002»)") && !line.contains("Klant 7"),
        "{line}"
    );
    // Nor does a yes that was given to the one before it.
    let old = fake.state.approvals.approve_shown(waits, 1, now_ms());
    assert_eq!(old, Err(NotApproved::Changed(2)));
    fake.state.approvals.decide(waits, false, now_ms());

    // All of it.
    let line = first_line(&fake, call["posten"].clone()).await;
    let went = format!(" ging er al een herinnering uit. Dat was voorstel {id}, voor «");
    assert!(
        line.starts_with("Let op, al gedaan: op ") && line.contains(&went),
        "{line}"
    );
    assert!(line.ends_with("Na akkoord gaat er nog een uit"), "{line}");
    for n in 1..=5 {
        assert!(
            line.contains(&format!("«Klant {n}» (factuur «F{n:03}»)")),
            "{line}"
        );
    }
    assert!(!line.contains("«Klant 6»"), "it got none: {line}");
    assert!(line.contains("Zo eindigde het: ") && line.contains("Niet verstuurd: F006"));
    // A part of it, and beside another relatie.
    for posten in [json!([of(3)]), json!([of(3), of(8)])] {
        let line = first_line(&fake, posten).await;
        assert!(line.contains(", voor «Klant 3» (factuur «F003»)"), "{line}");
        assert!(!line.contains("Klant 8"), "{line}");
    }
    // Another invoice of the first relatie.
    let line = first_line(&fake, json!([other, of(8)])).await;
    assert!(line.contains("«Klant 1» (factuur «F001»)"), "{line}");
    assert!(!line.contains("Klant 8"), "{line}");
    // And of both that one is named once, by the invoice that went.
    let line = first_line(&fake, json!([other, of(1)])).await;
    assert!(line.contains("«Klant 1» (factuur «F001»)"), "{line}");
    assert_eq!(line.matches("«Klant 1»").count(), 1, "{line}");
    // Who surely got none, and who was not in it.
    for posten in [json!([of(6)]), json!([of(8)])] {
        let line = first_line(&fake, posten).await;
        assert!(!line.contains("Let op"), "{line}");
    }
    // After a week it is no news.
    const DAY: u64 = 24 * 60 * 60 * 1000;
    fake.state.approvals.ended_before_for_test(id, 6 * DAY);
    let line = first_line(&fake, json!([of(3)])).await;
    assert!(line.contains("al een herinnering"), "{line}");
    fake.state.approvals.ended_before_for_test(id, 2 * DAY);
    let line = first_line(&fake, json!([of(3)])).await;
    assert!(!line.contains("Let op"), "{line}");
}

/// The second group stopped: who was in the first is named, and nobody of those that were not tried. Without an answer that group is named as well.
#[tokio::test]
async fn who_was_not_tried_is_not_told() {
    for (answer, second) in [
        (json!({"__status": 403}), false),
        (json!({"sendEmails": 0, "noEmail": 0}), true),
        (json!({"__cut": true}), true),
    ] {
        let (fake, call) = twelve().await;
        fake.from("POST OpenPost/aanmaning", 2, answer);
        let id = fake.talk().await.call(REMINDER, call.clone()).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let ended = fake.ended(id).await;
        assert!(ended.status != Status::Done, "{ended:?}");
        let of = |n: usize| json!([call["posten"][n - 1]]);
        for (n, told) in [(1, true), (5, true), (6, second), (10, second), (11, false)] {
            let line = first_line(&fake, of(n)).await;
            assert_eq!(line.contains("Let op"), told, "{second} {n}: {line}");
        }
    }
}

/// As 0.17.0 wrote it: a reminder known by its invoices alone, in the history and as one that waits.
fn as_of_0_17(known: &mut Value) {
    let concerns = known["concerns"].as_array_mut().unwrap();
    let whole = |one: &Value| one.get("part_of").is_none();
    let relaties: Vec<Value> = concerns.extract_if(.., |one| whole(one)).collect();
    assert!(!relaties.is_empty() && !concerns.is_empty());
    for one in concerns {
        let mut of = relaties
            .iter()
            .filter(|other| other["key"] == one["part_of"]);
        let name = of.next().unwrap()["name"].as_str().unwrap();
        let factuur = one["name"].as_str().unwrap();
        one["name"] = json!(format!("factuur {factuur} van {name}"));
        let one = one.as_object_mut().unwrap();
        one.remove("lately").unwrap();
        one.remove("part_of").unwrap();
    }
}

/// What 0.17.0 left behind counts as well: one that went, for its invoice and for another one of the relatie, and one that waits and hears of the next.
#[tokio::test]
async fn what_an_older_version_sent_is_told_too() {
    let (fake, call) = twelve().await;
    let mut posts = fake.answers.lock().unwrap()[POSTS].clone();
    let mut other = posts["data"][0].clone();
    other[0] = json!("F090");
    posts["data"].as_array_mut().unwrap().push(other);
    fake.answer(POSTS, posts);
    fake.answer(
        "POST OpenPost/aanmaning",
        json!({"sendEmails": 1, "noEmail": 0}),
    );
    let of = |n: usize| json!([call["posten"][n - 1]]);
    let other = json!([{"factuur": "F090", "relatie_id": 101}]);
    let talk = fake.talk().await;
    let went = talk.call(REMINDER, json!({"posten": of(1)})).await.id();
    assert!(fake.state.approvals.decide(went, true, now_ms()));
    fake.ended(went).await;
    let waits = talk.call(REMINDER, json!({"posten": of(2)})).await.id();
    fake.state.approvals.save().unwrap();
    let dir = super::disk::copied(&fake.dir);
    super::folder::changed_history(&dir, |history| {
        for record in history["records"].as_array_mut().unwrap() {
            as_of_0_17(&mut record["known"]);
        }
    });
    super::disk::rewritten(&dir, waits, 1, |kept| {
        as_of_0_17(&mut kept["detail"]["known"]);
    });

    let last = fake.started_from(super::disk::copied(&dir)).await;
    let again = fake.started_from(dir).await;
    for (posten, name) in [
        (of(1), "«Klant 1» (factuur «F001»)"),
        (other, "«Klant 1» (factuur «F001»)"),
    ] {
        let line = first_line(&again, posten).await;
        assert!(line.contains("Let op") && line.contains(name), "{line}");
    }
    // Another one of the second relatie goes, and what waits since then says so in its next version.
    let mut posts = again.answers.lock().unwrap()[POSTS].clone();
    let mut other = posts["data"][1].clone();
    other[0] = json!("F091");
    posts["data"].as_array_mut().unwrap().push(other);
    again.answer(POSTS, posts);
    let another = json!({"posten": [{"factuur": "F091", "relatie_id": 102}]});
    let next = again.talk().await.call(REMINDER, another).await.id();
    assert!(again.state.approvals.decide(next, true, now_ms()));
    again.ended(next).await;
    let one = again.state.approvals.get(waits).unwrap().record.proposal;
    let line = one.lines[0].value.to_string();
    assert!(line.contains("«Klant 2» (factuur «F091»)"), "{line}");
    assert_eq!(one.revision, 2);

    // Or the very invoice that waits, with another one beside it.
    let call = json!({"posten": [call["posten"][1], call["posten"][2]]});
    let next = last.talk().await.call(REMINDER, call).await.id();
    assert!(last.state.approvals.decide(next, true, now_ms()));
    last.ended(next).await;
    let one = last.state.approvals.get(waits).unwrap().record.proposal;
    let line = one.lines[0].value.to_string();
    assert!(line.contains("«Klant 2» (factuur «F002»)"), "{line}");
    assert!(!line.contains("Klant 3"), "{line}");
    assert_eq!(one.revision, 2);
}

/// One that stopped halfway reminded somebody. In a full history it goes no sooner than one that was done, and clearing the history leaves it for the week,
/// without what it was about.
#[tokio::test]
async fn what_went_for_a_part_stays_in_a_full_history() {
    let (fake, call) = twelve().await;
    fake.from("POST OpenPost/aanmaning", 2, json!({"__status": 403}));
    let id = fake.talk().await.call(REMINDER, call.clone()).await.id();
    let approvals = &fake.state.approvals;
    assert!(approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Failed);
    approvals.fill_for_test();
    assert!(approvals.get(id).is_some());
    let of = |n: usize| json!([call["posten"][n - 1]]);
    let names = async |cleared: bool| {
        for (n, told) in [(1, true), (6, false), (11, false)] {
            let line = first_line(&fake, of(n)).await;
            assert_eq!(line.contains("Let op"), told, "{cleared} {n}: {line}");
            assert_eq!(
                line.contains(&format!("«Klant {n}» (factuur «F{n:03}»)")),
                told,
                "{cleared} {n}: {line}"
            );
        }
    };
    names(false).await;
    approvals.clear().unwrap();
    let left = serde_json::to_string(&approvals.get(id).unwrap()).unwrap();
    assert!(!left.contains("Klant") && !left.contains("F001"), "{left}");
    names(true).await;
}

/// To more than five, and it stops before the first group: nothing went, and it waits again for all of them. So it hears of another one that goes to one of
/// them, and a yes to what it was before that counts no more.
#[tokio::test]
async fn one_that_waits_again_is_still_about_everybody() {
    let (fake, call) = twelve().await;
    let state = &fake.state;
    state.open_yeses(&fake.dir, None);
    let approvals = &state.approvals;
    let talk = fake.talk().await;
    let id = talk.call(REMINDER, call.clone()).await.id();
    state.yeses().unwrap().stop().unwrap();
    assert!(approvals.decide(id, true, now_ms()));
    waits_again(state, id).await;
    assert!(fake.sent().is_empty());
    crate::admin::resume(&fake.dir).unwrap();
    let before = approvals.get(id).unwrap().record.proposal.revision;

    fake.answer(
        "POST OpenPost/aanmaning",
        json!({"sendEmails": 1, "noEmail": 0}),
    );
    let one = json!({"posten": [call["posten"][8]]});
    let other = talk.call(REMINDER, one).await.id();
    assert!(approvals.decide(other, true, now_ms()));
    assert_eq!(fake.ended(other).await.status, Status::Done);
    let waits = approvals.get(id).unwrap().record.proposal;
    let told = |lines: &[crate::approvals::Line]| {
        let mut all = lines
            .iter()
            .filter(|line| line.label.as_str() == "Let op, al gedaan");
        all.next().map(|line| line.value.to_string())
    };
    let line = told(&waits.lines).unwrap();
    assert!(line.contains("«Klant 9» (factuur «F009»)"), "{line}");
    assert_eq!(waits.revision, before + 1);
    let old = approvals.approve_shown(id, before, now_ms());
    assert_eq!(old, Err(NotApproved::Changed(before + 1)));
    assert_eq!(went_to(&fake), [[109]]);
}

/// Each yes looks once more right before it goes, also one in a window of EB MCP, that nobody asked a question for: when something went since that it says
/// nothing of, nothing goes, and it waits with that in it. A yes to that version does go.
#[tokio::test]
async fn a_yes_in_a_window_looks_first_as_well() {
    let (fake, call) = twelve().await;
    fake.answer(
        "POST OpenPost/aanmaning",
        json!({"sendEmails": 1, "noEmail": 0}),
    );
    let approvals = &fake.state.approvals;
    let talk = fake.talk().await;
    let one = |posten: &[usize]| {
        let posten: Vec<_> = posten.iter().map(|n| call["posten"][*n].clone()).collect();
        json!({"posten": posten})
    };
    let id = talk.call(REMINDER, one(&[0])).await.id();
    // It does not know any more whom it is about, and only making it anew tells that.
    approvals.about_nothing_for_test(id);
    let other = talk.call(REMINDER, one(&[0, 1])).await.id();
    assert!(approvals.decide(other, true, now_ms()));
    fake.ended(other).await;
    let before = approvals.get(id).unwrap().record.proposal.revision;
    assert_eq!(before, 1, "it heard nothing");

    assert_eq!(approvals.approve_shown(id, before, now_ms()), Ok(()));
    let waits = waits_again(&fake.state, id).await;
    assert_eq!(fake.sent().len(), 1, "only the other one");
    assert_eq!(waits.revision, before + 1);
    let line = waits.lines[0].value.to_string();
    assert!(line.contains("«Klant 1» (factuur «F001»)"), "{line}");
    assert_eq!(approvals.approve_shown(id, before + 1, now_ms()), Ok(()));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 2);
}

/// However much is done after it, a reminder of this week stays, also after a restart. One of before that goes as anything else.
#[tokio::test]
async fn a_reminder_of_this_week_stays_whatever_comes_after() {
    let (fake, call) = twelve().await;
    fake.answer(
        "POST OpenPost/aanmaning",
        json!({"sendEmails": 1, "noEmail": 0}),
    );
    let of = |n: usize| json!([call["posten"][n - 1]]);
    let talk = fake.talk().await;
    let mut went = Vec::new();
    for n in [1, 2] {
        let id = talk.call(REMINDER, json!({"posten": of(n)})).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        fake.ended(id).await;
        went.push(id);
    }
    const WEEK: u64 = 7 * 24 * 60 * 60 * 1000;
    fake.state
        .approvals
        .ended_before_for_test(went[1], WEEK + 60_000);
    // Until it is in the history on the disk it has a file of its own.
    fake.state.approvals.save().unwrap();
    fake.state.approvals.fill_after_for_test();
    fake.state.approvals.save().unwrap();
    let again = fake.killed_and_started().await;
    again.state.approvals.fill_after_for_test();
    for (which, fake) in [("before", &fake), ("after", &again)] {
        let there = went
            .clone()
            .into_iter()
            .map(|id| fake.state.approvals.get(id).is_some());
        assert_eq!(there.collect::<Vec<_>>(), [true, false], "{which}");
        let line = first_line(fake, of(1)).await;
        assert!(line.contains("«Klant 1» (factuur «F001»)"), "{line}");
    }
}

/// The second group got no answer, and the third was not tried. After a restart that is still so, whether the history was written before it or not.
#[tokio::test]
async fn who_was_not_tried_is_not_told_after_a_restart() {
    for saved in [true, false] {
        let (fake, call) = twelve().await;
        fake.from("POST OpenPost/aanmaning", 2, json!({"__cut": true}));
        let id = fake.talk().await.call(REMINDER, call.clone()).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        assert_eq!(fake.ended(id).await.status, Status::Unknown);
        if saved {
            fake.state.approvals.save().unwrap();
        }
        let again = fake.killed_and_started().await;
        assert_eq!(
            again.state.approvals.get(id).unwrap().record.status,
            Status::Unknown
        );
        for (n, told) in [(1, true), (6, true), (11, false), (12, false)] {
            let line = first_line(&again, json!([call["posten"][n - 1]])).await;
            assert_eq!(line.contains("Let op"), told, "{saved} {n}: {line}");
        }
    }
}

/// A reminder that went in 0.17.0 and was cleared there while another change waited: its invoice is all that is known of it.
#[tokio::test]
async fn one_that_an_older_version_cleared_is_known_by_its_invoice() {
    let (fake, call) = twelve().await;
    fake.answer(
        "POST OpenPost/aanmaning",
        json!({"sendEmails": 1, "noEmail": 0}),
    );
    let of = |n: usize| json!([call["posten"][n - 1]]);
    let talk = fake.talk().await;
    talk.call(REMINDER, json!({"posten": of(5)})).await.id();
    let went = talk.call(REMINDER, json!({"posten": of(1)})).await.id();
    assert!(fake.state.approvals.decide(went, true, now_ms()));
    fake.ended(went).await;
    fake.state.approvals.clear().unwrap();
    let dir = super::disk::copied(&fake.dir);
    super::folder::changed_history(&dir, |history| {
        let mut all = history["records"].as_array_mut().unwrap().iter_mut();
        let record = all.find(|one| one["id"] == went).unwrap();
        assert_eq!(record["body"], Value::Null);
        as_of_0_17(&mut record["known"]);
        for one in record["known"]["concerns"].as_array_mut().unwrap() {
            one["name"] = json!("");
        }
    });
    let again = fake.started_from(dir).await;
    // Nor does it go from a full history before its week is over.
    again.state.approvals.fill_after_for_test();
    let line = first_line(&again, of(1)).await;
    assert!(line.contains("«Klant 1» (factuur «F001»)"), "{line}");
    // Whose invoice it was nobody can tell any more, so another relatie is told that as well: one warning too many, and never one too few.
    let line = first_line(&again, of(2)).await;
    assert!(
        line.contains("is hier niet meer bekend aan wie") && !line.contains("«Klant"),
        "{line}"
    );
}

/// A long request is kept with its first posts alone. Whoever stands after those in one of 0.17.0 got a reminder as well, for that invoice and for another one.
#[tokio::test]
async fn a_request_that_was_cut_short_hides_nobody() {
    let (fake, call) = twelve().await;
    let mut posts = fake.answers.lock().unwrap()[POSTS].clone();
    let mut other = posts["data"][8].clone();
    other[0] = json!("F099");
    posts["data"].as_array_mut().unwrap().push(other);
    fake.answer(POSTS, posts);
    let went = fake.talk().await.call(REMINDER, call.clone()).await.id();
    assert!(fake.state.approvals.decide(went, true, now_ms()));
    assert_eq!(fake.ended(went).await.status, Status::Done);
    fake.state.approvals.save().unwrap();
    let dir = super::disk::copied(&fake.dir);
    super::folder::changed_history(&dir, |history| {
        let record = &mut history["records"][0];
        as_of_0_17(&mut record["known"]);
        let posts = record["body"]["OpenPosten"].as_array_mut().unwrap();
        posts.truncate(2);
        posts.push(json!("… nog 10 items"));
    });
    let again = fake.started_from(dir).await;
    let of = |n: usize| call["posten"][n - 1].clone();
    let other = json!({"factuur": "F099", "relatie_id": 109});
    for (post, name) in [
        (of(1), "«Klant 1» (factuur «F001»)"),
        (of(9), "«Klant 9» (factuur «F009»)"),
        (of(12), "«Klant 12» (factuur «F012»)"),
        (other, "«Klant 9» (factuur «F009»)"),
    ] {
        let line = first_line(&again, json!([post])).await;
        assert!(line.contains("Let op") && line.contains(name), "{line}");
    }
    let line = first_line(&again, call["posten"].clone()).await;
    assert_eq!(line.matches("(factuur ").count(), 12, "each once: {line}");
}

/// Whose an old reminder was is known by the number of the relatie, that is in the key of its invoice. So another name of that relatie hides nothing, and somebody
/// else with the name it had hears nothing. Once the history was cleared nothing says it any more, and then everybody hears that.
#[tokio::test]
async fn an_old_reminder_is_known_by_the_number_of_the_relatie() {
    let (fake, call) = twelve().await;
    let mut posts = fake.answers.lock().unwrap()[POSTS].clone();
    let mut other = posts["data"][8].clone();
    (other[0], other[2]) = (json!("F099"), json!("Nieuwe naam"));
    // Of another relatie that is called as the ninth was.
    let mut namesake = posts["data"][8].clone();
    (namesake[0], namesake[1]) = (json!("F098"), json!(180));
    let all = posts["data"].as_array_mut().unwrap();
    all[8][2] = json!("Klant van 9");
    let went = fake.talk().await.call(REMINDER, call.clone()).await.id();
    assert!(fake.state.approvals.decide(went, true, now_ms()));
    assert_eq!(fake.ended(went).await.status, Status::Done);
    all.extend([other, namesake]);
    fake.answer(POSTS, posts);
    fake.answer(
        "GET relatie/180",
        json!({"id": 180, "bedrijf": "Klant 9", "email": "x@example.nl"}),
    );
    fake.state.approvals.save().unwrap();
    let dir = super::disk::copied(&fake.dir);
    super::folder::changed_history(&dir, |history| {
        let record = &mut history["records"][0];
        as_of_0_17(&mut record["known"]);
        // The word that stands between the invoice and the name can be in the name as well.
        for one in record["known"]["concerns"].as_array_mut().unwrap() {
            if one["name"] == "factuur F009 van Klant 9" {
                one["name"] = json!("factuur F009 van Klant van 9");
            }
        }
        let posts = record["body"]["OpenPosten"].as_array_mut().unwrap();
        posts.truncate(2);
    });
    let again = fake.started_from(dir).await;
    let renamed = json!([{"factuur": "F099", "relatie_id": 109}]);
    let line = first_line(&again, renamed.clone()).await;
    assert!(line.contains("«Nieuwe naam» (factuur «F009»)"), "{line}");
    let namesake = json!([{"factuur": "F098", "relatie_id": 180}]);
    let line = first_line(&again, namesake.clone()).await;
    assert!(!line.contains("Let op"), "{line}");
    again.state.approvals.clear().unwrap();
    for one in [renamed, namesake] {
        let line = first_line(&again, one).await;
        assert!(line.contains("is hier niet meer bekend aan wie"), "{line}");
    }
    // The first two are in the request, so of those it stays known. Beside one of them it is said of the others as well.
    let line = first_line(&again, json!([call["posten"][0]])).await;
    assert!(
        line.contains("«Klant 1»") && line.contains("is hier niet meer bekend aan wie"),
        "{line}"
    );
    // Nor is the number of a relatie left behind: that it is one, and no more which.
    again.state.approvals.save().unwrap();
    let kept: Value = serde_json::from_str(&super::folder::history_text(&again.dir)).unwrap();
    let concerns = |one: &Value| one["known"]["concerns"].as_array().cloned();
    let went = |one: &&Value| one["id"] == went;
    let mut kept = kept["records"].as_array().unwrap().iter().filter(went);
    let kept = kept.next().and_then(concerns).unwrap();
    let of: Vec<&Value> = kept.iter().filter_map(|one| one.get("relatie")).collect();
    assert_eq!(of.len(), 2, "{kept:?}");
    assert!(of.iter().all(|relatie| relatie[1] == 0), "{of:?}");
}

/// The same of one that waits: its own request is whole, whatever its record has.
#[tokio::test]
async fn one_that_waits_with_a_request_cut_short_hears_of_everybody() {
    let (fake, call) = twelve().await;
    let waits = fake.talk().await.call(REMINDER, call.clone()).await.id();
    let dir = super::disk::copied(&fake.dir);
    super::disk::rewritten(&dir, waits, 1, |kept| {
        as_of_0_17(&mut kept["detail"]["known"]);
        let posts = kept["detail"]["body"]["OpenPosten"].as_array_mut().unwrap();
        posts.truncate(2);
        posts.push(json!("… nog 10 items"));
    });
    let again = fake.started_from(dir).await;
    again.answer(
        "POST OpenPost/aanmaning",
        json!({"sendEmails": 1, "noEmail": 0}),
    );
    let one = json!({"posten": [call["posten"][8]]});
    let next = again.talk().await.call(REMINDER, one).await.id();
    assert!(again.state.approvals.decide(next, true, now_ms()));
    again.ended(next).await;
    let one = again.state.approvals.get(waits).unwrap().record.proposal;
    assert_eq!(one.revision, 2);
    let line = one.lines[0].value.to_string();
    assert!(line.contains("«Klant 9» (factuur «F009»)"), "{line}");
}

/// Counts that do not agree with each other say nothing of who got one: it is not known, and each of them is named the next time. Whoever was not tried is not.
#[tokio::test]
async fn counts_that_do_not_agree_are_not_known() {
    for odd in [
        json!({"sendEmails": 0, "noEmail": 0, "sendCount": 1}),
        json!({"sendEmails": 0, "noEmail": 5, "sendCount": 1}),
        json!({"sendEmails": 0, "noEmail": 5, "SuccessCount": 2}),
        json!({"sendEmails": 0, "noEmail": 5, "successIds": [1]}),
        json!({"sendEmails": 5, "noEmail": 0, "sendCount": 3}),
        json!({"sendEmails": 5, "noEmail": 0, "sendCount": 0}),
        json!({"sendEmails": 5, "noEmail": 0, "errorCount": 2}),
        json!({"sendEmails": 5, "noEmail": 0, "errorMessage": "SMTP"}),
        json!({"sendEmails": 5, "noEmail": "geen"}),
    ] {
        for many in [5, 12] {
            let (fake, mut call) = twelve().await;
            call["posten"] = json!(call["posten"].as_array().unwrap()[..many].to_vec());
            fake.answer("POST OpenPost/aanmaning", odd.clone());
            let id = fake.talk().await.call(REMINDER, call.clone()).await.id();
            assert!(fake.state.approvals.decide(id, true, now_ms()));
            let ended = fake.ended(id).await;
            assert_eq!(ended.status, Status::Unknown, "{many} {odd}: {ended:?}");
            assert_eq!(went_to(&fake).len(), 1, "it goes no further");
            let told = format!("{:?} {:?}", ended.note, ended.error);
            assert!(!told.contains("niet verstuurd"), "{odd}: {told}");
            let of = |n: usize| json!([call["posten"][n - 1]]);
            for (n, told) in [(1, true), (5, true), (6, false), (12, false)] {
                if n <= many {
                    let line = first_line(&fake, of(n)).await;
                    assert_eq!(line.contains("Let op"), told, "{many} {odd} {n}: {line}");
                }
            }
        }
    }
}

/// The same of a mail with an invoice, one and several: what it says of itself decides whether it went, did not, or nobody knows.
#[tokio::test]
async fn a_mail_whose_answer_does_not_agree_is_not_known() {
    for (said, ends) in [
        (json!({"sendCount": 1, "errorCount": 0}), Status::Done),
        (
            json!({"sendCount": 0, "errorCount": 1, "errorMessage": "SMTP"}),
            Status::Failed,
        ),
        (json!({"sendCount": 0, "errorCount": 0}), Status::Unknown),
        (json!(false), Status::Unknown),
        (json!({"errorCount": "1"}), Status::Unknown),
        (json!({"sendCount": 1, "errorCount": 1}), Status::Unknown),
        (json!({"sendCount": 0, "sendEmails": 1}), Status::Unknown),
        (json!({"sendCount": "1", "errorCount": 0}), Status::Unknown),
        (
            json!({"SendCount": 1, "ErrorMessage": "SMTP"}),
            Status::Unknown,
        ),
    ] {
        for bulk_mail in [false, true] {
            let fake = Fake::new(Rights::ASK).await.serve(false).await;
            let (tool, call) = match bulk_mail {
                true => {
                    two_invoices(&fake);
                    ("facturen_mailen", bulk())
                }
                false => ("factuur_mailen", mail()),
            };
            fake.answer("POST factuur/mail", said.clone());
            let id = fake.talk().await.call(tool, call).await.id();
            assert!(fake.state.approvals.decide(id, true, now_ms()));
            assert_eq!(fake.ended(id).await.status, ends, "{tool} {said}");
        }
    }
}
