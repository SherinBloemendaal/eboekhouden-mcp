//! What goes out, and to whom: it stands in the words, and a yes is for that and nothing else. Most of these requests name no more than an id.

use super::*;

/// The stand-in with the answers of an example call (`hostile/tools.json`), and that call.
pub(super) async fn example(tool: &str, nth: usize) -> (Fake, Value) {
    example_with(Rights::ASK, tool, nth).await
}

pub(super) async fn example_with(rights: Rights, tool: &str, nth: usize) -> (Fake, Value) {
    let all: Value = serde_json::from_str(include_str!("../../hostile/tools.json")).unwrap();
    let one = &all[tool][nth];
    let fake = Fake::new(rights).await.serve(false).await;
    for (path, answer) in one["answers"].as_object().unwrap() {
        let key = match path.split_once('?') {
            Some((path, query)) => match query.strip_prefix("factid=") {
                Some(id) => format!("{path} {id}"),
                None => path.to_owned(),
            },
            None => path.clone(),
        };
        fake.answer(&key, answer.clone());
    }
    (fake, one["args"].clone())
}

impl Fake {
    /// Asks with this call, and gives what it says, a label and a value each.
    pub(super) async fn says(&self, tool: &str, call: Value) -> (u64, Vec<(String, String)>) {
        let id = self.talk().await.call(tool, call).await.id();
        let lines = self.state.approvals.get(id).unwrap().record.proposal.lines;
        let said = |line: &crate::approvals::Line| (line.label.to_string(), line.value.to_string());
        (id, lines.iter().map(said).collect())
    }

    pub(super) fn with(&self, key: &str, field: &str, value: Value) {
        let mut answers = self.answers.lock().unwrap();
        answers.get_mut(key).expect(key)[field] = value;
    }
}

pub(super) fn of<'a>(lines: &'a [(String, String)], label: &str) -> Option<&'a str> {
    let line = lines.iter().find(|(is, _)| is == label);
    line.map(|(_, value)| value.as_str())
}

/// After the yes this answer is another one: nothing is sent, and what it is now is told.
async fn asked_anew(tool: &str, nth: usize, (key, field, value): (&str, &str, Value), told: &str) {
    let (fake, call) = example(tool, nth).await;
    let (id, _) = fake.says(tool, call).await;
    fake.with(key, field, value);
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    let sent = fake.sent();
    assert!(
        sent.iter().all(|(key, _)| key == "POST auth"),
        "{tool}, {told}: {sent:?}"
    );
    let stopped = format!("{:?}", now.stopped);
    assert!(stopped.contains(told), "{tool}, {told}: {stopped}");
}

/// Its next invoices go to the customer with nobody asked, so whoever changes it hears that, and where they go.
#[tokio::test]
async fn a_subscription_that_mails_itself_says_so() {
    let (fake, call) = example("abonnement_wijzigen", 0).await;
    let (_, plain) = fake.says("abonnement_wijzigen", call).await;
    assert_eq!(of(&plain, "Relatie"), Some("3 «Studio Noord»"));
    for label in ["Let op", "Mailadres van de relatie"] {
        assert_eq!(of(&plain, label), None, "{plain:#?}");
    }

    let to =
        Some("«facturen@studionoord.example» voor facturen, «jan@studionoord.example» algemeen");
    for (tool, nth) in [("abonnement_wijzigen", 4), ("abonnement_toevoegen", 1)] {
        let (fake, call) = example(tool, nth).await;
        let (_, said) = fake.says(tool, call).await;
        assert!(of(&said, "Let op").unwrap().contains("verstuurt zichzelf"));
        assert_eq!(of(&said, "Relatie"), Some("3 «Studio Noord»"));
        assert_eq!(of(&said, "Mailadres van de relatie"), to);
        for (label, value) in [
            ("Van", "«Studio Noord» <«info@studionoord.example»>"),
            ("Cc", "geen"),
            ("Bcc", "«archief@elders.example»"),
            ("Onderwerp", "«Uw factuur [FACTNUMMER]»"),
        ] {
            let label = format!("{label} volgens het e-mailsjabloon");
            assert_eq!(of(&said, &label), Some(value), "{label}");
        }
        let mail = json!("iemand@elders.example");
        for (change, told) in [
            (
                ("GET relatie/3", "emailFactuur", mail),
                "iemand@elders.example",
            ),
            (
                ("GET relatie/3", "contactpersoon", json!("Iemand Anders")),
                "Iemand Anders",
            ),
            (
                ("GET EmailSjabloonAb/5", "body", json!("Iets heel anders")),
                "Iets heel anders",
            ),
        ] {
            asked_anew(tool, nth, change, told).await;
        }
    }

    // On hold, by this change or before it: then it does so later.
    for before in [false, true] {
        let (fake, mut call) = example("abonnement_wijzigen", 4).await;
        match before {
            true => fake.with("GET abonnement/71", "geenFactuur", json!(true)),
            false => call["niet_factureren"] = json!(true),
        }
        let (_, said) = fake.says("abonnement_wijzigen", call).await;
        let warned = of(&said, "Let op").unwrap();
        assert!(warned.contains("tijdelijk niet") && warned.contains("Gaat dat uit"));
    }

    // Turned off with this change: then nothing goes by itself.
    let (fake, mut call) = example("abonnement_wijzigen", 4).await;
    call["automatisch"] = json!(false);
    let (_, off) = fake.says("abonnement_wijzigen", call).await;
    assert_eq!(of(&off, "Let op"), None, "{off:#?}");
}

#[tokio::test]
async fn whose_subscription_it_is_has_to_be_known() {
    // One that is not there.
    let (fake, call) = example("abonnement_toevoegen", 0).await;
    fake.answer("GET relatie/3", json!({"__status": 404}));
    let said = fake.talk().await.call("abonnement_toevoegen", call).await;
    assert!(
        said.error && said.text.contains("Relatie 3 bestaat niet"),
        "{}",
        said.text
    );
    assert!(fake.state.approvals.list().is_empty());
    // One this user may not see: said, and no reason to stop.
    let (fake, call) = example("abonnement_toevoegen", 1).await;
    fake.answer("GET relatie/3", json!({"__status": 403}));
    let (_, said) = fake.says("abonnement_toevoegen", call).await;
    assert_eq!(of(&said, "Relatie"), Some("3"));
    let to = of(&said, "Mailadres van de relatie").unwrap();
    assert!(to.starts_with("onbekend"), "{to}");
    // Neither the relatie nor the template is to be seen, or they are gone: the change goes on, and says what is not known.
    for (status, why) in [(403, "mag"), (404, "er niet meer")] {
        let (fake, call) = example("abonnement_wijzigen", 4).await;
        fake.answer("GET relatie/3", json!({"__status": status}));
        fake.answer("GET EmailSjabloonAb/5", json!({"__status": status}));
        let (_, said) = fake.says("abonnement_wijzigen", call).await;
        for label in [
            "Mailadres van de relatie",
            "Mail volgens het e-mailsjabloon",
        ] {
            let told = of(&said, label).unwrap();
            assert!(told.starts_with("onbekend") && told.contains(why), "{told}");
        }
    }
    // It becomes another one's while it is read.
    let (fake, call) = example("abonnement_wijzigen", 4).await;
    let mut other = fake.answers.lock().unwrap()["GET abonnement/71"].clone();
    other["relatieId"] = json!(4);
    fake.meanwhile("GET relatie/3", 1, "GET abonnement/71", other);
    let said = fake.talk().await.call("abonnement_wijzigen", call).await;
    assert!(
        said.error && said.text.contains("veranderde terwijl"),
        "{}",
        said.text
    );
}

/// The invoices of many subscriptions at once: who gets a copy by the template of each.
#[tokio::test]
async fn many_subscriptions_say_who_gets_a_copy() {
    const MANY: &str = "abonnementen_factureren";
    const TEMPLATES: &str = "GET emailsjabloonab";
    let mail = |said: &[(String, String)]| of(said, "Mail van abonnement 1").unwrap().to_owned();
    let (fake, call) = example(MANY, 0).await;
    let (id, said) = fake.says(MANY, call).await;
    let copy = "kopie naar «archief@elders.example»";
    assert!(mail(&said).contains(copy), "{said:#?}");
    let mut other = fake.answers.lock().unwrap()[TEMPLATES].clone();
    other[0]["bcc"] = json!("iemand@anders.example");
    fake.answer(TEMPLATES, other.clone());
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(format!("{:?}", now.stopped).contains("iemand@anders.example"));
    // A list without those fields, or one that is not to be seen, says nothing of a copy.
    for key in ["cc", "bcc"] {
        other[0].as_object_mut().unwrap().remove(key);
    }
    for list in [other, json!([]), json!({"__status": 403})] {
        let (fake, call) = example(MANY, 0).await;
        fake.answer(TEMPLATES, list);
        let (_, said) = fake.says(MANY, call).await;
        assert!(mail(&said).ends_with("is niet te zien"), "{said:#?}");
    }
}

/// An accountant has many clients, and the judgement goes to one of them.
#[tokio::test]
async fn a_judgement_says_for_whom_it_is() {
    const JUDGE: &str = "controleopdracht_beoordelen";
    const LIST: &str = "GET controleopdracht/accountant/gridtable";
    const WHOSE: &str = "In je lijst van klanten";
    let (fake, call) = example(JUDGE, 0).await;
    let (id, said) = fake.says(JUDGE, call).await;
    let whose = of(&said, WHOSE).unwrap();
    assert!(whose.contains("«Studio Noord B.V.»"), "{whose}");
    fake.answer(
        LIST,
        grid(&["id", "administratie"], json!([[12, "Drukkerij West"]])),
    );
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(format!("{:?}", now.stopped).contains("Drukkerij West"));

    let row = |id: Value| json!([{"id": id, "administratie": "Drukkerij West"}]);
    for (list, known) in [
        (row(json!(12)), true),
        (row(json!("12")), true),
        (row(json!(13)), false),
        (json!({"__status": 403}), false),
        (json!({"rows": 1}), false),
    ] {
        let (fake, call) = example(JUDGE, 0).await;
        fake.answer(LIST, list.clone());
        let (_, said) = fake.says(JUDGE, call).await;
        let whose = of(&said, WHOSE).unwrap();
        let is = if known { "administratie" } else { "onbekend" };
        assert!(whose.starts_with(is), "{list}: {whose}");
        // What is judged is read last.
        let asked = fake.asked.lock().unwrap();
        assert_eq!(asked.last().unwrap(), "GET controleopdracht/12");
    }
}

/// How much it is for, and what for.
#[tokio::test]
async fn what_is_sent_says_its_amount_and_its_lines() {
    let (fake, call) = example("offerte_mailen", 1).await;
    let (_, said) = fake.says("offerte_mailen", call.clone()).await;
    assert_eq!(of(&said, "Totaal incl. btw"), Some("177,50"));
    assert_eq!(
        of(&said, "Regel 2"),
        Some("1 x voor 50,00 per stuk excl. btw: «Drukwerk»")
    );
    // Zero is what its form writes, and says nothing.
    let (fake, _) = example("offerte_mailen", 1).await;
    fake.with("GET offerte/7", "totaalIncl", json!(0));
    let (_, said) = fake.says("offerte_mailen", call).await;
    let total = of(&said, "Totaal incl. btw").unwrap();
    assert!(total.starts_with("onbekend"), "{total}");

    let (fake, call) = example("peppol_versturen", 0).await;
    fake.with("GET factuur/12", "totaal", json!(0));
    let (_, said) = fake.says("peppol_versturen", call).await;
    let total = of(&said, "Totaal incl. btw").unwrap();
    assert!(total.starts_with("onbekend"), "{total}");
    let lines = of(&said, "Regel 1");
    assert_eq!(lines, Some("1 x voor 100,00 per stuk: «Advies»"));

    let (fake, call) = example("facturen_mailen", 0).await;
    let (_, said) = fake.says("facturen_mailen", call).await;
    let lines = of(&said, "Regels van factuur «F00014»");
    assert_eq!(lines, Some("1 x voor 100,00 per stuk: «Advies»"));
}

/// The request has the hours only. How the invoice looks, whether it is booked and where it goes is in the settings.
#[tokio::test]
async fn hours_go_out_by_the_settings_that_were_shown() {
    let (fake, call) = example("uren_factureren", 0).await;
    let (_, said) = fake.says("uren_factureren", call).await;
    let look = of(&said, "Opmaak factuurregel");
    assert_eq!(look, Some("«[PROJECT] [ACTIVITEIT]»"));
    // Another one while the hours were read.
    let (fake, call) = example("uren_factureren", 0).await;
    let mut other = fake.answers.lock().unwrap()["GET factuursetting"].clone();
    other["verwerken"] = json!(false);
    fake.meanwhile("GET project/rel", 1, "GET factuursetting", other);
    let said = fake.talk().await.call("uren_factureren", call).await;
    assert!(
        said.error && said.text.contains("veranderden terwijl"),
        "{}",
        said.text
    );
    let unit = ("GET factuursetting", "uurEenheidId", json!(63));
    asked_anew("uren_factureren", 0, unit, "uurEenheidId").await;
}

/// Every mail made with it goes there as well.
#[tokio::test]
async fn a_mail_template_says_who_gets_a_copy() {
    let (fake, mut call) = example("emailsjabloon_toevoegen", 0).await;
    call["bcc"] = json!("archief@elders.example");
    let (_, said) = fake.says("emailsjabloon_toevoegen", call).await;
    assert_eq!(of(&said, "Cc"), Some("geen"));
    assert_eq!(of(&said, "Bcc"), Some("«archief@elders.example»"));
    // The record of the template that is copied counts. Its layout is in the editor only.
    let kind = ("GET factuursjabloon/9", "taal", json!("EN"));
    asked_anew("sjabloon_toevoegen", 1, kind, "taal").await;
}

/// Booking or changing an invoice that is marked to go out says so.
#[tokio::test]
async fn an_invoice_says_what_is_on_for_it() {
    const ON: &str = "Staat aan op de factuur";
    for tool in ["factuur_verwerken", "factuur_wijzigen"] {
        let (fake, call) = example(tool, 0).await;
        let (_, said) = fake.says(tool, call).await;
        assert_eq!(of(&said, ON), None);
        let (fake, call) = example(tool, 0).await;
        fake.with("GET factuur/12", "emailen", json!(true));
        fake.with("GET factuur/12", "incasso", json!(1));
        fake.with("GET factuur/12", "printen", json!(0));
        let (_, said) = fake.says(tool, call).await;
        assert_eq!(of(&said, ON), Some("e-mailen, incasso"), "{tool}");
    }
}

/// A list that never ends is not gone through for ever.
#[tokio::test]
async fn the_list_of_invoices_is_gone_through_so_far() {
    let (fake, _) = example("factuur_verwerken", 0).await;
    let page: Vec<Value> = (1..=2000).map(|id| json!([id])).collect();
    let mut page = grid(&["id"], json!(page));
    page["rowCount"] = json!(10_000_000);
    fake.answer("GET factuur/normaal/gridtable", page);
    let call = json!({"id": 9_999_999});
    let said = fake.talk().await.call("factuur_verwerken", call).await;
    assert!(said.error && said.text.contains("te lang"), "{}", said.text);
    let asked = fake.asked.lock().unwrap();
    let pages = asked
        .iter()
        .filter(|key| *key == "GET factuur/normaal/gridtable");
    assert_eq!(pages.count(), 20);
}

/// What is taken away, and whose it was. A total that is not there is not nothing.
#[tokio::test]
async fn what_is_taken_away_says_whose_it_is() {
    for (tool, key, total, label) in [
        (
            "factuur_verwijderen",
            "GET factuur/",
            "totaal",
            "Totaal incl. btw",
        ),
        (
            "abonnement_verwijderen",
            "GET abonnement/",
            "totaal",
            "Bedrag incl. btw",
        ),
        (
            "offerte_verwijderen",
            "GET offerte/",
            "totaalIncl",
            "Totaal incl. btw",
        ),
    ] {
        let (fake, call) = example(tool, 0).await;
        let key = format!("{key}{}", call["id"]);
        fake.with(&key, total, json!(0));
        let (_, said) = fake.says(tool, call).await;
        assert!(
            of(&said, "Relatie").unwrap().contains(" «"),
            "{tool}: {said:?}"
        );
        assert!(of(&said, label).unwrap().starts_with("onbekend"), "{tool}");
    }
    let (fake, call) = example("offerte_toevoegen", 0).await;
    let (_, said) = fake.says("offerte_toevoegen", call).await;
    assert!(of(&said, "Relatie").unwrap().contains(" «"));
}
