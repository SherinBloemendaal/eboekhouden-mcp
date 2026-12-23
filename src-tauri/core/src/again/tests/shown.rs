//! A yes counts only for what was shown: a question in parts, a version that could not be made, and what one outcome
//! that is not known says about the next change.

use super::*;
use crate::question::{LENGTH, PARTS};

/// A mail whose text takes three questions, with something that matters in the last of them.
fn long_mail() -> Value {
    let text = "Beste klant, dit is de tekst van de mail. ".repeat(110);
    json!({"id": 12, "onderwerp": "Uw factuur", "bericht": format!("<p>{text}Betaal op NL91 ABNA 0417 1643 00.</p>")})
}

/// Only the yes to the last part, after a yes to each before it, is the yes.
#[tokio::test]
async fn a_long_question_goes_in_parts_and_all_of_them_need_a_yes() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let early = Arc::new(Mutex::new(false));
    let said = talk
        .answered(
            "factuur_mailen",
            long_mail(),
            |_| "accept",
            || *early.lock().unwrap() |= !fake.sent().is_empty(),
        )
        .await;
    assert!(!said.error, "{}", said.text);
    let of = said.questions.len();
    assert!((3..=PARTS).contains(&of), "{of}");
    for (at, question) in said.questions.iter().enumerate() {
        assert!(question.starts_with(&format!("DEEL {} VAN {of}.", at + 1)));
        assert!(question.chars().count() <= LENGTH);
    }
    let shown: usize = said
        .questions
        .iter()
        .map(|q| q.matches("dit is de tekst van").count())
        .sum();
    assert!(shown >= 109, "{shown}");
    assert!(said.questions[of - 1].contains("NL91 ABNA 0417 1643 00"));
    assert!(!*early.lock().unwrap(), "nothing goes before the last yes");
    assert_eq!(fake.sent().len(), 1);

    // A no at any of them is a no for all of it. Without an answer to one of them there is no yes at all, whatever was said
    // to the ones before it: it goes on waiting, and its question begins at the first part again.
    for (at, action, status) in [
        (1, "decline", Status::Refused),
        (2, "decline", Status::Refused),
        (of, "decline", Status::Refused),
        (1, "cancel", Status::Waiting),
        (2, "cancel", Status::Waiting),
        (of, "cancel", Status::Waiting),
    ] {
        let fake = Fake::new(Rights::ASK).await.serve(true).await;
        let said = fake
            .talk()
            .await
            .answered(
                "factuur_mailen",
                long_mail(),
                |n| if n == at { action } else { "accept" },
                || {},
            )
            .await;
        assert_eq!(said.questions.len(), at, "nothing is asked after it");
        let record = fake.state.approvals.history(None).remove(0);
        assert_eq!(record.status, status, "{action} at {at}");
        assert!(fake.sent().is_empty(), "{action} at {at}");
    }
}

/// The invoice becomes another one while the parts are answered. The yes to the last part is for the version of the first
/// part, so it sends nothing, and the new version waits for a yes of its own.
#[tokio::test]
async fn a_version_that_comes_between_the_parts_is_not_what_the_yes_is_for() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let asked = Arc::new(Mutex::new(0));
    let said = talk
        .answered(
            "factuur_mailen",
            long_mail(),
            |_| "accept",
            || {
                let mut asked = asked.lock().unwrap();
                *asked += 1;
                if *asked == 2 {
                    let shown = fake.state.approvals.list().remove(0);
                    let stopped = crate::approvals::Stopped {
                        why: crate::approvals::Why::Changed,
                        at: 1,
                        mutation: None,
                        differs: Vec::new(),
                        seen: false,
                    };
                    let look = crate::approvals::Turn::Look(shown.revision);
                    fake.state.approvals.blocked(shown.id, look, stopped);
                }
            },
        )
        .await;
    assert!(said.questions.len() >= 3);
    assert!(said.questions.iter().all(|q| q.contains("versie 1")));
    assert_eq!(said.json()["status"], "wacht", "{}", said.text);
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    assert_eq!(fake.state.approvals.list()[0].revision, 2);
}

/// What five questions cannot show is not asked, and so not done.
#[tokio::test]
async fn what_five_questions_cannot_show_is_refused() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let mut mail = long_mail();
    mail["bericht"] = json!("Beste klant, dit is de tekst. ".repeat(500));
    let said = fake
        .talk()
        .await
        .asked("factuur_mailen", mail, "accept", || {})
        .await;
    assert!(said.questions.is_empty());
    assert!(
        said.error && said.text.contains("in kleinere delen"),
        "{}",
        said.text
    );
    assert!(fake.sent().is_empty());
    assert_eq!(
        fake.state.approvals.history(None)[0].status,
        Status::Refused
    );
}

/// Every tool that puts the HTML of a message before the owner refuses one that is too much, and proposes nothing: also
/// when the text comes from a template, and in a mail of many.
#[tokio::test]
async fn too_much_html_is_refused_by_every_tool_that_reads_it() {
    let large = |bytes: usize| format!("<p>{}</p>", "a".repeat(bytes - 7));
    let over = large(crate::mail_text::LIMIT + 1);
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    for (key, value) in [
        (
            "GET offerte/7",
            json!({"id": 7, "nummer": "OF-00007", "relatieId": 3, "totaalIncl": 121.0}),
        ),
        (
            "GET offerteregel/getbyofferteid/7",
            json!([{"id": 71, "prijs": 100.0}]),
        ),
        (
            "GET emailsjabloonab/forfactuur",
            json!([{"id": 5, "naam": "Standaard"}]),
        ),
        (
            "GET factuur/maildata/5/12",
            json!({"subject": "Uw factuur", "body": over, "ccEmail": "", "bccEmail": "", "vanNaam": "Lisa", "vanEmail": "lisa@studionoord.example"}),
        ),
        (
            "GET factuur/maildata/5/13",
            json!({"subject": "Uw factuur", "body": over, "ccEmail": "", "bccEmail": "", "vanNaam": "Lisa", "vanEmail": "lisa@studionoord.example"}),
        ),
        (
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
                json!([["F001", 3, "Houthandel De Eik", 121.0, 100.0, "01-10-2026"]]),
            ),
        ),
        (
            "GET aanmaansjabloon/soort/E",
            json!([{"id": 5, "naam": "Eerste", "soort": "E"}]),
        ),
        (
            "GET aanmaansjabloon/5",
            json!({"id": 5, "naam": "Eerste", "soort": "E", "onderwerp": "Herinnering", "tekstEmail": over}),
        ),
        (
            "GET EmailSjabloonAb/5",
            json!({"id": 5, "naam": "Standaard", "subject": "Uw factuur", "body": "<p>dag</p>", "vanNaam": "Lisa", "vanEmail": "lisa@studionoord.example", "cc": "", "bcc": "", "useFactuur": true, "useOfferte": false}),
        ),
        (
            "GET voortgangsoort/selectlist",
            json!([{"id": 1, "caption": "Gebeld"}]),
        ),
    ] {
        fake.answer(key, value);
    }
    fake.answer("GET user/selectlist", json!([{"id": 5, "caption": "Lisa"}]));
    fake.answer("GET offertevoortgang/getordefault/21", json!({"id": 21, "offerteId": 7, "onderwerp": "Gebeld", "voortgangsoortId": 1, "body": "<p>oud</p>"}));
    fake.answer("GET offerteagenda/getordefault/31", json!({"id": 31, "offerteId": 7, "datum": "2026-11-20T09:05:00", "onderwerp": "Nabellen", "gebruikerId": 5, "body": null, "afgehandeld": null}));
    for (key, id) in [("offertevoortgang", 21), ("offerteagenda", 31)] {
        fake.answer(
            &format!("GET {key}/gridtable/7"),
            grid(&["id"], json!([[id]])),
        );
    }
    let talk = fake.talk().await;
    for (tool, arguments) in [
        (
            "offerte_voortgang_wijzigen",
            json!({"id": 21, "offerte_id": 7, "bericht": over}),
        ),
        (
            "offerte_agenda_wijzigen",
            json!({"id": 31, "offerte_id": 7, "bericht": over}),
        ),
        (
            "factuur_mailen",
            json!({"id": 12, "onderwerp": "Uw factuur", "bericht": over}),
        ),
        ("factuur_mailen", json!({"id": 12, "sjabloon_id": 5})),
        (
            "facturen_mailen",
            json!({"ids": [12, 13], "onderwerp": "Uw factuur", "bericht": over}),
        ),
        (
            "facturen_mailen",
            json!({"ids": [12, 13], "sjabloon_id": 5}),
        ),
        (
            "offerte_mailen",
            json!({"id": 7, "onderwerp": "Offerte", "bericht": over}),
        ),
        (
            "aanmaning_versturen",
            json!({"posten": [{"factuur": "F001", "relatie_id": 3}]}),
        ),
        (
            "emailsjabloon_toevoegen",
            json!({"naam": "Nieuw", "onderwerp": "x", "bericht": over, "van_naam": "Lisa", "van_email": "lisa@studionoord.example"}),
        ),
        ("emailsjabloon_wijzigen", json!({"id": 5, "bericht": over})),
        (
            "sjabloon_toevoegen",
            json!({"soort": "aanmaan", "naam": "Nieuw", "onderwerp": "x", "bericht": over}),
        ),
        (
            "sjabloon_wijzigen",
            json!({"soort": "aanmaan", "id": 5, "bericht": over}),
        ),
        (
            "offerte_voortgang_toevoegen",
            json!({"offerte_id": 7, "soort_id": 1, "onderwerp": "x", "bericht": over}),
        ),
        (
            "offerte_agenda_toevoegen",
            json!({"offerte_id": 7, "datum": "2026-12-01", "tijd": "09:00", "medewerker_id": 5, "onderwerp": "x", "bericht": over}),
        ),
    ] {
        let said = talk.call(tool, arguments).await;
        assert!(
            said.error && said.text.contains("100001 bytes") && said.text.contains("100 kB"),
            "{tool}: {}",
            said.text
        );
        assert!(fake.state.approvals.list().is_empty(), "{tool}");
    }
    assert!(fake.sent().is_empty());
    // At the limit it is still a mail like any other.
    let at =
        json!({"id": 12, "onderwerp": "Uw factuur", "bericht": large(crate::mail_text::LIMIT)});
    talk.call("factuur_mailen", at).await.id();
}

/// Of what e-Boekhouden does for everything at once there are no smaller parts, and the refusal does not ask for them.
#[tokio::test]
async fn what_has_no_smaller_parts_is_refused_with_what_can_be_done() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let rows: Vec<Value> = (0..90)
        .map(|n| {
            json!([
                n,
                "2026-11-06T00:00:00",
                -2.0,
                "Parkeergarage in Groningen ".repeat(8),
                11
            ])
        })
        .collect();
    fake.answer("GET import/countImport", json!(rows.len()));
    fake.answer("GET import/gridtable", bank_lines(json!(rows)));
    fake.answer("GET importregel/gridtable", grid(&["id"], json!([])));
    let said = fake
        .talk()
        .await
        .asked("importregels_verwerken", json!({}), "accept", || {})
        .await;
    assert!(said.questions.is_empty());
    assert!(
        said.error
            && said.text.contains("venster van de EB MCP-app")
            && !said.text.contains("Vraag het in kleinere delen"),
        "{}",
        said.text
    );
    assert!(fake.sent().is_empty());
}

/// Closing the question of an old version is no answer about the version that came after it.
#[tokio::test]
async fn closing_an_old_question_leaves_the_new_version_waiting() {
    for action in ["cancel", "decline"] {
        let fake = Fake::new(Rights::ASK).await.serve(true).await;
        let said = fake
            .talk()
            .await
            .asked("factuur_mailen", mail(), action, || {
                let shown = fake.state.approvals.list().remove(0);
                let stopped = crate::approvals::Stopped {
                    why: crate::approvals::Why::Changed,
                    at: 1,
                    mutation: None,
                    differs: Vec::new(),
                    seen: false,
                };
                fake.state.approvals.blocked(
                    shown.id,
                    crate::approvals::Turn::Look(shown.revision),
                    stopped,
                );
                assert_eq!(fake.state.approvals.list()[0].revision, 2);
            })
            .await;
        assert!(fake.sent().is_empty());
        if action == "cancel" {
            assert_eq!(said.json()["status"], "wacht", "{}", said.text);
            assert_eq!(fake.state.approvals.list()[0].revision, 2);
        } else {
            // A no is about the change itself, whatever its version.
            assert!(fake.state.approvals.list().is_empty());
        }
    }
}

/// The total became another one, and when the question is put again the relatie has no address for a moment. The version
/// that says so still names the total: the yes to it mails the invoice as it is by then.
#[tokio::test]
async fn a_version_that_cannot_be_made_keeps_what_was_found_before() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let id = talk
        .asked("factuur_mailen", mail(), "accept", || {
            fake.answer(
                "GET factuur/12",
                json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 98765.0}),
            )
        })
        .await
        .id();
    let second = fake.state.approvals.list().remove(0);
    let total = "98.765,00";
    assert!(second.lines[0].value.contains(total), "{second:?}");
    assert_eq!(
        second.why_it_waits().unwrap(),
        "\"Factuur F00012 mailen naar info@deeik.example\" is niet uitgevoerd: in e-Boekhouden is intussen veranderd: totaal van de factuur (was 121,00, is nu 98.765,00)."
    );
    // The yes was to the first version, which was seen.
    assert!(second.lines[0].value.contains("dan wat je eerder zag"));

    let relatie = fake.answers.lock().unwrap()["GET relatie/3"].clone();
    fake.answer(
        "GET relatie/3",
        json!({"id": 3, "bedrijf": "Houthandel De Eik", "email": ""}),
    );
    let said = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id": id}),
            "accept",
            || fake.answer("GET relatie/3", relatie.clone()),
        )
        .await;
    let question = &said.questions[0];
    assert!(
        question.contains("versie 3")
            && question.contains("geen e-mailadres")
            && question.contains(total),
        "{question}"
    );
    assert!(!said.error, "{}", said.text);
    assert_eq!(fake.sent().len(), 1);
}

/// "What you saw before" is only said when a version was seen: a look at what nobody answered yet compares with what
/// was asked.
#[tokio::test]
async fn it_says_that_you_saw_it_only_when_you_did() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("factuur_mailen", mail()).await.id();
    fake.answer(
        "GET factuur/12",
        json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 98765.0}),
    );
    fake.state.approvals.look(id).unwrap().await.unwrap();
    let now = waits_again(&fake.state, id).await;
    let said = &now.lines[0].value;
    assert!(
        said.contains("anders dan toen het werd gevraagd") && !said.contains("eerder zag"),
        "{said}"
    );
    // The same for a version that cannot be made.
    fake.answer(
        "GET relatie/3",
        json!({"id": 3, "bedrijf": "Houthandel De Eik", "email": ""}),
    );
    fake.state.approvals.look(id).unwrap().await.unwrap();
    let said = waits_again(&fake.state, id).await.lines[0].value.clone();
    assert!(
        said.contains("geen e-mailadres") && !said.contains("eerder zag"),
        "{said}"
    );
}

/// More than a dozen differences are all named, in as many questions as that takes.
#[tokio::test]
async fn every_one_of_many_differences_is_shown() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let lines = |price: f64| {
        json!(
            (1..=30)
                .map(|n| json!({"id": n, "omschrijving": format!("Dienst {n}"), "prijs": price + n as f64}))
                .collect::<Vec<_>>()
        )
    };
    fake.answer("GET factuuritem/griditems", lines(100.0));
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    fake.answer("GET factuuritem/griditems", lines(4000.0));
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    let asked = crate::question::parts(&now, 1).unwrap().concat();
    for n in 1..=30 {
        for price in [4000 + n, 100 + n] {
            let shown = crate::statement::euro(price * 100);
            let plain = price.to_string();
            assert!(
                asked.contains(&shown) || asked.contains(&plain),
                "{price} in {asked}"
            );
        }
    }
}

/// After a bulk mail nobody knows the outcome of, each of its invoices may be mailed: one of them on its own says so,
/// and so does another set with one of them in it.
#[tokio::test]
async fn each_invoice_of_a_bulk_mail_without_an_answer_is_remembered() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    two_invoices(&fake);
    fake.answer(
        "GET factuur/14",
        json!({"id": 14, "nummer": "F00014", "relatieId": 4, "totaal": 121.0}),
    );
    fake.answer(
        "GET factuuritem/griditems 14",
        json!([{"id": 14, "prijs": 100.0}]),
    );
    fake.answer("POST factuur/mail", json!({"__status": 500}));
    let talk = fake.talk().await;
    let id = talk.call("facturen_mailen", bulk()).await.id();
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Unknown);

    let warned = |id: u64| {
        let waits = fake.state.approvals.get(id).unwrap().record.proposal;
        waits
            .lines
            .into_iter()
            .find(|l| l.label == "Let op, al eerder verstuurd")
            .map(|l| l.value)
    };
    let one = talk
        .call(
            "factuur_mailen",
            json!({"id": 13, "onderwerp": "Nogmaals", "bericht": "Anders"}),
        )
        .await
        .id();
    let said = warned(one).expect("the one of them says so");
    assert!(
        said.contains(&format!("factuur F00013 in voorstel {id}")),
        "{said}"
    );
    let set = talk
        .call(
            "facturen_mailen",
            json!({"ids": [14, 12], "onderwerp": "Nogmaals", "bericht": "Anders"}),
        )
        .await
        .id();
    let said = warned(set).expect("the other set says so");
    assert!(
        said.contains("factuur F00012") && !said.contains("F00014"),
        "{said}"
    );
    // One that was not in it has nothing to say.
    let other = talk
        .call(
            "factuur_mailen",
            json!({"id": 14, "onderwerp": "Eerste", "bericht": "Anders"}),
        )
        .await
        .id();
    assert_eq!(warned(other), None);
}

/// The ten seconds hold for every mail of a bulk mail, not only for the first one that leaves.
#[tokio::test]
async fn a_later_mail_of_a_bulk_mail_does_not_leave_long_after_its_invoice_was_read() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    let sent = json!({"errorCount": 0});
    fake.answer("POST factuur/mail", json!({"__wait": true, "then": sent}));
    assert!(fake.state.approvals.decide(id, true, 1));
    while fake.sent().is_empty() {
        tokio::task::yield_now().await;
    }
    // The first one is on its way. From here no request is quick enough.
    fake.state.set_fresh(Duration::ZERO);
    fake.go_on.add_permits(1);
    let record = fake.ended(id).await;
    assert_eq!(record.status, Status::Failed);
    let error = record.error.unwrap();
    assert!(
        error.contains("F00013") && error.contains("Verstuurd: F00012."),
        "{error}"
    );
    assert_eq!(fake.sent().len(), 1);
}

/// What is open is read before the relaties of a reminder, and so once more after the last of them.
#[tokio::test]
async fn an_amount_that_changes_while_the_relaties_are_read_sends_no_reminder() {
    let open = |factuur: &str, open: f64| {
        grid(
            &[
                "mutFactuur",
                "relatieId",
                "bedrijf",
                "sBedrag",
                "teOntvangen",
                "sVervaldatum",
            ],
            json!([[factuur, 7, "Bakkerij Jansen", 121.0, open, "01-10-2026"]]),
        )
    };
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET openpost/gridtable/openpost", open("F001", 100.0));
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
    fake.answer("POST OpenPost/aanmaning", json!({"__status": 500}));
    let reminder = json!({"posten": [{"factuur": "F001", "relatie_id": 7}]});
    let talk = fake.talk().await;
    let id = talk
        .call("aanmaning_versturen", reminder.clone())
        .await
        .id();
    fake.meanwhile(
        "GET relatie/7",
        1,
        "GET openpost/gridtable/openpost",
        open("F001", 10.0),
    );
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(now.stopped.is_some());
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());

    // It goes out without a clear answer: another reminder about the same invoice says so.
    let id = talk
        .call(
            "aanmaning_versturen",
            json!({"posten": [{"factuur": "F001", "relatie_id": 7}], "kopie_naar": "a@b.example"}),
        )
        .await
        .id();
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Unknown);
    let mut other = reminder;
    other["facturen_als_bijlage"] = json!(true);
    let id = talk.call("aanmaning_versturen", other).await.id();
    let waits = fake.state.approvals.get(id).unwrap().record.proposal;
    assert!(
        waits
            .lines
            .iter()
            .any(|l| l.label == "Let op, al eerder verstuurd"
                && l.value.contains("factuur F001 van Bakkerij Jansen")),
        "{:?}",
        waits.lines
    );
}
