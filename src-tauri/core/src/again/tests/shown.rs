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
    for (at, question) in said.raw.iter().enumerate() {
        assert!(question.starts_with(&format!("▸ Deel {} van {of}", at + 1)));
        assert!(question.chars().count() <= LENGTH);
    }
    // The rows of the text after each other, over all the parts: every sentence of it is there.
    let rows = said.raw.iter().flat_map(|q| q.lines());
    let text = rows.filter_map(|row| {
        row.strip_prefix("  | ")
            .or(row.strip_prefix("▸ Bericht: "))
            .or(row.strip_prefix("    «"))
    });
    // Without the addresses, that stand above each part.
    let text: Vec<_> = text.filter(|row| !row.contains('@')).collect();
    let text = text.join(" ").replace(['«', '»'], "");
    let sentence = "Beste klant, dit is de tekst van de mail.";
    assert_eq!(text.matches(sentence).count(), 110, "{text}");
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
                        before: false,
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
                    before: false,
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
        "Niet uitgevoerd: in e-Boekhouden is intussen veranderd: Totaal van de factuur (was 121,00, is nu 98.765,00). Het gaat om: Factuur «F00012» mailen naar «info@deeik.example»"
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
            && question.contains("heeft geen e-mailadres")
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
    let asked = crate::question::parts(&now, Default::default(), 1)
        .unwrap()
        .concat();
    for n in 1..=30 {
        for price in [4000 + n, 100 + n] {
            let shown = crate::statement::euro(price * 100);
            let plain = price.to_string();
            assert!(
                asked.contains(shown.as_str()) || asked.contains(&plain),
                "{price} in {asked}"
            );
        }
    }
}

/// The first mail went out and the second may have. Both warn, on their own or in another series.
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
    fake.from("POST factuur/mail", 2, json!({"__status": 500}));
    let talk = fake.talk().await;
    let id = talk.call("facturen_mailen", bulk()).await.id();
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Unknown);
    assert_eq!(fake.sent().len(), 2);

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
        said.contains(&format!("voorstel {id} (gevraagd op ")) && said.contains("«factuur F00013»"),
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
        said.contains("«factuur F00012»") && !said.contains("F00014"),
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
    let sent = json!({"sendCount": 1, "errorCount": 0});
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
        error.contains("F00013") && error.contains("Verstuurd: «F00012»."),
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
    fake.answer(
        "GET factuur/normaal/gridtable",
        grid(&["id", "nummer"], json!([[21, "F001"]])),
    );
    fake.answer(
        "GET factuur/21",
        json!({"id": 21, "nummer": "F001", "relatieId": 7, "totaal": 121.0}),
    );
    let id = talk.call("aanmaning_versturen", other).await.id();
    let waits = fake.state.approvals.get(id).unwrap().record.proposal;
    assert!(
        waits
            .lines
            .iter()
            .any(|l| l.label == "Let op, al eerder verstuurd"
                && l.value.contains("«Bakkerij Jansen» (factuur «F001»)")),
        "{:?}",
        waits.lines
    );
}

/// Another conversation, or a window, said yes while the question was open here, and the change is on its way. Whatever is answered to the old question,
/// the call hears how the change ends, and never that nothing was changed.
#[tokio::test]
async fn a_change_that_runs_is_not_said_to_be_nothing() {
    for action in ["cancel", "accept"] {
        let fake = Fake::new(Rights::ASK).await.serve(true).await;
        let talk = fake.talk().await;
        fake.answer("POST mutatie", json!({"__wait": true}));
        // The answer to the question is given once the request of the other yes is in.
        let call = fake
            .post(Some(&talk.session), json!({"jsonrpc": "2.0", "id": 77, "method": "tools/call", "params": {"name": "mutatie_toevoegen", "arguments": booking()}}));
        let mut call = call.await;
        let mut text = String::new();
        let question = loop {
            text.push_str(&String::from_utf8_lossy(
                &call.chunk().await.unwrap().unwrap(),
            ));
            let put = messages(&text)
                .into_iter()
                .find(|m| m["method"] == "elicitation/create");
            if let Some(question) = put {
                break question;
            }
        };
        let id = fake.state.approvals.last_id();
        fake.state.approvals.approve_shown(id, 1, now_ms()).unwrap();
        tokio::time::timeout(Duration::from_secs(20), async {
            while fake.sent().is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        // The very same call, in another conversation.
        let same = fake.talk().await.call("mutatie_toevoegen", booking()).await;
        assert!(
            same.error
                && same.text.contains("loopt op dit moment")
                && !same.text.contains("niets gewijzigd"),
            "{}",
            same.text
        );
        fake.post(Some(&talk.session), json!({"jsonrpc": "2.0", "id": question["id"], "result": {"action": action, "content": {}}}))
            .await;
        let answered = |text: &str| {
            messages(text)
                .into_iter()
                .find(|m| m["id"] == 77 && m.get("method").is_none())
        };
        // The answer that a call gives when its question was closed at the very moment of the yes.
        let tools = crate::tools::EbMcp::new(fake.state.clone());
        let answer = serde_json::to_value(tools.waiting_answer(id, None)).unwrap();
        let said = answer["content"][0]["text"].as_str().unwrap().to_owned();
        let value: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(value["status"], "bezig", "{said}");
        let words = value["let_op"].as_str().unwrap();
        assert!(words.contains("voert het nu uit"), "{said}");
        assert!(value["wacht_tot"].is_null());
        assert!(answered(&text).is_none(), "it waits for how that ends");
        fake.go_on.add_permits(1);
        while answered(&text).is_none() {
            text.push_str(&String::from_utf8_lossy(
                &call.chunk().await.unwrap().unwrap(),
            ));
        }
        let said = answered(&text).unwrap()["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(said.contains("3908"), "{action}: {said}");
        assert_eq!(fake.ended(id).await.status, Status::Done);
        assert_eq!(fake.sent().len(), 1, "once");
    }
}

/// Until when a yes counts is one moment, whoever asks for it: half an hour where the word of the client approves, and else as
/// long as the proposal waits.
#[tokio::test]
async fn until_when_it_waits_is_the_same_everywhere() {
    for chat in [true, false] {
        let fake = Fake::new(Rights::ASK).await;
        fake.state.set_headless();
        fake.state.set_chat_approval(chat);
        if !chat {
            fake.state.set_client_approval(ClientApproval::All);
        }
        let fake = fake.serve(false).await;
        let talk = fake.talk().await;
        let said = talk
            .asked("mutatie_toevoegen", booking(), "cancel", || {})
            .await;
        let id = said.id();
        let status = talk
            .call("akkoord_status", json!({"voorstel_id": id}))
            .await
            .json();
        let list = talk.call("akkoord_status", json!({})).await.json();
        let asked = fake.state.approvals.list()[0].asked_at;
        let minutes = if chat { 30 } else { 7 * 24 * 60 };
        let until = chrono::DateTime::parse_from_rfc3339(status["wacht_tot"].as_str().unwrap())
            .unwrap()
            .timestamp_millis() as u64;
        assert_eq!(until / 1000, (asked + minutes * 60_000) / 1000, "{chat}");
        assert_eq!(said.json()["wacht_tot"], status["wacht_tot"]);
        assert_eq!(list["voorstellen"][0]["wacht_tot"], status["wacht_tot"]);
        fake.state
            .approvals
            .withdraw(id, "test".into(), now_ms())
            .unwrap();
        let over = talk
            .call("akkoord_status", json!({"voorstel_id": id}))
            .await
            .json();
        assert!(over["wacht_tot"].is_null());
    }
}

/// A question rests after it was put, twice as long each time, however often a client asks for it in the same
/// conversation, and also when it takes the proposal back and asks anew. The user reads how often it was.
#[tokio::test]
async fn a_question_is_not_put_again_and_again() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.state.approvals.set_rest(Duration::from_secs(60));
    let talk = fake.talk().await;
    let said = talk
        .asked("mutatie_toevoegen", booking(), "cancel", || {})
        .await;
    let id = said.id();
    assert!(!said.questions[0].contains("Gesteld:"));
    let looks = || {
        let asked = fake.asked.lock().unwrap();
        asked
            .iter()
            .filter(|a| *a == "GET import/gridtable")
            .count()
    };
    let before = looks();
    for n in 0..20 {
        // The same call again, and the tool that asks again.
        let said = if n % 2 == 0 {
            talk.asked(
                "akkoord_opnieuw_vragen",
                json!({"voorstel_id": id}),
                "cancel",
                || {},
            )
            .await
        } else {
            talk.asked("mutatie_toevoegen", booking(), "cancel", || {})
                .await
        };
        assert!(said.questions.is_empty(), "{n}");
        assert!(
            said.error
                && said.text.contains("net nog")
                && (said.text.contains("60 seconden") || said.text.contains("59 seconden")),
            "{}",
            said.text
        );
    }
    assert_eq!(
        looks(),
        before,
        "nothing is read for a question that is not put"
    );
    assert_eq!(fake.state.approvals.list()[0].id, id, "it goes on waiting");
    // Taken back and asked anew it is the same question: it waits as a proposal, and nothing is put to the user.
    let gone = talk
        .call("akkoord_intrekken", json!({"voorstel_id": id}))
        .await;
    assert!(!gone.error, "{}", gone.text);
    let said = talk
        .asked("mutatie_toevoegen", booking(), "accept", || {})
        .await;
    assert!(said.questions.is_empty());
    assert!(
        said.json()["let_op"].as_str().unwrap().contains("net nog"),
        "{}",
        said.text
    );
    let id = said.id();
    // Only the user's own answer approves it, though no question was put for this number.
    assert!(fake.state.approvals.by_question(id));
    // Also after a restart where no question would be put: its file says so.
    let quiet = |state: &AppState| state.set_chat_approval(true);
    let other = fake
        .started_as(super::disk::copied(&fake.dir), false, quiet)
        .await;
    assert!(other.state.approvals.by_question(id));
    let again = json!({"voorstel_id": id});
    // Each time twice as long.
    let rest = Duration::from_millis(300);
    fake.state.approvals.set_rest(rest);
    let conversation = talk.session.clone();
    for (times, waited) in [(2, rest), (3, rest * 2)] {
        let since = std::time::Instant::now();
        fake.state
            .approvals
            .question_closed(id, Some(&conversation));
        let said = loop {
            let said = talk
                .asked("akkoord_opnieuw_vragen", again.clone(), "cancel", || {})
                .await;
            if !said.questions.is_empty() {
                break said;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert!(since.elapsed() >= waited, "{times}");
        assert!(
            said.questions[0].contains(&format!("Gesteld: voor de {times}e keer"))
                && !said.questions[0].contains("ander gesprek"),
            "{}",
            said.questions[0]
        );
    }
    // It rests from when it was closed, however long it was open.
    fake.state.approvals.set_rest(Duration::from_millis(100));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let open = || std::thread::sleep(Duration::from_millis(1000));
    let said = talk
        .asked("akkoord_opnieuw_vragen", again.clone(), "cancel", open)
        .await;
    assert_eq!(said.questions.len(), 1, "{}", said.text);
    let said = talk
        .asked("akkoord_opnieuw_vragen", again.clone(), "cancel", || {})
        .await;
    assert!(said.questions.is_empty());
    // How often is still known after a restart; from which conversation is not, and then nothing is said of it.
    let started = fake.killed_and_started_as_server().await;
    let said = started
        .talk()
        .await
        .asked("akkoord_opnieuw_vragen", again, "accept", || {})
        .await;
    assert!(
        said.questions[0].contains("voor de 5e keer")
            && !said.questions[0].contains("ander gesprek"),
        "{}",
        said.questions[0]
    );
    assert!(!said.error, "{}", said.text);
    assert_eq!(fake.sent().len(), 1);
}

/// What another conversation asks makes nobody wait: the user reads that it is another one. And a yes ends the rest, so what a
/// look finds after it is asked at once.
#[tokio::test]
async fn a_question_does_not_wait_for_another_conversation_nor_after_a_yes() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let id = talk
        .asked("factuur_mailen", mail(), "cancel", || {})
        .await
        .id();
    let again = json!({"voorstel_id": id});
    for _ in 0..10 {
        let said = talk
            .asked("akkoord_opnieuw_vragen", again.clone(), "cancel", || {})
            .await;
        assert_eq!(said.questions.len(), 1);
    }
    fake.state.approvals.set_rest(Duration::from_secs(60));
    let said = talk
        .asked("akkoord_opnieuw_vragen", again.clone(), "accept", || {})
        .await;
    assert!(said.questions.is_empty());
    // Nor does the same change under a number of its own.
    let own = fake.talk().await;
    let mut second = mail();
    second["ook_naast_voorstel"] = json!(id);
    let said = own.asked("factuur_mailen", second, "cancel", || {}).await;
    assert_eq!(said.questions.len(), 1, "{}", said.text);
    let other = fake.talk().await;
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 90.0}]),
    );
    let said = other
        .asked("akkoord_opnieuw_vragen", again.clone(), "accept", || {
            // Changed once more while the question is open, so the yes leads to another version.
            fake.answer(
                "GET factuuritem/griditems",
                json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 80.0}]),
            )
        })
        .await;
    assert_eq!(said.questions.len(), 1, "{}", said.text);
    assert!(said.questions[0].contains("uit een ander gesprek"));
    assert!(fake.sent().is_empty());
    for talk in [&talk, &other] {
        let said = talk
            .asked("akkoord_opnieuw_vragen", again.clone(), "cancel", || {})
            .await;
        assert_eq!(said.questions.len(), 1, "the yes ended it: {}", said.text);
    }
}

/// However often it was put, it never rests longer than a minute.
#[tokio::test]
async fn a_question_rests_a_minute_at_most() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let approvals = &fake.state.approvals;
    for times in 1..=40 {
        approvals.set_rest(Duration::ZERO);
        assert_eq!(approvals.put_question(id, Some("a")).unwrap().times, times);
        approvals.set_rest(Duration::from_secs(5));
        let rest = approvals.put_question(id, Some("a")).unwrap_err();
        let whole = Duration::from_secs(
            [5, 10, 20, 40]
                .get(times as usize - 1)
                .copied()
                .unwrap_or(60),
        );
        assert!(
            rest <= whole && rest > whole - Duration::from_secs(2),
            "{times}: {rest:?}"
        );
    }
    // Closed in another conversation it rests there, and not longer here.
    let rest = || approvals.put_question(id, Some("a")).unwrap_err();
    let before = rest();
    let since = std::time::Instant::now();
    while since.elapsed() < Duration::from_millis(50) {
        tokio::task::yield_now().await;
    }
    approvals.question_closed(id, Some("b"));
    assert!(rest() <= before - Duration::from_millis(50));
    // An hour later nobody counts any more.
    let hour = 60 * 60 * 1000;
    approvals.tidy(now_ms() + hour / 2);
    assert!(approvals.put_question(id, Some("a")).is_err());
    approvals.tidy(now_ms() + hour + 1000);
    assert!(approvals.put_question(id, Some("a")).is_ok());
}

/// The question was open while the machine slept, and the yes comes after its time. Nothing goes out, and he hears why. A no counts all the same.
#[tokio::test]
async fn a_yes_that_comes_too_late_goes_nowhere_and_is_told() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    *fake.state.answer_wait.lock().unwrap() = Some(Duration::ZERO);
    let said = talk
        .asked("mutatie_toevoegen", booking(), "accept", || {})
        .await;
    assert!(
        !said.error && said.json()["status"] == "wacht",
        "{}",
        said.text
    );
    let tells = said.json()["let_op"].as_str().unwrap().to_owned();
    assert!(
        tells.contains("de gebruiker zei ja, maar meer dan 5 minuten"),
        "{tells}"
    );
    let id = said.id();
    assert!(fake.sent().is_empty());
    assert_eq!(fake.state.approvals.count(), 1);
    // Asked again in time it is a yes like any other.
    *fake.state.answer_wait.lock().unwrap() = None;
    fake.state.approvals.set_rest(Duration::ZERO);
    let again = json!({"voorstel_id": id});
    let said = talk
        .asked("akkoord_opnieuw_vragen", again, "accept", || {})
        .await;
    assert!(!said.error, "{}", said.text);
    assert_eq!(fake.sent().len(), 1);
    let mut other = booking();
    other["omschrijving"] = json!("Tol");
    other["regels"][0]["bedrag"] = json!(3);
    *fake.state.answer_wait.lock().unwrap() = Some(Duration::ZERO);
    let said = talk
        .asked("mutatie_toevoegen", other, "decline", || {})
        .await;
    assert!(said.error, "{}", said.text);
    assert_eq!(fake.state.approvals.count(), 0);
}

/// Asked once more the words are a row longer, for they say how often. When that does not fit any more the later call asks nothing, and the question that is
/// open stays: it is the only place where a yes can be given.
#[tokio::test]
async fn a_later_call_that_does_not_fit_leaves_the_open_question() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.state.approvals.set_rest(Duration::ZERO);
    let talk = fake.talk().await;
    let again = |fake: &Fake, id: u64| {
        let put = crate::approvals::Put {
            times: 2,
            ..Default::default()
        };
        let proposal = fake.state.approvals.get(id).unwrap().record.proposal;
        crate::question::parts(&proposal, put, now_ms()).is_some()
    };
    // The longest mail that can be asked once, a row at a time.
    let mail = |rows: usize| {
        let text = "<p>Een regel van de brief.</p>".repeat(rows);
        json!({"id": 12, "onderwerp": "Uw factuur", "bericht": text})
    };
    let (mut fits, mut too_long) = (1, 2_000);
    let mut found = None;
    while too_long - fits > 1 {
        let rows = (fits + too_long) / 2;
        let said = talk
            .asked("factuur_mailen", mail(rows), "cancel", || {})
            .await;
        if said.error {
            too_long = rows;
            continue;
        }
        fits = rows;
        let id = said.id();
        if !again(&fake, id) {
            found = Some(rows);
        }
        fake.state.approvals.refuse(id, now_ms());
        if found.is_some() {
            break;
        }
    }
    let rows = found.expect("a mail that is a row too long the second time");
    // Where it was never asked its question is open, and the client goes away.
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.state.approvals.set_rest(Duration::ZERO);
    let gone = fake.talk().await;
    let call = json!({"jsonrpc": "2.0", "id": 500, "method": "tools/call", "params": {"name": "factuur_mailen", "arguments": mail(rows)}});
    let mut open = fake.post(Some(&gone.session), call).await;
    let mut text = String::new();
    while !text.contains("elicitation/create") {
        text.push_str(&String::from_utf8_lossy(
            &open.chunk().await.unwrap().unwrap(),
        ));
    }
    let id = fake.state.approvals.last_id();
    assert!(!again(&fake, id));
    let later = gone
        .call("akkoord_opnieuw_vragen", json!({"voorstel_id": id}))
        .await;
    assert!(
        later.error && later.text.contains("al open"),
        "{}",
        later.text
    );
    assert!(fake.state.approvals.question_is_open(id));
    assert!(!text.contains("notifications/cancelled"));
}
