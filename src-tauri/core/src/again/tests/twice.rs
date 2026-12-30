//! The same thing booked twice: by an equal proposal, or by one that says it in other words.

use super::disk::copied;
use super::*;
use crate::proposals::Folder;

/// An invoice of a relatie that came in.
pub(super) fn invoice(text: &str) -> Value {
    json!({
        "soort": "factuur_ontvangen", "datum": "2026-11-06", "rekening": "1010", "relatie_id": 812,
        "factuur": "2026-0141", "omschrijving": text, "regels": [{"tegenrekening": "4550", "bedrag": 1284.29}]
    })
}

/// What a proposal says of the same thing that was done, or is being done, already.
fn done_already(fake: &Fake, id: u64) -> Option<String> {
    let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    let line = lines.into_iter().find(|l| l.label == "Let op, al gedaan");
    line.map(|line| line.value.to_string())
}

fn revision(fake: &Fake, id: u64) -> u64 {
    fake.state.approvals.open_of(id).unwrap().1
}

/// Two that are equal wait, the second one put up on purpose. Once the second was carried out the first says so, as a new
/// version: a yes to what it said before books nothing.
#[tokio::test]
async fn the_first_of_two_equal_ones_says_that_the_second_was_done() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let mut again = invoice("Hout");
    again["ook_naast_voorstel"] = json!(first);
    let second = talk.call("mutatie_toevoegen", again).await.id();
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(second, 1, now_ms()), Ok(()));
    assert_eq!(fake.ended(second).await.status, Status::Done);
    // At once, and not only when somebody says yes to it.
    assert_eq!(revision(&fake, first), 2);
    assert!(done_already(&fake, first).is_some());

    assert_eq!(
        approvals.approve_shown(first, 1, now_ms()),
        Err(NotApproved::Changed(2)),
        "a yes to what it said before"
    );
    assert!(!approvals.decide(first, true, now_ms()));
    let words = done_already(&fake, first).unwrap();
    assert!(words.contains("mutatie 3908 van 06-11-2026"), "{words}");
    assert!(words.contains(&format!("voorstel {second} ")), "{words}");
    assert_eq!(fake.sent().len(), 1);

    // It warns and does not forbid: who knows it can still say yes.
    assert_eq!(approvals.approve_shown(first, 2, now_ms()), Ok(()));
    assert_eq!(fake.ended(first).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 2);
}

/// The same invoice with another description is another call and another request, and still the same invoice.
#[tokio::test]
async fn an_invoice_in_other_words_is_the_same_invoice() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let second = talk
        .call("mutatie_toevoegen", invoice("Mortel en verf"))
        .await
        .id();
    let approvals = &fake.state.approvals;
    let lines = approvals.get(second).unwrap().record.proposal.lines;
    assert!(
        lines.iter().any(|l| l.label == "Let op, een tweede"
            && l.value.contains(&format!("voorstel {first} "))
            && l.value.contains("factuur 2026-0141")),
        "{lines:?}"
    );
    let lines = approvals.get(first).unwrap().record.proposal.lines;
    assert!(
        !lines.iter().any(|l| l.label.starts_with("Let op")),
        "nothing about it changed: {lines:?}"
    );
    assert_eq!(approvals.approve_shown(second, 1, now_ms()), Ok(()));
    assert_eq!(fake.ended(second).await.status, Status::Done);
    assert_eq!(
        approvals.approve_shown(first, 1, now_ms()),
        Err(NotApproved::Changed(2))
    );
    let words = done_already(&fake, first).unwrap();
    assert!(words.contains("factuur 2026-0141"), "{words}");
    assert!(words.contains("mutatie 3908 van 06-11-2026"), "{words}");
    assert_eq!(fake.sent().len(), 1);

    // A third one, asked after it was booked, says it from the start.
    let third = talk
        .call("mutatie_toevoegen", invoice("Nog eens"))
        .await
        .id();
    assert!(done_already(&fake, third).is_some());
}

/// Two yeses right after each other: the second one comes while the first is on its way, and books nothing.
#[tokio::test]
async fn two_yeses_after_each_other_book_one() {
    for together in [false, true] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let talk = fake.talk().await;
        let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
        let second = talk
            .call("mutatie_toevoegen", invoice("Mortel en verf"))
            .await
            .id();
        fake.answer("POST mutatie", json!({"__wait": true}));
        let approvals = &fake.state.approvals;
        if together {
            let done =
                approvals.decide_all_shown(&[(second, Some(1)), (first, Some(1))], true, now_ms());
            assert_eq!((done.decided, done.gone), (vec![first], vec![second]));
        } else {
            assert_eq!(approvals.approve_shown(second, 1, now_ms()), Ok(()));
            assert_eq!(
                approvals.approve_shown(first, 1, now_ms()),
                Err(NotApproved::Changed(2))
            );
        }
        // The one that goes, and the one that does not.
        let (second, first) = if together {
            (first, second)
        } else {
            (second, first)
        };
        let words = done_already(&fake, first).unwrap();
        assert!(words.contains("op dit moment"), "{words}");
        fake.go_on.add_permits(5);
        assert_eq!(fake.ended(second).await.status, Status::Done);
        // The version that said it was on its way is over as well.
        assert_eq!(
            approvals.approve_shown(first, 2, now_ms()),
            Err(NotApproved::Changed(3))
        );
        assert!(
            done_already(&fake, first)
                .unwrap()
                .contains("mutatie 3908 van 06-11-2026")
        );
        assert_eq!(fake.sent().len(), 1);
    }
}

/// What was on its way came to nothing: the other one does not go on saying it, and can be carried out.
#[tokio::test]
async fn what_failed_was_not_done() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let second = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
    fake.answer("POST mutatie", json!({"__status": 400}));
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(second, 1, now_ms()), Ok(()));
    assert!(approvals.approve_shown(first, 1, now_ms()).is_err());
    assert_eq!(fake.ended(second).await.status, Status::Failed);
    assert_eq!(done_already(&fake, first), None);
    fake.answer("POST mutatie", json!({"mutNr": 3909}));
    let now = revision(&fake, first);
    assert_eq!(approvals.approve_shown(first, now, now_ms()), Ok(()));
    assert_eq!(fake.ended(first).await.status, Status::Done);
}

/// Without a yes for each booking: an invoice of which nobody knows whether it was booked is asked, whatever words the next call has. So is
/// one that was booked.
#[tokio::test]
async fn without_approval_the_same_invoice_is_asked() {
    for (answer, says) in [
        (json!({"__status": 500}), "Let op, al eerder verstuurd"),
        (json!({"mutNr": 3908}), "Let op, al gedaan"),
    ] {
        let fake = Fake::new(Rights::AUTO).await.serve(false).await;
        let talk = fake.talk().await;
        fake.answer("POST mutatie", answer);
        talk.call("mutatie_toevoegen", invoice("Hout")).await;
        assert_eq!(fake.sent().len(), 1);
        let second = talk.call("mutatie_toevoegen", invoice("Mortel")).await;
        let second = second.id();
        let lines = fake
            .state
            .approvals
            .get(second)
            .unwrap()
            .record
            .proposal
            .lines;
        let line = lines.iter().find(|l| l.label == says).unwrap();
        assert!(line.value.contains("factuur 2026-0141"), "{line:?}");
        assert_eq!(fake.sent().len(), 1, "{says}");

        // Another invoice of the same relatie goes as before.
        fake.answer("POST mutatie", json!({"mutNr": 3910}));
        let mut other = invoice("Hout");
        other["factuur"] = json!("2026-0142");
        other["regels"][0]["bedrag"] = json!(50);
        assert!(!talk.call("mutatie_toevoegen", other).await.error);
        assert_eq!(fake.sent().len(), 2, "{says}");
    }
}

/// The same relatie, amount and day under another number can be a real second invoice: it is told, and it goes with a yes.
#[tokio::test]
async fn the_same_amount_on_the_same_day_is_told_and_not_forbidden() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(first, 1, now_ms()), Ok(()));
    fake.ended(first).await;
    let mut other = invoice("Hout");
    other["factuur"] = json!("2026-0142");
    let second = talk.call("mutatie_toevoegen", other).await.id();
    let words = done_already(&fake, second).unwrap();
    assert!(
        words.contains("1.284,29") && words.contains("06-11-2026"),
        "{words}"
    );
    assert_eq!(approvals.approve_shown(second, 1, now_ms()), Ok(()));
    assert_eq!(fake.ended(second).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 2);
}

/// Two bank lines are two payments, also of one amount on one day. One of them booked by hand beside it is told.
#[tokio::test]
async fn two_bank_lines_are_two_things() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    let second = talk
        .call("mutatie_toevoegen", another_booking(&fake))
        .await
        .id();
    let approvals = &fake.state.approvals;
    let done = approvals.decide_all_shown(&[(first, Some(1)), (second, Some(1))], true, now_ms());
    assert_eq!(done.decided, vec![first, second]);
    fake.ended(first).await;
    fake.ended(second).await;
    assert_eq!(fake.sent().len(), 2);
    let mut by_hand = booking();
    by_hand.as_object_mut().unwrap().remove("bankregel_id");
    let third = talk.call("mutatie_toevoegen", by_hand).await.id();
    assert!(done_already(&fake, third).is_some());
}

/// The program stops after the one was booked and before the other one heard it. After the start it says so, as a new version.
#[tokio::test]
async fn it_is_told_after_a_restart_as_well() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let second = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
    let file = format!("proposal-{first}.json");
    let before = std::fs::read(Folder::path(&fake.dir).join(&file)).unwrap();
    assert_eq!(
        fake.state.approvals.approve_shown(second, 1, now_ms()),
        Ok(())
    );
    fake.ended(second).await;
    fake.state.approvals.save().unwrap();

    // As it was told.
    let again = fake.killed_and_started().await;
    assert_eq!(revision(&again, first), 2);
    assert!(done_already(&again, first).is_some());
    // As it was not told yet.
    let dir = copied(&fake.dir);
    std::fs::write(Folder::path(&dir).join(&file), before).unwrap();
    let again = fake.started_from(dir).await;
    assert_eq!(revision(&again, first), 2);
    assert!(
        done_already(&again, first)
            .unwrap()
            .contains("mutatie 3908 van 06-11-2026")
    );
    assert!(
        again
            .state
            .approvals
            .approve_shown(first, 1, now_ms())
            .is_err()
    );
}

/// The question in the client says it, and a yes to a question from before it was booked books nothing and says why.
#[tokio::test]
async fn the_question_in_the_client_says_it() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let first = talk
        .asked("mutatie_toevoegen", invoice("Hout"), "cancel", || {})
        .await
        .id();
    let approvals = &fake.state.approvals;
    let second = talk
        .asked("mutatie_toevoegen", invoice("Mortel"), "accept", || {
            // Meanwhile the first one gets a yes in another conversation.
            assert_eq!(approvals.approve_shown(first, 1, now_ms()), Ok(()));
        })
        .await;
    let told = second.json();
    assert_eq!(told["status"], "wacht", "{told}");
    let why = told["voor_de_gebruiker"].as_str().unwrap();
    assert!(why.contains("factuur 2026-0141"), "{why}");
    assert_eq!(fake.ended(first).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1);

    let again = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id": second.id()}),
            "decline",
            || {},
        )
        .await;
    assert!(
        again.questions[0].contains("Let op, al gedaan")
            && again.questions[0].contains("mutatie 3908 van 06-11-2026"),
        "{:?}",
        again.questions
    );
}

/// Leegmaken keeps no names, and what was booked is still known while something about it waits.
#[tokio::test]
async fn clearing_the_history_does_not_forget_what_was_booked() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let second = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(second, 1, now_ms()), Ok(()));
    fake.ended(second).await;
    approvals.clear().unwrap();
    let kept = serde_json::to_string(&approvals.get(second).unwrap()).unwrap();
    assert!(!kept.contains("2026-0141"), "{kept}");
    let now = revision(&fake, first);
    fake.state.approvals.look(first).unwrap().await.unwrap();
    assert_eq!(revision(&fake, first), now, "nothing new to say");
    assert!(done_already(&fake, first).is_some());
}

/// A booking that was wrong is deleted and made anew: that is no second time, and asks nothing where nothing is asked.
#[tokio::test]
async fn what_was_deleted_again_can_be_booked_anew() {
    let rights = Rights {
        delete: Level::Auto,
        ..Rights::AUTO
    };
    let fake = Fake::new(rights).await.serve(false).await;
    let talk = fake.talk().await;
    assert!(!talk.call("mutatie_toevoegen", invoice("Hout")).await.error);
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 1, "datum": "2026-11-06T00:00:00", "rekening": 11, "relatieId": 812, "factuur": "2026-0141", "omschrijving": "Hout", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 1284.29}]
        }),
    );
    fake.answer(
        "GET mutatie/gridtable",
        day(json!([[41, 3908, "2026-11-06T00:00:00", 1284.29, 6]])),
    );
    fake.answer("POST mutatie/bulk/delete", json!({"removedIds": [41]}));
    let deleted = talk.call("mutatie_verwijderen", json!({"nr": 3908})).await;
    assert!(!deleted.error, "{}", deleted.text);
    fake.answer("POST mutatie", json!({"mutNr": 3909}));
    let anew = talk.call("mutatie_toevoegen", invoice("Hout")).await;
    assert!(anew.text.contains("3909"), "{}", anew.text);
    assert_eq!(fake.sent().len(), 3);
    // And that one counts again.
    talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
}

/// What waits is in the list however long ago it was asked.
#[tokio::test]
async fn the_list_has_everything_that_waits() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let waits = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let over = talk.call("factuur_mailen", mail()).await.id();
    assert!(fake.state.approvals.decide(over, false, now_ms()));
    for id in [waits, over] {
        fake.state
            .approvals
            .age_for_test(id, 3 * 24 * 60 * 60 * 1000);
    }
    let list = talk.call("akkoord_status", json!({})).await.json();
    let ids: Vec<u64> = list["voorstellen"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["voorstel_id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, vec![waits], "{list}");
}

/// The ledger account by another name, so a look finds a proposal different.
fn renamed(fake: &Fake) {
    fake.answer(
        "GET grootboekrekening/gridtable",
        grid(
            &["id", "code", "omschrijving", "categorie", "inactief"],
            json!([
                [11, "1010", "Zakelijke rekening", "Betalingsmiddelen", false],
                [45, "4550", "Bankkosten", "Winst en Verlies", false]
            ]),
        ),
    );
}

/// The history was cleared after a proposal said that it was booked already. It goes on saying it, also in a next version and after
/// a restart, when nothing but its own file knows it.
#[tokio::test]
async fn what_was_told_is_told_on_when_the_history_is_gone() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let booked = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(booked, 1, now_ms()), Ok(()));
    fake.ended(booked).await;
    let waits = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
    let words = done_already(&fake, waits).unwrap();
    approvals.clear().unwrap();
    assert!(approvals.get(booked).is_none());

    // Something else ends: there is nothing new to say, and nothing goes.
    let other = talk.call("factuur_mailen", mail()).await.id();
    assert_eq!(approvals.approve_shown(other, 1, now_ms()), Ok(()));
    fake.ended(other).await;
    assert_eq!(revision(&fake, waits), 1);
    assert_eq!(done_already(&fake, waits), Some(words.clone()));

    renamed(&fake);
    approvals.look(waits).unwrap().await.unwrap();
    assert_eq!(revision(&fake, waits), 2);
    assert_eq!(done_already(&fake, waits), Some(words));

    let again = fake.killed_and_started().await;
    assert_eq!(revision(&again, waits), 2);
    let words = done_already(&again, waits).unwrap();
    assert!(words.contains("al gedaan"), "{words}");
    let mut ledger = fake.answers.lock().unwrap()["GET grootboekrekening/gridtable"].clone();
    ledger["data"][0][2] = json!("Bank");
    fake.answer("GET grootboekrekening/gridtable", ledger);
    again.state.approvals.look(waits).unwrap().await.unwrap();
    assert_eq!(revision(&again, waits), 3);
    assert_eq!(done_already(&again, waits), Some(words));
}

/// The program was killed after the request of the one left. The other one says so after the start, as a new version: a yes from
/// before the stop sends nothing.
#[tokio::test]
async fn a_yes_from_before_a_crash_does_not_count() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let second = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
    fake.answer("POST mutatie", json!({"__wait": true}));
    assert_eq!(
        fake.state.approvals.approve_shown(second, 1, now_ms()),
        Ok(())
    );
    fake.until_sent().await;
    let again = fake.killed_and_started().await;
    assert_eq!(again.status(second), Status::Unknown);
    let approvals = &again.state.approvals;
    assert_eq!(
        approvals.approve_shown(first, 1, now_ms()),
        Err(NotApproved::Changed(2))
    );
    let proposal = approvals.get(first).unwrap().record.proposal;
    let why = proposal.why_it_waits().unwrap();
    assert!(why.contains("factuur 2026-0141"), "{why}");
    assert_eq!(fake.sent().len(), 1);
}

/// An older version booked it, or wrote the history back without what a change is known by: its request says what it booked.
#[tokio::test]
async fn a_booking_of_an_older_version_is_known() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    fake.talk()
        .await
        .call("mutatie_toevoegen", invoice("Hout"))
        .await;
    fake.state.approvals.save().unwrap();
    let dir = copied(&fake.dir);
    super::folder::older_ran(&dir, |_| {});
    let again = fake.started_from(dir).await;
    let talk = again.talk().await;
    let second = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
    let words = done_already(&again, second).unwrap();
    assert!(words.contains("mutatie 3908 van 06-11-2026"), "{words}");
    assert_eq!(fake.sent().len(), 1);
}

/// What was on its way and came back, since it was not what was shown or not allowed any more: the other one does not go on saying
/// that it runs.
#[tokio::test]
async fn what_did_not_go_after_all_is_not_running() {
    for refused in [false, true] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let talk = fake.talk().await;
        let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
        let second = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
        let ledger = fake.answers.lock().unwrap()["GET grootboekrekening/gridtable"].clone();
        renamed(&fake);
        let other = fake.answers.lock().unwrap()["GET grootboekrekening/gridtable"].clone();
        let then = if refused { ledger } else { other };
        fake.answer(
            "GET grootboekrekening/gridtable",
            json!({"__wait": true, "then": then}),
        );
        let approvals = &fake.state.approvals;
        assert_eq!(approvals.approve_shown(second, 1, now_ms()), Ok(()));
        assert!(approvals.approve_shown(first, 1, now_ms()).is_err());
        assert!(
            done_already(&fake, first)
                .unwrap()
                .contains("op dit moment")
        );
        if refused {
            fake.rights(Rights::OFF);
        }
        fake.go_on.add_permits(1);
        if refused {
            assert_eq!(fake.ended(second).await.status, Status::Refused);
        } else {
            waits_again(&fake.state, second).await;
        }
        assert_eq!(done_already(&fake, first), None, "{refused}");
        assert_eq!(revision(&fake, first), 3);
        assert!(fake.sent().is_empty());
    }
}

/// One of the same waits from when the account still asked: the next one is asked as well, also where nothing is asked by now.
#[tokio::test]
async fn what_waits_already_is_asked_without_approval_too() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    fake.rights(Rights::AUTO);
    talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
    assert!(fake.sent().is_empty());
}

/// A payment is known by its invoice, amount and day. Another day is another term.
#[tokio::test]
async fn a_payment_in_other_words_is_the_same_payment() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let payment = |text: &str, day: &str| {
        json!({
            "soort": "factuurbetaling_verstuurd", "datum": day, "rekening": "1010", "omschrijving": text,
            "betalingen": [{"relatie_id": 812, "factuur": "2026-0141", "bedrag": 50}]
        })
    };
    let first = talk
        .call("mutatie_toevoegen", payment("Hout", "2026-11-06"))
        .await
        .id();
    assert!(fake.state.approvals.decide(first, true, now_ms()));
    fake.ended(first).await;
    let again = talk
        .call("mutatie_toevoegen", payment("Mortel", "2026-11-06"))
        .await
        .id();
    let words = done_already(&fake, again).unwrap();
    assert!(
        words.contains("de betaling van 50,00 op factuur 2026-0141"),
        "{words}"
    );
    let term = talk
        .call("mutatie_toevoegen", payment("Hout", "2026-12-06"))
        .await
        .id();
    assert_eq!(done_already(&fake, term), None);
}

/// Money that was spent becomes an invoice: that invoice is in the books from then on.
#[tokio::test]
async fn an_invoice_made_of_another_mutation_is_known() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Hout", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 1284.29}]
        }),
    );
    let mut ledger = fake.answers.lock().unwrap()["GET grootboekrekening/gridtable"].clone();
    ledger["data"].as_array_mut().unwrap().push(json!([
        16,
        "1600",
        "Crediteuren",
        "Crediteuren",
        false
    ]));
    fake.answer("GET grootboekrekening/gridtable", ledger);
    fake.answer("PUT mutatie", json!(true));
    let edit = json!({"nr": 3908, "soort": "factuur_ontvangen", "relatie_id": 812, "factuur": "2026-0141"});
    let edit = talk.call("mutatie_wijzigen", edit).await.id();
    assert!(fake.state.approvals.decide(edit, true, now_ms()));
    assert_eq!(fake.ended(edit).await.status, Status::Done);
    let second = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let words = done_already(&fake, second).unwrap();
    assert!(words.contains("mutatie 3908 van 06-11-2026"), "{words}");
}

/// Two that wait since a version that did not write down what a booking is known by: each is known by its own request.
#[tokio::test]
async fn proposals_of_an_older_file_know_each_other() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let second = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
    let dir = copied(&fake.dir);
    for id in [first, second] {
        super::disk::rewritten(&dir, id, 1, |saved| {
            saved["detail"]["known"] = json!({"asked": null, "built": null});
        });
    }
    let again = fake.started_from(dir).await;
    let approvals = &again.state.approvals;
    assert_eq!(approvals.approve_shown(first, 1, now_ms()), Ok(()));
    assert_eq!(again.ended(first).await.status, Status::Done);
    assert_eq!(
        approvals.approve_shown(second, 1, now_ms()),
        Err(NotApproved::Changed(2))
    );
    assert_eq!(fake.sent().len(), 1);
}

/// One that ended without a clear answer is told already, and then another one does: that is new, and a yes from before it does not
/// count. Also when the program was killed while that other one was on its way.
#[tokio::test]
async fn every_unknown_one_is_told_and_not_only_the_first() {
    for killed in [false, true] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let talk = fake.talk().await;
        fake.answer("POST mutatie", json!({"__status": 500}));
        let lost = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
        let approvals = &fake.state.approvals;
        assert_eq!(approvals.approve_shown(lost, 1, now_ms()), Ok(()));
        assert_eq!(fake.ended(lost).await.status, Status::Unknown);

        let same = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
        let other = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
        if killed {
            fake.answer("POST mutatie", json!({"__wait": true}));
        }
        assert_eq!(approvals.approve_shown(other, 1, now_ms()), Ok(()));
        let started;
        let now = if killed {
            while fake.sent().len() < 2 {
                tokio::task::yield_now().await;
            }
            started = fake.killed_and_started().await;
            &started
        } else {
            fake.ended(other).await;
            &fake
        };
        assert_eq!(now.status(other), Status::Unknown);
        assert_eq!(
            now.state.approvals.approve_shown(same, 1, now_ms()),
            Err(NotApproved::Changed(2)),
            "{killed}"
        );
        let words = now.state.approvals.get(same).unwrap().record.proposal;
        let words = words.why_it_waits().unwrap();
        for id in [lost, other] {
            assert!(words.contains(&format!("voorstel {id} ")), "{words}");
        }
        assert_eq!(fake.sent().len(), 2);
    }
}

/// An edit gives a mutation the number of another invoice: from then on that one is in the books, and the one it was is not.
#[tokio::test]
async fn an_edited_invoice_is_known_by_what_it_became() {
    for older in [false, true] {
        let fake = Fake::new(Rights::AUTO).await.serve(false).await;
        let talk = fake.talk().await;
        let mut wrong = invoice("Hout");
        wrong["factuur"] = json!("2026-0099");
        assert!(!talk.call("mutatie_toevoegen", wrong.clone()).await.error);
        fake.answer(
            "GET mutatie/nr/3908/model",
            json!({
                "mutatie": {"nr": 3908, "soort": 1, "datum": "2026-11-06T00:00:00", "rekening": 11, "relatieId": 812, "factuur": "2026-0099", "omschrijving": "Hout", "inEx": "IN"},
                "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 1284.29}]
            }),
        );
        fake.answer("PUT mutatie", json!(true));
        let edit = json!({"nr": 3908, "factuur": "2026-0141"});
        let edit = talk.call("mutatie_wijzigen", edit).await;
        assert!(!edit.error, "{}", edit.text);
        let again;
        let now = if older {
            fake.state.approvals.save().unwrap();
            let dir = copied(&fake.dir);
            super::folder::older_ran(&dir, |_| {});
            again = fake.started_from(dir).await;
            &again
        } else {
            &fake
        };
        let talk = now.talk().await;
        // Another day and amount, so the number alone tells.
        let of = |mut call: Value, bedrag: u32| {
            call["datum"] = json!("2026-11-20");
            call["regels"][0]["bedrag"] = json!(bedrag);
            call
        };
        let sent = fake.sent().len();
        let second = talk
            .call("mutatie_toevoegen", of(invoice("Mortel"), 12))
            .await;
        let words = done_already(now, second.id()).unwrap();
        assert!(words.contains("mutatie 3908 van 06-11-2026"), "{words}");
        assert_eq!(fake.sent().len(), sent);
        let was = talk.call("mutatie_toevoegen", of(wrong, 13)).await;
        assert!(was.text.contains("3908"), "{}", was.text);
        assert_eq!(fake.sent().len(), sent + 1, "that number is free again");
    }
}

/// The same money to the same relatie on the same day is told, also when it names another invoice.
#[tokio::test]
async fn the_same_payment_for_another_invoice_is_asked() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let talk = fake.talk().await;
    let payment = |factuur: &str| {
        json!({
            "soort": "factuurbetaling_verstuurd", "datum": "2026-11-06", "rekening": "1010",
            "betalingen": [{"relatie_id": 812, "factuur": factuur, "bedrag": 50}]
        })
    };
    assert!(!talk.call("mutatie_toevoegen", payment("F1")).await.error);
    let second = talk.call("mutatie_toevoegen", payment("F2")).await.id();
    let words = done_already(&fake, second).unwrap();
    assert!(
        words.contains("van 50,00 op 06-11-2026 bij relatie 812"),
        "{words}"
    );
    assert_eq!(fake.sent().len(), 1);
}

/// An invoice paid from two bank lines: two bank lines are two things, whatever number they carry.
#[tokio::test]
async fn one_invoice_on_two_bank_lines_is_two_things() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let _ = another_booking(&fake);
    let talk = fake.talk().await;
    for line in [7, 8] {
        let mut call = invoice("Hout");
        call["bankregel_id"] = json!(line);
        let said = talk.call("mutatie_toevoegen", call).await;
        assert!(said.text.contains("3908"), "{line}: {}", said.text);
    }
    assert_eq!(fake.sent().len(), 2);
}

/// What the question warned for came to nothing while it was open: the answer says that, and names no field that is not there.
#[tokio::test]
async fn a_warning_that_went_is_said_too() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let runs = talk
        .asked("mutatie_toevoegen", invoice("Hout"), "cancel", || {})
        .await
        .id();
    fake.answer("POST mutatie", json!({"__wait": true}));
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(runs, 1, now_ms()), Ok(()));
    let said = talk
        .asked("mutatie_toevoegen", invoice("Mortel"), "accept", || {
            approvals.finish(runs, Err("mislukt".into()), now_ms());
        })
        .await;
    assert!(said.questions[0].contains("op dit moment"));
    let told = said.json();
    assert!(told.get("voor_de_gebruiker").is_none(), "{told}");
    assert!(
        told["let_op"].as_str().unwrap().contains("geldt niet meer"),
        "{told}"
    );
    fake.go_on.add_permits(1);
}

/// A booking of a bank line that was edited goes on having used that line, and no other one.
#[tokio::test]
async fn an_edited_booking_keeps_its_bank_line() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let talk = fake.talk().await;
    assert!(!talk.call("mutatie_toevoegen", booking()).await.error);
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Parkeergarage", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 2}]
        }),
    );
    fake.answer("PUT mutatie", json!(true));
    let edit = json!({"nr": 3908, "datum": "2026-11-07"});
    assert!(!talk.call("mutatie_wijzigen", edit).await.error);
    // Another line, of the day and the amount it has now.
    let mut other = another_booking(&fake);
    other["datum"] = json!("2026-11-07");
    let said = talk.call("mutatie_toevoegen", other).await;
    assert!(said.text.contains("3908"), "{}", said.text);
    assert_eq!(fake.sent().len(), 3);
    // Its own line once more.
    let mut again = booking();
    again["omschrijving"] = json!("Nog eens");
    let id = talk.call("mutatie_toevoegen", again).await.id();
    assert!(done_already(&fake, id).unwrap().contains("bankregel 7"));
    assert_eq!(fake.sent().len(), 3);
}

/// The same expense with its btw and without.
#[tokio::test]
async fn an_amount_is_the_same_with_and_without_btw() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    fake.answer(
        "GET btwinfo/all",
        json!([{"code": "HOOG_INK_21", "omschrijving": "Hoog", "percentage": 21, "soort": "INK"}]),
    );
    let talk = fake.talk().await;
    let spent = |bedragen: &str, bedrag: u32| {
        json!({
            "soort": "geld_uitgegeven", "datum": "2026-11-06", "rekening": "1010", "bedragen": bedragen,
            "regels": [{"tegenrekening": "4550", "bedrag": bedrag, "btw_code": "HOOG_INK_21"}]
        })
    };
    assert!(
        !talk
            .call("mutatie_toevoegen", spent("incl", 121))
            .await
            .error
    );
    let id = talk
        .call("mutatie_toevoegen", spent("excl", 100))
        .await
        .id();
    assert!(done_already(&fake, id).is_some());
    let other = talk.call("mutatie_toevoegen", spent("excl", 121)).await;
    assert!(other.text.contains("3908"), "{}", other.text);
}

fn waits_too(fake: &Fake, id: u64) -> Option<String> {
    let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    let line = lines.into_iter().find(|l| l.label == "Let op, een tweede");
    line.map(|line| line.value.to_string())
}

/// What a proposal says of others that wait is of its version: a restart changes nothing, and one that is taken back makes a new
/// version of the one that named it.
#[tokio::test]
async fn others_that_wait_are_named_by_version() {
    for exact in [true, false] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let talk = fake.talk().await;
        let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
        let mut call = invoice(if exact { "Hout" } else { "Mortel" });
        call["ook_naast_voorstel"] = json!(first);
        if !exact {
            call.as_object_mut().unwrap().remove("ook_naast_voorstel");
        }
        let second = talk.call("mutatie_toevoegen", call).await.id();
        let words = waits_too(&fake, second).unwrap();
        let again = fake.killed_and_started().await;
        for id in [first, second] {
            assert_eq!(revision(&again, id), 1);
        }
        assert_eq!(waits_too(&again, first), None, "{exact}");
        assert_eq!(waits_too(&again, second), Some(words), "{exact}");

        let talk = again.talk().await;
        talk.call("akkoord_intrekken", json!({"voorstel_id": first}))
            .await;
        assert_eq!(revision(&again, second), 2);
        assert_eq!(waits_too(&again, second), None, "{exact}");
    }
}

/// Two equal ones wait, the one is booked and deleted again: the other does not go on saying that it is there.
#[tokio::test]
async fn a_deleted_booking_is_not_there_for_an_equal_one_either() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let mut again = invoice("Hout");
    again["ook_naast_voorstel"] = json!(first);
    let second = talk.call("mutatie_toevoegen", again).await.id();
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(first, 1, now_ms()), Ok(()));
    fake.ended(first).await;
    assert!(done_already(&fake, second).is_some());
    fake.edits("2026-0141");
    fake.deletes();
    let delete = talk
        .call("mutatie_verwijderen", json!({"nr": 3908}))
        .await
        .id();
    assert!(approvals.decide(delete, true, now_ms()));
    assert_eq!(fake.ended(delete).await.status, Status::Done);
    assert_eq!(done_already(&fake, second), None);
}

/// An edit of which nobody knows whether it came through keeps the bank line, and counts for nothing once its mutation is deleted.
#[tokio::test]
async fn an_unknown_edit_keeps_its_line_and_goes_with_its_mutation() {
    let rights = Rights {
        delete: Level::Auto,
        ..Rights::AUTO
    };
    let fake = Fake::new(rights).await.serve(false).await;
    let talk = fake.talk().await;
    let on_line = |line: u64, factuur: &str| {
        let mut call = invoice("Hout");
        call["bankregel_id"] = json!(line);
        call["factuur"] = json!(factuur);
        call
    };
    let _ = another_booking(&fake);
    assert!(!talk.call("mutatie_toevoegen", on_line(7, "F1")).await.error);
    fake.edits("F1");
    fake.answer("PUT mutatie", json!({"__status": 500}));
    let edit = talk
        .call("mutatie_wijzigen", json!({"nr": 3908, "factuur": "F2"}))
        .await;
    assert_eq!(edit.json()["status"], "onbekend");
    // Another bank line is another thing, whatever its number.
    let other = talk.call("mutatie_toevoegen", on_line(8, "F2")).await;
    assert!(other.text.contains("3908"), "{}", other.text);
    // Without a line it may be the one of that edit.
    let mut by_hand = invoice("Hout");
    by_hand["factuur"] = json!("F2");
    by_hand["datum"] = json!("2026-11-20");
    fake.answer("POST mutatie", json!({"mutNr": 3950}));
    let waits = talk.call("mutatie_toevoegen", by_hand.clone()).await.id();
    let told = |id: u64| {
        let proposal = fake.state.approvals.get(id).unwrap().record.proposal;
        proposal
            .lines
            .into_iter()
            .map(|l| l.label.to_string())
            .collect::<Vec<_>>()
    };
    assert!(told(waits).contains(&"Let op, al eerder verstuurd".to_owned()));
    fake.deletes();
    assert!(
        !talk
            .call("mutatie_verwijderen", json!({"nr": 3908}))
            .await
            .error
    );
    assert!(
        !told(waits).contains(&"Let op, al eerder verstuurd".to_owned()),
        "{:?}",
        told(waits)
    );
}

/// A payment that is taken out of a mutation of several is not paid any more.
#[tokio::test]
async fn a_payment_that_was_taken_out_is_not_there() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let talk = fake.talk().await;
    let one = |relatie: u64, factuur: &str| json!({"relatie_id": relatie, "factuur": factuur, "bedrag": 50});
    let pay = |betalingen: Value| {
        json!({
            "soort": "factuurbetaling_verstuurd", "datum": "2026-11-06", "rekening": "1010", "betalingen": betalingen
        })
    };
    let both = pay(json!([one(812, "F1"), one(900, "F9")]));
    assert!(!talk.call("mutatie_toevoegen", both).await.error);
    let row = |relatie: u64, factuur: &str| json!({"bedrag": 50, "openPostModel": {"relatieId": relatie, "factuurNummer": factuur}});
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 4, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": ""},
            "mutatieRegels": [row(812, "F1"), row(900, "F9")]
        }),
    );
    fake.answer("PUT mutatie", json!(true));
    let edit = json!({"nr": 3908, "betalingen": [one(812, "F1")]});
    let edit = talk.call("mutatie_wijzigen", edit).await;
    assert!(!edit.error, "{}", edit.text);
    let sent = fake.sent().len();
    let apart = talk
        .call("mutatie_toevoegen", pay(json!([one(900, "F9")])))
        .await;
    assert!(apart.text.contains("3908"), "{}", apart.text);
    assert_eq!(fake.sent().len(), sent + 1);
    // The one that stayed is still there.
    talk.call("mutatie_toevoegen", pay(json!([one(812, "F1")])))
        .await
        .id();
}

/// e-Boekhouden took it, and its answer does not say whether it did it. That is not failed: it stays in sight until the owner looked.
/// What it refuses in words is.
#[tokio::test]
async fn an_answer_that_does_not_say_it_is_no_refusal() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    fake.edits("2026-0141");
    fake.deletes();
    let file = fake.dir.join("bon.pdf");
    std::fs::write(&file, b"%PDF-1.4 bon").unwrap();
    for (key, value) in [
        ("GET offerte/nummer/next", json!("OF-1")),
        ("GET user", json!({"id": 5, "naam": "Lisa de Vries"})),
        (
            "GET administratie/mijngegevens",
            json!({"bedrijf": "Studio Noord", "naam": "Lisa", "geslacht": "v", "adres": "Dam 1", "postcode": "1012 AB", "plaats": "Amsterdam", "email": "a@b.example", "website": ""}),
        ),
    ] {
        fake.answer(key, value);
    }
    let quote = json!({
        "relatie_id": 812, "sjabloon_id": 1, "status_id": 2,
        "regels": [{"omschrijving": "Advies", "aantal": 1, "prijs": 100, "btw_code": "GEEN", "tegenrekening": "4550"}]
    });
    let refused = json!({"errorMessages": ["De periode is afgesloten"], "removedIds": []});
    let unsaved = json!({"saved": false});
    let told = json!({"errorMessage": "Te groot", "saved": false});
    for (tool, call, sends, no, says) in [
        (
            "mutatie_verwijderen",
            json!({"nr": 3908}),
            "POST mutatie/bulk/delete",
            vec![refused],
            "zei niet duidelijk of de mutatie is verwijderd",
        ),
        (
            "archief_uploaden",
            json!({"pad": file.to_str().unwrap()}),
            "POST folder/upload",
            vec![unsaved, told],
            "zei niet duidelijk of het bestand is opgeslagen",
        ),
        (
            "offerte_toevoegen",
            quote,
            "POST offerte",
            vec![json!({"__status": 400})],
            "zei niet duidelijk of de offerte is gemaakt",
        ),
        (
            "bedrijfsgegevens_wijzigen",
            json!({"website": "www.studionoord.example"}),
            "PUT administratie/mijngegevens",
            vec![json!({"__status": 400})],
            "zei niet duidelijk of de bedrijfsgegevens zijn opgeslagen",
        ),
    ] {
        let approvals = &fake.state.approvals;
        // What was refused first, for after an `onbekend` the same one warns.
        let answers = no.into_iter().map(|no| (no, Status::Failed));
        for (answer, ends) in answers.chain([(Value::Null, Status::Unknown)]) {
            fake.answer(sends, answer.clone());
            let said = talk.call(tool, call.clone()).await;
            assert!(!said.error, "{tool}: {}", said.text);
            let id = said.id();
            assert!(approvals.decide(id, true, now_ms()));
            let record = fake.ended(id).await;
            assert_eq!(record.status, ends, "{tool} {answer}: {record:?}");
            if tool == "archief_uploaden" && ends == Status::Failed {
                let part = approvals.get(id).unwrap().some_done;
                assert!(!part, "{answer}: nothing of it is there");
            }
            if ends == Status::Unknown {
                let note = record.note.unwrap();
                assert!(note.contains(says), "{note}");
                assert!(note.contains("). Kijk eerst in e-Boekhouden "), "{note}");
            }
        }
    }
}

impl Fake {
    /// Mutation 3908 as it is, an invoice with this number, so it can be edited and deleted.
    pub(super) fn edits(&self, factuur: &str) {
        self.answer(
            "GET mutatie/nr/3908/model",
            json!({
                "mutatie": {"nr": 3908, "soort": 1, "datum": "2026-11-06T00:00:00", "rekening": 11, "relatieId": 812, "factuur": factuur, "omschrijving": "Hout", "inEx": "IN"},
                "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 1284.29}]
            }),
        );
    }

    fn deletes(&self) {
        self.answer(
            "GET mutatie/gridtable",
            day(json!([[41, 3908, "2026-11-06T00:00:00", 1284.29]])),
        );
        self.answer("POST mutatie/bulk/delete", json!({"removedIds": [41]}));
    }
}

/// Two equal ones wait, the one is booked and then edited into something it is not known by any more: it was carried out all the
/// same, and the other goes on saying so.
#[tokio::test]
async fn an_edit_does_not_silence_an_equal_one() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let mut call = booking();
    call.as_object_mut().unwrap().remove("bankregel_id");
    let first = talk.call("mutatie_toevoegen", call.clone()).await.id();
    call["ook_naast_voorstel"] = json!(first);
    let second = talk.call("mutatie_toevoegen", call).await.id();
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(first, 1, now_ms()), Ok(()));
    fake.ended(first).await;
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Parkeergarage", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 2}]
        }),
    );
    fake.answer("PUT mutatie", json!(true));
    let edit = json!({"nr": 3908, "datum": "2026-11-07"});
    let edit = talk.call("mutatie_wijzigen", edit).await.id();
    assert!(approvals.decide(edit, true, now_ms()));
    assert_eq!(fake.ended(edit).await.status, Status::Done);
    assert!(done_already(&fake, second).is_some());
    assert_eq!(revision(&fake, second), 2);
}

/// Two equal ones, and the program is killed while the first was looked at and the second had heard that it runs: both wait on.
#[tokio::test]
async fn a_second_one_that_heard_of_the_first_is_no_copy() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let mut call = invoice("Hout");
    call["ook_naast_voorstel"] = json!(first);
    let second = talk.call("mutatie_toevoegen", call).await.id();
    let ledger = fake.answers.lock().unwrap()["GET grootboekrekening/gridtable"].clone();
    fake.answer("GET grootboekrekening/gridtable", json!({"__wait": true}));
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(first, 1, now_ms()), Ok(()));
    assert!(approvals.approve_shown(second, 1, now_ms()).is_err());
    fake.answer("GET grootboekrekening/gridtable", ledger);
    let again = fake.killed_and_started().await;
    for id in [first, second] {
        assert_eq!(again.status(id), Status::Waiting);
    }
    assert!(fake.sent().is_empty());
}

/// An edit that waits knows of which bank line its mutation is: after a look and after a restart as well.
#[tokio::test]
async fn an_edit_that_waits_keeps_its_bank_line() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let _ = another_booking(&fake);
    let talk = fake.talk().await;
    let mut on_line = invoice("Hout");
    on_line["bankregel_id"] = json!(7);
    on_line["factuur"] = json!("F1");
    let booked = talk.call("mutatie_toevoegen", on_line).await.id();
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(booked, 1, now_ms()), Ok(()));
    fake.ended(booked).await;
    fake.edits("F1");
    let edit = talk
        .call("mutatie_wijzigen", json!({"nr": 3908, "factuur": "F2"}))
        .await
        .id();
    // Of another bank line, with the number the edit gives.
    let mut other = invoice("Hout");
    other["bankregel_id"] = json!(8);
    other["factuur"] = json!("F2");
    approvals.look(edit).unwrap().await.unwrap();
    let id = talk.call("mutatie_toevoegen", other.clone()).await.id();
    assert_eq!(waits_too(&fake, id), None, "after a look");
    talk.call("akkoord_intrekken", json!({"voorstel_id": id}))
        .await;
    let again = fake.killed_and_started().await;
    let id = again
        .talk()
        .await
        .call("mutatie_toevoegen", other)
        .await
        .id();
    assert_eq!(waits_too(&again, id), None, "after a restart");
}

/// Five real invoices of one relatie, amount and day, each with its own number. The later ones name the ones before them, so a yes to
/// all is a yes to all. One that was booked and not named comes back, and so does one with the same number.
#[tokio::test]
async fn invoices_that_look_alike_go_with_one_yes() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let number = |n: u32| {
        let mut call = invoice("Hout");
        call["factuur"] = json!(format!("2026-{n}"));
        call
    };
    let mut ids = Vec::new();
    for n in 1..=5 {
        ids.push(talk.call("mutatie_toevoegen", number(n)).await.id());
    }
    let words = waits_too(&fake, ids[4]).unwrap();
    for id in &ids[..4] {
        assert!(words.contains(&format!("voorstel {id} ")), "{words}");
    }
    let approvals = &fake.state.approvals;
    // In whatever order the window sends them.
    let all: Vec<_> = ids.iter().rev().map(|id| (*id, Some(1))).collect();
    let done = approvals.decide_all_shown(&all, true, now_ms());
    assert_eq!((done.decided, done.gone), (ids.clone(), vec![]));
    for id in &ids {
        assert_eq!(fake.ended(*id).await.status, Status::Done);
    }
    assert_eq!(fake.sent().len(), 5);

    // One after the other as well: the later one named the one before it.
    let sixth = talk.call("mutatie_toevoegen", number(6)).await.id();
    let now = revision(&fake, sixth);
    let seventh = talk.call("mutatie_toevoegen", number(7)).await.id();
    assert!(done_already(&fake, seventh).is_some(), "the five are there");
    assert_eq!(approvals.approve_shown(sixth, now, now_ms()), Ok(()));
    fake.ended(sixth).await;
    assert_eq!(revision(&fake, seventh), 1);
    let again = fake.killed_and_started().await;
    assert_eq!(revision(&again, seventh), 1);
    // The other way round it was not named.
    let eighth = talk.call("mutatie_toevoegen", number(8)).await.id();
    assert_eq!(approvals.approve_shown(eighth, 1, now_ms()), Ok(()));
    fake.ended(eighth).await;
    assert_eq!(
        approvals.approve_shown(seventh, 1, now_ms()),
        Err(NotApproved::Changed(2))
    );
    let words = done_already(&fake, seventh).unwrap();
    for id in [sixth, eighth] {
        assert!(words.contains(&format!("voorstel {id} ")), "{words}");
    }

    // The same number is no matter of looking alike.
    let same = talk.call("mutatie_toevoegen", number(9)).await.id();
    let mut other = number(9);
    other["omschrijving"] = json!("Mortel");
    let other = talk.call("mutatie_toevoegen", other).await.id();
    let done = approvals.decide_all_shown(&[(same, Some(1)), (other, Some(1))], true, now_ms());
    assert_eq!((done.decided, done.gone), (vec![same], vec![other]));
}

/// One that looks alike and was named ended without a clear answer: that is something to look at first.
#[tokio::test]
async fn one_that_looks_alike_and_is_unknown_comes_back() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let mut other = invoice("Hout");
    other["factuur"] = json!("2026-0142");
    let second = talk.call("mutatie_toevoegen", other).await.id();
    fake.answer("POST mutatie", json!({"__status": 500}));
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(first, 1, now_ms()), Ok(()));
    assert_eq!(fake.ended(first).await.status, Status::Unknown);
    assert_eq!(
        approvals.approve_shown(second, 1, now_ms()),
        Err(NotApproved::Changed(2))
    );
    assert_eq!(fake.sent().len(), 1);
}

/// The history is cleared after a booking was made and deleted: it does not come back as one that is there.
#[tokio::test]
async fn a_deleted_booking_stays_deleted_when_the_history_is_cleared() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let waits = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    let booked = talk.call("mutatie_toevoegen", invoice("Mortel")).await.id();
    let approvals = &fake.state.approvals;
    assert_eq!(approvals.approve_shown(booked, 1, now_ms()), Ok(()));
    fake.ended(booked).await;
    fake.edits("2026-0141");
    fake.deletes();
    let delete = talk
        .call("mutatie_verwijderen", json!({"nr": 3908}))
        .await
        .id();
    assert!(approvals.decide(delete, true, now_ms()));
    fake.ended(delete).await;
    let now = revision(&fake, waits);
    assert_eq!(done_already(&fake, waits), None);
    approvals.clear().unwrap();
    let other = talk.call("factuur_mailen", mail()).await.id();
    assert!(approvals.decide(other, true, now_ms()));
    fake.ended(other).await;
    assert_eq!(done_already(&fake, waits), None);
    assert_eq!(revision(&fake, waits), now);
    let kept = serde_json::to_string(&approvals.get(booked).unwrap()).unwrap();
    // As a word of its own: an id or a hash can hold those four as well.
    let words = kept.split(|c: char| !c.is_ascii_alphanumeric() && c != '-');
    assert!(!words.into_iter().any(|word| word == "3908"), "{kept}");
}

/// An edit after which there is nothing left to know a mutation by: what it was can be booked again.
#[tokio::test]
async fn an_edit_that_leaves_nothing_frees_what_it_was() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let talk = fake.talk().await;
    let mut spent = booking();
    spent.as_object_mut().unwrap().remove("bankregel_id");
    assert!(!talk.call("mutatie_toevoegen", spent.clone()).await.error);
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 6, "datum": "2026-11-06T00:00:00", "rekening": 11, "omschrijving": "Parkeergarage", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 2}]
        }),
    );
    fake.answer("PUT mutatie", json!(true));
    let edit = json!({"nr": 3908, "soort": "memoriaal", "regels": [{"tegenrekening": "4550", "bedrag": 5}, {"tegenrekening": "4550", "bedrag": -5}]});
    let edit = talk.call("mutatie_wijzigen", edit).await;
    assert!(!edit.error, "{}", edit.text);
    spent["omschrijving"] = json!("Tol");
    let said = talk.call("mutatie_toevoegen", spent).await;
    assert!(said.text.contains("3908"), "{}", said.text);
    assert_eq!(fake.sent().len(), 3);
}

/// The same invoice with its number written another way looks alike and is no other one: with one yes to all only the first goes. The
/// words name both numbers.
#[tokio::test]
async fn a_number_written_another_way_does_not_go_along() {
    for other in [
        "2026-141",
        "2026.0141",
        "20260141",
        "F2026-0141",
        "2026\u{2011}0141",
        "2026-0141\u{200b}",
    ] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let talk = fake.talk().await;
        let first = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
        let mut call = invoice("Hout");
        call["factuur"] = json!(other);
        let second = talk.call("mutatie_toevoegen", call).await.id();
        let words = waits_too(&fake, second).unwrap();
        assert!(
            words.contains("Daar is het «factuur 2026-0141 van relatie 812», hier «factuur "),
            "{words}"
        );
        let all = [(first, Some(1)), (second, Some(1))];
        let done = fake.state.approvals.decide_all_shown(&all, true, now_ms());
        assert_eq!(
            (done.decided, done.gone),
            (vec![first], vec![second]),
            "{other}"
        );
    }
}

/// The same number of another relatie is another invoice.
#[test]
fn a_number_belongs_to_its_relatie() {
    let of = |relatie: u64| {
        let body = json!({"mutatie": {"soort": 1, "datum": "2026-11-06", "rekening": 11, "relatieId": relatie, "factuur": "2026-0141"}, "mutatieRegels": [{"bedrag": 5}]});
        crate::write::once_only(&body).remove(0).numbers
    };
    assert_eq!(of(812), of(812));
    assert!(!of(812).iter().any(|number| of(900).contains(number)));
}

/// Without a number on both sides there is nothing that says that they are two.
#[tokio::test]
async fn without_numbers_nothing_goes_along() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let spent = |text: &str| {
        let mut call = booking();
        call.as_object_mut().unwrap().remove("bankregel_id");
        call["omschrijving"] = json!(text);
        call
    };
    let first = talk.call("mutatie_toevoegen", spent("Parkeren")).await.id();
    let second = talk.call("mutatie_toevoegen", spent("Tol")).await.id();
    let all = [(first, Some(1)), (second, Some(1))];
    let done = fake.state.approvals.decide_all_shown(&all, true, now_ms());
    assert_eq!((done.decided, done.gone), (vec![first], vec![second]));
}

/// An edit of a mutation that is that invoice already, and a payment of the same two invoices in other amounts, are no others either.
#[tokio::test]
async fn an_edit_and_a_payment_count_their_numbers_too() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let approvals = &fake.state.approvals;
    let waits = talk.call("mutatie_toevoegen", invoice("Hout")).await.id();
    // Made by hand in e-Boekhouden, and of another amount until now.
    fake.answer(
        "GET mutatie/nr/3908/model",
        json!({
            "mutatie": {"nr": 3908, "soort": 1, "datum": "2026-11-06T00:00:00", "rekening": 11, "relatieId": 812, "factuur": "2026-0141", "omschrijving": "", "inEx": "IN"},
            "mutatieRegels": [{"index": 0, "tegenRekening": 45, "btwCode": "GEEN", "bedrag": 5}]
        }),
    );
    fake.answer("PUT mutatie", json!(true));
    let edit = json!({"nr": 3908, "regels": [{"tegenrekening": "4550", "bedrag": 1284.29}]});
    let edit = talk.call("mutatie_wijzigen", edit).await.id();
    let done = approvals.decide_all_shown(&[(waits, Some(1)), (edit, Some(1))], true, now_ms());
    assert_eq!((done.decided, done.gone), (vec![waits], vec![edit]));

    let pay = |a: u32, b: u32| {
        json!({
            "soort": "factuurbetaling_verstuurd", "datum": "2026-11-06", "rekening": "1010",
            "betalingen": [{"relatie_id": 900, "factuur": "F1", "bedrag": a}, {"relatie_id": 900, "factuur": "F2", "bedrag": b}]
        })
    };
    let first = talk.call("mutatie_toevoegen", pay(60, 40)).await.id();
    let second = talk.call("mutatie_toevoegen", pay(40, 60)).await.id();
    let done = approvals.decide_all_shown(&[(first, Some(1)), (second, Some(1))], true, now_ms());
    assert_eq!((done.decided, done.gone), (vec![first], vec![second]));
}

/// The history is cleared after a bank line was booked, and then that booking is edited: the line stays used.
#[tokio::test]
async fn a_bank_line_stays_used_when_the_history_is_cleared() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let approvals = &fake.state.approvals;
    let mut on_line = invoice("Hout");
    on_line["bankregel_id"] = json!(7);
    on_line["factuur"] = json!("F1");
    let mut other = on_line.clone();
    other["factuur"] = json!("F9");
    other["regels"][0]["bedrag"] = json!(3);
    let waits = talk.call("mutatie_toevoegen", other).await.id();
    let booked = talk.call("mutatie_toevoegen", on_line).await.id();
    assert_eq!(approvals.approve_shown(booked, 1, now_ms()), Ok(()));
    fake.ended(booked).await;
    assert!(done_already(&fake, waits).unwrap().contains("bankregel 7"));
    approvals.clear().unwrap();
    fake.edits("F1");
    fake.answer("PUT mutatie", json!(true));
    let edit = json!({"nr": 3908, "factuur": "F2", "datum": "2026-11-08"});
    let edit = talk.call("mutatie_wijzigen", edit).await.id();
    assert!(approvals.decide(edit, true, now_ms()));
    assert_eq!(fake.ended(edit).await.status, Status::Done);
    assert!(done_already(&fake, waits).is_some());
}

/// Two yeses in the chat at one moment, and the first one has it. The second hears that it does not wait any more, and never that nothing was changed
/// and that it can be asked anew: that would book it twice.
#[tokio::test]
async fn a_second_yes_in_the_chat_does_not_say_that_nothing_was_changed() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let tools = crate::tools::EbMcp::new(fake.state.clone());
    let approvals = &fake.state.approvals;
    let asked_at = approvals.get(id).unwrap().record.proposal.asked_at;
    assert_eq!(tools.too_old_for_chat(id, asked_at, asked_at), None);
    fake.answer("POST mutatie", json!({"__wait": true}));
    assert!(approvals.decide(id, true, now_ms()));
    let running = |status| matches!(status, Status::Running);
    assert!(running(approvals.get(id).unwrap().record.status));
    // By either clock.
    for now in [asked_at, asked_at + 31 * 60 * 1000] {
        let said = tools.too_old_for_chat(id, asked_at, now).unwrap();
        assert!(
            said.contains("wacht niet meer op akkoord") && !said.contains("niets gewijzigd"),
            "{said}"
        );
        assert!(running(approvals.get(id).unwrap().record.status));
    }
    fake.go_on.add_permits(1);
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1);
}

/// Of a change that went wrong halfway nobody hears that nothing was changed when it is taken back: the whole of it would be done again.
#[tokio::test]
async fn taking_back_what_failed_does_not_say_that_nothing_was_changed() {
    for gone in [1, 0] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        two_invoices(&fake);
        let talk = fake.talk().await;
        let id = talk.call("facturen_mailen", bulk()).await.id();
        if gone == 1 {
            let changed = json!([{"id": 13, "prijs": 900.0}]);
            let (at, sent) = ("GET factuuritem/griditems 13", "POST factuur/mail");
            fake.meanwhile(sent, 1, at, changed);
        } else {
            let no =
                json!({"sendCount": 0, "errorCount": 1, "errorMessage": "Dit adres bestaat niet"});
            fake.answer("POST factuur/mail", no);
        }
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        assert_eq!(fake.ended(id).await.status, Status::Failed);
        assert_eq!(fake.state.approvals.get(id).unwrap().some_done, gone == 1);
        let back = talk
            .call("akkoord_intrekken", json!({"voorstel_id": id}))
            .await;
        assert!(back.error && back.text.contains("(status: mislukt)"));
        assert!(
            back.text.contains("Een deel kan wel zijn uitgevoerd")
                && back.text.contains("akkoord_status")
                && !back.text.contains("niets gewijzigd"),
            "{}",
            back.text
        );
    }
    // The user said no: then it is nothing.
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    assert!(fake.state.approvals.decide(id, false, now_ms()));
    let back = talk
        .call("akkoord_intrekken", json!({"voorstel_id": id}))
        .await;
    assert!(
        back.error && back.text.contains("Er is niets gewijzigd"),
        "{}",
        back.text
    );
}

/// It names the mutation as deleted, and says that it did not go: then nobody knows, and it is no deletion that stands.
#[tokio::test]
async fn a_deletion_that_went_wrong_as_well_is_not_known() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.edits("2026-0141");
    fake.deletes();
    let odd = json!({"removedIds": [41], "errorMessages": ["De periode is afgesloten"]});
    fake.answer("POST mutatie/bulk/delete", odd);
    let call = json!({"nr": 3908});
    let id = fake
        .talk()
        .await
        .call("mutatie_verwijderen", call)
        .await
        .id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Unknown);
}

/// The booking stands and its file is in the archive, and whether the two were linked nobody knows: then that is what everybody hears. When e-Boekhouden said no
/// they are not.
#[tokio::test]
async fn a_link_of_which_nobody_knows_is_told_as_that() {
    for (answer, unsure) in [
        (json!({"__cut": true}), true),
        (json!({}), true),
        (json!(false), false),
    ] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        fake.answer("POST folderkoppel/koppel/item", answer.clone());
        let mut call = booking();
        call["bijlage_base64"] = json!("JVBERi0xLjQ=");
        call["bijlage_naam"] = json!("bon.pdf");
        let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let record = fake.ended(id).await;
        assert_eq!(record.status, Status::Done, "{answer}: the booking stands");
        let result = fake.state.approvals.get(id).unwrap().result.unwrap();
        let file = &result["data"]["bijlage"];
        let (said, note) = (file["let_op"].as_str().unwrap(), record.note.unwrap());
        assert_eq!(file["uitkomst"] == "onbekend", unsure, "{answer}: {file}");
        assert_eq!(said.contains("niet zeker"), unsure, "{answer}: {said}");
        assert_eq!(note.contains("niet zeker"), unsure, "{answer}: {note}");
        assert_eq!(
            note.contains("Ze zijn niet aan elkaar gekoppeld"),
            !unsure,
            "{answer}: {note}"
        );
    }
}

/// The booking stands, and of its file nobody knows whether it is in the archive: then nobody is told to upload it again before looking. When
/// e-Boekhouden said no to it, it is not there.
#[tokio::test]
async fn a_file_that_may_be_in_the_archive_is_looked_for_first() {
    let no = json!({"errorMessage": "vol", "saved": false});
    for (answer, unsure) in [
        (json!({"__cut": true}), true),
        (json!({"__status": 502}), true),
        (json!({"saved": true}), true),
        // It says no and names a file all the same.
        (json!({"errorMessage": "vol", "fileId": 5}), true),
        // Or that it kept it, or under which number.
        (json!({"errorMessage": "vol", "saved": true}), true),
        (json!({"errorMessage": "vol", "folderId": 77}), true),
        (json!({"saved": false, "folderId": 77}), true),
        (json!({"saved": false}), false),
        (no, false),
    ] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        fake.answer("POST folder/upload", answer.clone());
        let mut call = booking();
        call["bijlage_base64"] = json!("JVBERi0xLjQ=");
        call["bijlage_naam"] = json!("bon.pdf");
        let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
        assert!(fake.state.approvals.decide(id, true, now_ms()));
        let record = fake.ended(id).await;
        assert_eq!(record.status, Status::Done, "{answer}: the booking stands");
        let result = fake.state.approvals.get(id).unwrap().result.unwrap();
        let file = &result["data"]["bijlage"];
        let (said, note) = (file["let_op"].as_str().unwrap(), record.note.unwrap());
        assert!(said.contains("niet opnieuw"), "{said}");
        assert_eq!(file["uitkomst"] == "onbekend", unsure, "{answer}: {file}");
        assert_eq!(said.contains("Kijk eerst"), unsure, "{answer}: {said}");
        assert_eq!(note.contains("niet zeker"), unsure, "{answer}: {note}");
        assert_eq!(
            note.contains("niet toegevoegd"),
            !unsure,
            "{answer}: {note}"
        );
        assert_eq!(fake.sent().len(), 2, "{answer}: nothing is linked");
    }
}

/// A mail of a series with an answer that is neither a no nor silence: it may have gone, and the series stops there.
#[tokio::test]
async fn a_mail_with_an_odd_answer_may_have_gone() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    fake.answer("POST factuur/mail", json!({"__status": 409}));
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let record = fake.ended(id).await;
    assert_eq!(record.status, Status::Unknown);
    let note = record.note.unwrap();
    assert!(
        note.contains("mogelijk verstuurd") && note.contains("Niet geprobeerd: «F00013»"),
        "{note}"
    );
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn an_unrecognised_http_error_warns_on_the_next_proposal() {
    for (tool, path, status) in [
        ("factuur_mailen", "POST factuur/mail", 409),
        ("offerte_mailen", "POST offerte/verstuur/7/false", 422),
        ("aanmaning_versturen", "POST OpenPost/aanmaning", 409),
        ("openpost_afboeken", "POST openpost/wegboeken", 409),
    ] {
        let (fake, call) = goes_out::example(tool, 0).await;
        fake.answer(path, json!({"__status": status}));
        let talk = fake.talk().await;
        let first = talk.call(tool, call.clone()).await.id();
        assert!(fake.state.approvals.decide(first, true, now_ms()));
        assert_eq!(fake.ended(first).await.status, Status::Unknown, "{tool}");
        let next = talk.call(tool, call).await.id();
        assert!(second::warned(&fake, next).is_some(), "{tool}");
        assert_eq!(fake.sent().len(), 1);
    }
}

#[tokio::test]
async fn a_redirect_after_a_mail_does_not_prove_it_was_refused() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    fake.answer("POST factuur/mail", json!({"__status": 302}));
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let record = fake.ended(id).await;
    assert_eq!(record.status, Status::Unknown);
    assert!(record.note.unwrap().contains("mogelijk verstuurd"));
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn a_partial_write_off_warns_even_when_the_balance_changed() {
    let tool = "openpost_afboeken";
    let (fake, mut call) = goes_out::example(tool, 0).await;
    call["bedrag"] = json!(10);
    let talk = fake.talk().await;
    let first = talk.call(tool, call.clone()).await.id();
    fake.answer("POST openpost/wegboeken", json!({"__cut": true}));
    let approvals = &fake.state.approvals;
    assert!(approvals.decide(first, true, now_ms()));
    assert_eq!(fake.ended(first).await.status, Status::Unknown);

    fake.answer(
        "GET openpost/gridtable/openpost",
        grid(
            &["mutFactuur", "relatieId", "bedrijf", "teOntvangen"],
            json!([["F001", 7, "Jansen", 90], ["F001", 8, "Smit", 90]]),
        ),
    );
    call["soort"] = json!("debiteuren");
    let mut other = call.clone();
    other["posten"][0]["relatie_id"] = json!(8);
    let id = talk.call(tool, other).await.id();
    assert!(second::warned(&fake, id).is_none());
    let mut other = call.clone();
    other["soort"] = json!("crediteuren");
    let id = talk.call(tool, other).await.id();
    assert!(second::warned(&fake, id).is_none());

    let next = talk.call(tool, call).await.id();
    let warning = second::warned(&fake, next).expect("the same invoice at the same customer");
    assert!(warning.contains("F001") && warning.contains(&format!("voorstel {first} ")));
    assert_eq!(fake.sent().len(), 1);
    fake.answer("POST openpost/wegboeken", json!({"successIds": ["F001"]}));
    assert!(approvals.decide(next, true, now_ms()));
    assert_eq!(fake.ended(next).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 2);
}

#[tokio::test]
async fn a_settlement_warns_for_either_post_in_another_pair() {
    let tool = "openposten_verrekenen";
    let (fake, mut call) = goes_out::example(tool, 0).await;
    let talk = fake.talk().await;
    let first = talk.call(tool, call.clone()).await.id();
    fake.answer("POST openpost/verrekenen", json!({"__cut": true}));
    assert!(fake.state.approvals.decide(first, true, now_ms()));
    assert_eq!(fake.ended(first).await.status, Status::Unknown);
    fake.answer(
        "GET openpost/gridtable/openpost",
        grid(
            &["mutFactuur", "relatieId", "bedrijf", "teOntvangen", "mutNr"],
            json!([
                ["F001", 7, "Jansen", 100, 1],
                ["C001", 7, "Jansen", -100, 2],
                ["F002", 7, "Jansen", 100, 3],
                ["C002", 7, "Jansen", -100, 4]
            ]),
        ),
    );
    call["soort"] = json!("debiteuren");
    for (a, b, same) in [("F001", "C002", "F001"), ("F002", "C001", "C001")] {
        call["posten"][0]["factuur"] = json!(a);
        call["posten"][1]["factuur"] = json!(b);
        let id = talk.call(tool, call.clone()).await.id();
        let warning = second::warned(&fake, id).expect("one invoice was in the earlier pair");
        assert!(warning.contains(same) && warning.contains(&format!("voorstel {first} ")));
    }
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn clearing_history_keeps_the_warning_for_a_partly_sent_series() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    fake.from(
        "POST factuur/mail",
        2,
        json!({"sendCount": 0, "errorCount": 1}),
    );
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    let approvals = &fake.state.approvals;
    assert!(approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Failed);
    assert!(approvals.get(id).unwrap().some_done);
    approvals.clear().unwrap();
    let again = fake.killed_and_started().await;
    let next = again.talk().await.call("factuur_mailen", mail()).await.id();
    let warning = second::warned(&again, next).expect("the first invoice went out");
    assert!(
        warning.contains(&format!("voorstel {id} ")) && warning.contains("gewist"),
        "{warning}"
    );
    let kept = again.state.approvals.get(id).unwrap();
    assert!(kept.record.forgotten);
    assert!(!serde_json::to_string(&kept).unwrap().contains("F00012"));
    approvals.ended_before_for_test(id, 8 * 24 * 60 * 60 * 1000);
    approvals.clear().unwrap();
    assert!(approvals.get(id).is_none());
}

/// Both the history and its backup of a request in flight predate the per-invoice keys.
async fn old_open_posts(tool: &str, path: &str) {
    let (fake, mut call) = goes_out::example(tool, 0).await;
    if tool == "openpost_afboeken" {
        call["bedrag"] = json!(10);
    }
    fake.answer(path, json!({"__cut": true}));
    let first = fake.talk().await.call(tool, call.clone()).await.id();
    assert!(fake.state.approvals.decide(first, true, now_ms()));
    assert_eq!(fake.ended(first).await.status, Status::Unknown);
    fake.state.approvals.save().unwrap();
    let dir = copied(&fake.dir);
    let old = |record: &mut Value| {
        record["version"] = json!("0.17.0");
        record["known"]
            .as_object_mut()
            .unwrap()
            .remove("concerns")
            .unwrap();
    };
    super::folder::changed_history(&dir, |history| {
        history["appVersion"] = json!("0.17.0");
        old(&mut history["records"][0]);
    });
    let folder = Folder::open(&dir).unwrap();
    let sent = folder.all().pop().unwrap().sent.unwrap().unwrap();
    let mut sent = serde_json::to_value(sent).unwrap();
    old(&mut sent);
    folder
        .put_sent(first, &serde_json::from_value(sent).unwrap())
        .unwrap();
    drop(folder);

    let again = fake.started_from(dir).await;
    assert_eq!(again.status(first), Status::Unknown);
    let key = "GET openpost/gridtable/openpost";
    let mut posts = again.answers.lock().unwrap()[key].clone();
    posts["data"][0][5] = json!(90);
    if tool == "openposten_verrekenen" {
        posts["data"][1][5] = json!(-90);
    }
    again.answer(key, posts);
    call["soort"] = json!("debiteuren");
    let next = again.talk().await.call(tool, call).await.id();
    let warning = second::warned(&again, next).expect("the old attempt concerns this invoice");
    assert!(warning.contains("F001") && warning.contains(&format!("voorstel {first} ")));
    if tool == "openposten_verrekenen" {
        assert!(warning.contains("C001"));
    }
    assert_eq!(again.sent().len(), 1);
}

#[tokio::test]
async fn an_old_write_off_still_warns_after_a_restart() {
    old_open_posts("openpost_afboeken", "POST openpost/wegboeken").await;
}

#[tokio::test]
async fn an_old_settlement_still_warns_after_a_restart() {
    old_open_posts("openposten_verrekenen", "POST openpost/verrekenen").await;
}

async fn redirected_bank_file(tool: &str, path: &str) {
    let (fake, mut call) = goes_out::example(tool, 0).await;
    call["map"] = json!(fake.dir);
    if tool == "betaalbestand_maken" {
        call["naar_bank"] = json!(false);
    }
    fake.answer(path, json!({"__status": 302}));
    let id = fake.talk().await.call(tool, call).await.id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let record = fake.ended(id).await;
    assert_eq!(record.status, Status::Unknown);
    assert!(!record.note.unwrap().contains("niet gemaakt"));
}

#[tokio::test]
async fn a_redirect_after_a_payment_file_is_no_refusal() {
    redirected_bank_file("betaalbestand_maken", "POST openpost/export/betaalbestand").await;
}

#[tokio::test]
async fn a_redirect_after_a_collection_file_is_no_refusal() {
    redirected_bank_file("incassobestand_maken", "GET incassobestand/create").await;
}

async fn only_the_first_may_have_gone(fake: Fake, outcome: Status) {
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    let before = fake.state.approvals.get(id).unwrap().known;
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, outcome);
    fake.state.approvals.save().unwrap();
    let dir = copied(&fake.dir);
    if outcome == Status::Unknown {
        // The last update of the backup can fail, leaving the full series there.
        let folder = Folder::open(&dir).unwrap();
        let mut sent = folder.all().pop().unwrap().sent.unwrap().unwrap();
        sent.known = before;
        folder.put_sent(id, &sent).unwrap();
    }
    let again = fake.started_from(dir).await;
    let talk = again.talk().await;
    let mut second_mail = mail();
    second_mail["id"] = json!(13);
    let next = talk.call("factuur_mailen", second_mail).await.id();
    assert!(
        second::warned(&again, next).is_none(),
        "the second mail surely did not go"
    );
    let retry = talk.call("factuur_mailen", mail()).await.id();
    let warning = second::warned(&again, retry).expect("the first mail may have gone");
    assert!(warning.contains(&format!("voorstel {id} ")));
}

#[tokio::test]
async fn a_refused_invoice_in_a_series_does_not_warn() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    fake.from("POST factuur/mail", 2, json!({"__status": 400}));
    only_the_first_may_have_gone(fake, Status::Failed).await;
}

#[tokio::test]
async fn an_untried_invoice_after_a_lost_answer_does_not_warn() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    fake.answer("POST factuur/mail", json!({"__status": 409}));
    only_the_first_may_have_gone(fake, Status::Unknown).await;
}

#[tokio::test]
async fn a_changed_invoice_that_stopped_a_series_does_not_warn() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    fake.meanwhile(
        "POST factuur/mail",
        1,
        "GET factuuritem/griditems 13",
        json!([{"id": 13, "prijs": 900.0}]),
    );
    only_the_first_may_have_gone(fake, Status::Failed).await;
}

#[tokio::test]
async fn a_lost_answer_in_the_middle_keeps_only_the_first_two_warnings() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    fake.answer(
        "GET factuur/14",
        json!({"id": 14, "nummer": "F00014", "relatieId": 3, "totaal": 121.0}),
    );
    fake.answer(
        "GET factuuritem/griditems 14",
        json!([{"id": 14, "prijs": 100.0}]),
    );
    fake.from("POST factuur/mail", 2, json!({"__status": 409}));
    let mut call = bulk();
    call["ids"] = json!([12, 13, 14]);
    let first = fake.talk().await.call("facturen_mailen", call).await.id();
    assert!(fake.state.approvals.decide(first, true, now_ms()));
    assert_eq!(fake.ended(first).await.status, Status::Unknown);
    assert_eq!(fake.sent().len(), 2);
    fake.state.approvals.save().unwrap();
    let again = fake.killed_and_started().await;
    let talk = again.talk().await;
    for invoice in [12, 13, 14] {
        let mut call = mail();
        call["id"] = json!(invoice);
        let id = talk.call("factuur_mailen", call).await.id();
        let warning = second::warned(&again, id);
        assert_eq!(warning.is_some(), invoice != 14, "invoice {invoice}");
        if let Some(warning) = warning {
            assert!(warning.contains(&format!("voorstel {first} ")));
        }
    }
}
