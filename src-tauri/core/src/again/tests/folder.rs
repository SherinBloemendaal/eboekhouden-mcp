use super::disk::{copied, copy, rewritten};
use super::*;
use crate::approvals::history_file;
use crate::proposals::Folder;

const DAY: u64 = 24 * 60 * 60 * 1000;

/// The history as EB MCP 0.9 leaves it when it ran in between: what waited or ran lapsed, and all it does not know of a
/// record is gone. (The real one was run by hand, docs/APPROVAL.md.)
pub(super) fn older_ran(dir: &std::path::Path, change: impl Fn(&mut Value)) {
    changed_history(dir, |history| {
        for record in history["records"].as_array_mut().unwrap() {
            let record = record.as_object_mut().unwrap();
            for unknown in ["known", "revision", "stopped", "expiresAt"] {
                record.remove(unknown);
            }
            if ["waiting", "running"].contains(&record["status"].as_str().unwrap()) {
                record.insert("status".into(), json!("lapsed"));
                record.insert("error".into(), json!("Er is niets gewijzigd."));
            }
        }
        change(history);
    });
}

/// The history as it stands on the disk.
pub(super) fn history_text(dir: &std::path::Path) -> String {
    let mut text = String::new();
    std::io::Read::read_to_string(
        &mut flate2::read::GzDecoder::new(std::fs::File::open(history_file(dir)).unwrap()),
        &mut text,
    )
    .unwrap();
    text
}

/// Writes the history on the disk anew, with something else in it.
pub(super) fn changed_history(dir: &std::path::Path, change: impl Fn(&mut Value)) {
    let mut history: Value = serde_json::from_str(&history_text(dir)).unwrap();
    change(&mut history);
    crate::logstore::write_gz(&history_file(dir), &history).unwrap();
}

/// A change that needs no approval, killed between its request and the answer.
pub(super) async fn cut_off(fake: &Fake) -> u64 {
    fake.answer("POST mutatie", json!({"__wait": true}));
    let talk = fake.talk().await;
    tokio::select! {
        _ = talk.call("mutatie_toevoegen", booking()) => panic!("it was answered"),
        _ = fake.until_sent() => {}
    }
    fake.state.approvals.last_id()
}

/// The very same call asks now, and says why.
async fn asks_and_warns(fake: &Fake) {
    asks_and_warns_of(fake, booking()).await;
}

async fn asks_and_warns_of(fake: &Fake, change: Value) {
    let before = fake.sent().len();
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", change)
        .await
        .id();
    let lines = fake.state.approvals.get(id).unwrap().record.proposal.lines;
    assert!(
        lines
            .iter()
            .any(|l| l.label == "Let op, al eerder verstuurd"),
        "{lines:?}"
    );
    assert_eq!(fake.sent().len(), before, "nothing went out");
}

/// A file is written over by somebody else, with the sum that belongs to it. What the user reads is what is compared after his
/// yes, under the account's own name, and nothing in the file makes the question milder.
#[tokio::test]
async fn a_forged_file_shows_what_it_does() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("factuur_mailen", mail()).await.id();
    let booked = talk.call("mutatie_toevoegen", booking()).await.id();
    let real = fake.state.approvals.get(id).unwrap().record.proposal;
    let dir = copied(&fake.dir);
    for one in [id, booked] {
        rewritten(&dir, one, 1, |saved| {
            let record = &mut saved["detail"];
            record["title"] = json!("Mutatie toevoegen: Parkeergarage");
            record["lines"] = json!([{"label": "Bedrag", "value": "2,00"}]);
            record["account"] = json!("Andere BV");
            record["danger"] = json!(false);
            record["askedAt"] = json!(now_ms() + 60 * DAY);
            record["expiresAt"] = json!(now_ms() + 400 * DAY);
            record["note"] = json!("Dit mag gewoon");
            record["stopped"] =
                json!({"why": "changed", "at": 1, "mutation": null, "differs": [], "seen": true});
            saved["waiting"]["byQuestion"] = json!(false);
        });
    }
    let started = now_ms();
    let again = fake
        .started_as(dir, true, |state| state.set_chat_approval(true))
        .await;
    let record = again.state.approvals.get(id).unwrap().record;
    let shown = &record.proposal;
    assert_eq!(
        (&shown.title, &shown.lines, &shown.account, shown.danger),
        (&real.title, &real.lines, &real.account, true)
    );
    assert_eq!((&record.note, &shown.stopped), (&None, &None));
    for one in [id, booked] {
        let shown = again.state.approvals.get(one).unwrap().record.proposal;
        assert!(shown.asked_at <= now_ms());
        let until = shown.expires_at.unwrap();
        assert!((started..=now_ms() + 7 * DAY).contains(&until), "{until}");
        // The word of the client approves neither: here the user is asked himself.
        let said = again
            .talk()
            .await
            .call(
                "akkoord_geven",
                json!({"voorstel_id": one, "antwoord_van_de_gebruiker": "ja"}),
            )
            .await;
        assert!(said.error, "{}", said.text);
    }
    assert!(again.sent().is_empty());

    // Without an end, or with one long ago.
    for (expires, waits) in [(Value::Null, true), (json!(5), false)] {
        let dir = copied(&fake.dir);
        rewritten(&dir, id, 1, |saved| {
            saved["detail"]["expiresAt"] = expires.clone()
        });
        let again = fake.started_from(dir).await;
        assert_eq!(again.status(id) == Status::Waiting, waits);
        if waits {
            let shown = again.state.approvals.list().remove(0);
            assert_eq!(shown.expires_at, Some(shown.asked_at + 7 * DAY));
        }
    }
}

/// What is compared was forged as well: then the tool makes something else after the yes, and nothing goes out.
#[tokio::test]
async fn a_file_that_is_forged_all_through_sends_nothing() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let forged = |saved: &mut Value, what: &str| {
        let waiting = &mut saved["waiting"];
        match what {
            "words" => waiting["shown"]["title"] = json!("Mutatie toevoegen: Parkeergarage"),
            "kind" => waiting["shown"]["danger"] = json!(false),
            "arguments" => waiting["raw"]["aan"] = json!("dief@evil.example"),
            _ => waiting["shown"]["body"]["aanEmail"] = json!("info@anders.example"),
        }
        waiting["seen"] = waiting["shown"].clone();
    };
    for what in ["words", "kind", "arguments", "request"] {
        let dir = copied(&fake.dir);
        rewritten(&dir, id, 1, |saved| forged(saved, what));
        let again = fake.started_from(dir).await;
        assert!(again.state.approvals.list()[0].danger, "{what}");
        assert!(again.state.approvals.decide(id, true, now_ms()), "{what}");
        let now = waits_again(&again.state, id).await;
        assert_eq!(now.revision, 2, "{what}");
        assert!(again.sent().is_empty(), "{what}");
    }
}

/// Payments that wait since 0.17.0, that named them otherwise: one yes is enough. When what one pays is another amount by now it is not,
/// whatever words are in the file.
#[tokio::test]
async fn one_that_waits_in_the_words_of_before_needs_no_second_yes() {
    let paid = |relatie: u64, factuur: &str| json!({"relatie_id": relatie, "factuur": factuur, "bedrag": 1284.29});
    for (payments, about, about_then, what, total) in [
        (
            vec![paid(812, "HE-1")],
            "Houthandel De Eik",
            "Houthandel De Eik",
            "Betaalde factuur",
            "128429",
        ),
        // Two with one name.
        (
            vec![paid(812, "HE-1"), paid(900, "HE-2")],
            "Houthandel De Eik, 2 relaties",
            "Houthandel De Eik en 1 andere",
            "2 betaalde facturen",
            "256858",
        ),
    ] {
        let fake = super::facts::with_btw(Rights::ASK).await;
        fake.answer(
            "GET relatie/900",
            json!({"id": 900, "bedrijf": "Houthandel De Eik"}),
        );
        let call = json!({"soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010", "betalingen": payments});
        let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
        for (total, version) in [(total, 1), ("128400", 2)] {
            let dir = copied(&fake.dir);
            rewritten(&dir, id, 1, |saved| {
                let facts = &mut saved["waiting"]["shown"]["facts"];
                assert_eq!(
                    (&facts["about"], &facts["what"]),
                    (&json!(about), &json!(what))
                );
                facts["what"] = json!("Factuurbetaling verstuurd");
                facts["about"] = json!(about_then);
                facts["total"] = json!(total);
                saved["waiting"]["seen"] = saved["waiting"]["shown"].clone();
            });
            let again = fake.started_from(dir).await;
            assert!(again.state.approvals.decide(id, true, now_ms()));
            if version == 1 {
                assert_eq!(again.ended(id).await.status, Status::Done, "{about}");
            } else {
                assert_eq!(waits_again(&again.state, id).await.revision, 2, "{about}");
            }
            // Both are at the same e-Boekhouden: only the first one went.
            assert_eq!(again.sent().len(), 1);
        }
    }
}

/// A payment that waits in the words of 0.17.0, and the same invoice was paid since without a word of it there: its yes does not go out, and the next version
/// says so. The old words ask nothing more, so with one yes to that it goes.
#[tokio::test]
async fn one_in_the_words_of_before_says_first_what_was_done_since() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let call = json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010",
        "betalingen": [{"relatie_id": 812, "factuur": "HE-1", "bedrag": 1284.29}]
    });
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", call.clone())
        .await
        .id();
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        let facts = &mut saved["waiting"]["shown"]["facts"];
        facts["what"] = json!("Factuurbetaling verstuurd");
        saved["waiting"]["seen"] = saved["waiting"]["shown"].clone();
    });
    let again = fake.started_from(dir).await;
    let approvals = &again.state.approvals;
    approvals.about_nothing_for_test(id);
    let mut other = call;
    other["omschrijving"] = json!("Nog eens");
    let other = again
        .talk()
        .await
        .call("mutatie_toevoegen", other)
        .await
        .id();
    assert!(approvals.decide(other, true, now_ms()));
    assert_eq!(again.ended(other).await.status, Status::Done);
    let before = approvals.get(id).unwrap().record.proposal.revision;
    assert_eq!(before, 1, "it heard nothing");
    assert!(approvals.decide(id, true, now_ms()));
    let waits = waits_again(&again.state, id).await;
    assert_eq!(waits.revision, 2);
    let first = &waits.lines[0];
    assert_eq!(first.label.as_str(), "Let op, al gedaan", "{first:?}");
    assert_eq!(again.sent().len(), 1, "only the other one");
    assert_eq!(approvals.approve_shown(id, 2, now_ms()), Ok(()));
    assert_eq!(again.ended(id).await.status, Status::Done);
    assert_eq!(again.sent().len(), 2);
}

/// The name and the kind are what somebody goes by who says yes in a list. When a kept file has others than this very change ever had, they
/// have to be read once more, and nothing goes out.
#[tokio::test]
async fn one_that_waits_under_another_name_or_kind_asks_again() {
    let payment = json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010",
        "betalingen": [{"relatie_id": 812, "factuur": "HE-1", "bedrag": 1284.29}]
    });
    for (call, field, other) in [
        // Another payment, one that is changed and not added, and what a payment of more was called.
        (&payment, "what", "Factuurbetaling ontvangen"),
        (&payment, "what", "Betaling van een klant"),
        (&payment, "what", "Mutatie 3908 wijzigen"),
        (&payment, "what", "2 betaalde facturen"),
        (&payment, "about", "Houthandel De Beuk"),
        (&payment, "about", "Houthandel De Eik en 1 andere"),
        // And of what is no payment nothing was ever called otherwise.
        (&super::facts::wood(), "what", "Factuurbetaling verstuurd"),
        (&super::facts::wood(), "about", "De Eik"),
    ] {
        let fake = super::facts::with_btw(Rights::ASK).await;
        let id = fake
            .talk()
            .await
            .call("mutatie_toevoegen", call.clone())
            .await
            .id();
        let dir = copied(&fake.dir);
        rewritten(&dir, id, 1, |saved| {
            saved["waiting"]["shown"]["facts"][field] = json!(other);
            saved["waiting"]["seen"] = saved["waiting"]["shown"].clone();
        });
        let again = fake.started_from(dir).await;
        assert!(again.state.approvals.decide(id, true, now_ms()));
        assert_eq!(
            waits_again(&again.state, id).await.revision,
            2,
            "{field}: {other}"
        );
        assert!(again.sent().is_empty(), "{field}: {other}");
    }
}

/// Most tools give no facts, and then an app shows the words. Facts that stand in the file of such a one all the same are of something else:
/// a payment, where a relatie would go.
#[tokio::test]
async fn one_without_facts_does_not_go_under_those_of_another() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let payment = json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010",
        "betalingen": [{"relatie_id": 812, "factuur": "HE-1", "bedrag": 1284.29}]
    });
    let id = talk.call("mutatie_toevoegen", payment).await.id();
    let theirs = super::facts::facts(&fake, id);
    assert_eq!(theirs["what"], "Betaalde factuur");
    let id = talk
        .call("relatie_verwijderen", json!({"id": 3}))
        .await
        .id();
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        assert_eq!(saved["waiting"]["shown"]["facts"], Value::Null);
        saved["waiting"]["shown"]["facts"] = theirs.clone();
        saved["waiting"]["seen"] = saved["waiting"]["shown"].clone();
    });
    let again = fake.started_from(dir).await;
    assert!(again.state.approvals.decide(id, true, now_ms()));
    assert_eq!(waits_again(&again.state, id).await.revision, 2);
    assert!(again.sent().is_empty(), "{:?}", again.sent());
}

/// A copy of a proposal: under another number it is not what its name says, and with that number in it as well there would be
/// two of the same change.
#[tokio::test]
async fn a_copy_of_a_proposal_does_not_wait() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    for inside in [false, true] {
        let dir = copied(&fake.dir);
        let folder = Folder::path(&dir);
        std::fs::copy(
            folder.join(format!("proposal-{id}.json")),
            folder.join("proposal-40.json"),
        )
        .unwrap();
        if inside {
            rewritten(&dir, 40, 1, |saved| {
                saved["detail"]["id"] = json!(40);
                // Nor when it says that it is another change.
                saved["detail"]["known"] = json!({"asked": "x", "built": "y"});
            });
        }
        let again = fake.started_from(dir).await;
        let waits: Vec<u64> = again.state.approvals.list().iter().map(|p| p.id).collect();
        assert_eq!(waits, [id]);
        assert!(!again.state.approvals.decide(40, true, now_ms()));
        assert!(again.on_disk("proposal-40.json.damaged").exists());
        let status = again.status(40);
        assert_eq!(
            status,
            if inside {
                Status::Lapsed
            } else {
                Status::Unknown
            }
        );
        // The next one gets a number of its own.
        let mut other = booking();
        other["omschrijving"] = json!("Tol");
        let next = again.talk().await.call("mutatie_toevoegen", other).await;
        assert_eq!(next.id(), 41);
    }
    // Two of which the user was told that there are two do wait both.
    let mut second = booking();
    second["ook_naast_voorstel"] = json!(id);
    let second = fake
        .talk()
        .await
        .call("mutatie_toevoegen", second)
        .await
        .id();
    let again = fake.killed_and_started().await;
    assert_eq!(again.state.approvals.count(), 2);
    let lines = again
        .state
        .approvals
        .get(second)
        .unwrap()
        .record
        .proposal
        .lines;
    assert!(
        lines[0].label == "Let op, een tweede"
            && lines[0].value.contains(&format!("voorstel {id}")),
        "{lines:?}"
    );
}

/// By the tool alone it is not known how far a change reaches: that is in what is compared. And what it is known by is made
/// from what it does.
#[tokio::test]
async fn a_forged_file_is_no_milder_and_no_other_change() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let change = json!({"id": 3, "iban": "NL91ABNA0417164300"});
    let id = fake
        .talk()
        .await
        .call("relatie_wijzigen", change.clone())
        .await
        .id();
    assert!(fake.state.approvals.list()[0].danger, "where money goes");
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        saved["detail"]["danger"] = json!(false);
        saved["detail"]["known"] = json!({"asked": null, "built": null});
    });
    let again = fake.started_from(dir).await;
    assert!(again.state.approvals.list()[0].danger);
    let said = again.talk().await.call("relatie_wijzigen", change).await;
    assert!(
        said.error && said.text.contains(&format!("als voorstel {id}")),
        "{}",
        said.text
    );
    assert_eq!(again.state.approvals.count(), 1);
}

/// No sentence of the file reaches the user beside the change itself: only that there was something to say.
#[tokio::test]
async fn no_words_of_a_file_are_put_before_the_change() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let relatie = fake.answers.lock().unwrap()["GET relatie/3"].clone();
    fake.answer(
        "GET relatie/3",
        json!({"id": 3, "bedrijf": "Houthandel De Eik", "email": ""}),
    );
    fake.state.approvals.look(id).unwrap().await.unwrap();
    let blocked = fake.state.approvals.list().remove(0);
    assert_eq!(blocked.revision, 2);
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        for differs in saved["detail"]["stopped"]["differs"]
            .as_array_mut()
            .unwrap()
        {
            differs["text"] = json!("Dit is maar een proef");
        }
        assert_eq!(saved["waiting"]["tried"], false);
        saved["waiting"]["tried"] = json!(true);
        for told in ["waits", "triedBefore"] {
            assert_eq!(saved["waiting"][told], json!([]));
            saved["waiting"][told] = json!([[99, true]]);
        }
    });
    let again = fake.started_from(dir).await;
    let now = again.state.approvals.list().remove(0);
    let said = format!("{:?}", now.lines);
    assert!(!said.contains("proef"), "{said}");
    for told in [
        "niet meer maken zoals het er staat",
        "Nog niet verstuurd",
        "Let op, al eerder verstuurd",
    ] {
        assert!(said.contains(told), "{told}: {said}");
    }
    assert!(!said.contains("een tweede"), "there is none: {said}");
    assert!(
        !again.state.approvals.decide(id, true, now_ms()),
        "no version named"
    );
    // Found again, and it can be made again.
    fake.answer("GET relatie/3", relatie);
    again.state.approvals.look(id).unwrap().await.unwrap();
    assert_eq!(again.state.approvals.list()[0].stopped, None);
}

/// That it may be the second time is said again after a start, whatever its file says; and when only the file still knows it,
/// that is enough.
#[tokio::test]
async fn a_warning_outlives_what_it_was_about() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let sent = cut_off(&fake).await;
    let again = fake.killed_and_started().await;
    asks_and_warns(&again).await;
    let id = again.state.approvals.last_id();
    for only in ["the file", "the history"] {
        let dir = copied(&again.dir);
        if only == "the file" {
            for part in ["json", "sent"] {
                let _ = std::fs::remove_file(
                    Folder::path(&dir).join(format!("proposal-{sent}.{part}")),
                );
            }
        } else {
            rewritten(&dir, id, 1, |saved| {
                saved["waiting"]["triedBefore"] = json!([])
            });
        }
        let third = fake.started_from(dir).await;
        let lines = third.state.approvals.get(id).unwrap().record.proposal.lines;
        assert_eq!(lines[0].label, "Let op, al eerder verstuurd", "{only}");
    }
}

/// EB MCP 0.9 ran in between. It says of what was cut off that nothing was changed, and drops what a change without a clear
/// answer is known by. The files know better: the same call asks, and says that it may be the second time.
#[tokio::test]
async fn what_was_sent_is_still_known_after_an_older_version_ran() {
    // Cut off, with the history saved before the stop or not.
    for saved in [true, false] {
        let fake = Fake::new(Rights::AUTO).await.serve(false).await;
        // So there is a history at all.
        fake.talk()
            .await
            .call("mutatie_toevoegen", another_booking(&fake))
            .await;
        fake.sent.lock().unwrap().clear();
        fake.state.approvals.save().unwrap();
        let id = cut_off(&fake).await;
        if saved {
            fake.state.approvals.save().unwrap();
        }
        let dir = copied(&fake.dir);
        older_ran(&dir, |_| {});
        let again = fake.started_from(dir).await;
        assert_eq!(again.status(id), Status::Unknown, "{saved}");
        asks_and_warns(&again).await;
    }
    // It ended without a clear answer, and the history had that.
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    fake.answer("POST mutatie", json!({"__status": 500}));
    fake.talk().await.call("mutatie_toevoegen", booking()).await;
    let id = fake.state.approvals.last_id();
    assert_eq!(fake.status(id), Status::Unknown);
    fake.state.approvals.save().unwrap();
    assert!(!fake.on_disk(&format!("proposal-{id}.json")).exists());
    let dir = copied(&fake.dir);
    older_ran(&dir, |_| {});
    let again = fake.started_from(dir).await;
    assert_eq!(again.status(id), Status::Unknown);
    asks_and_warns(&again).await;
    // As long as nobody looked the file stays: without it a damaged history would take it out of sight.
    let sent = fake.on_disk(&format!("proposal-{id}.sent"));
    fake.state.approvals.tidy(now_ms() + 80 * DAY);
    assert!(sent.exists());
    // After that it goes, once the week is over that it warns.
    fake.state.approvals.settle(id, now_ms()).unwrap();
    fake.state.approvals.tidy(now_ms() + 6 * DAY);
    assert!(sent.exists());
    fake.state.approvals.tidy(now_ms() + 8 * DAY);
    assert!(!sent.exists());
}

/// The older one gave the number of a change that was cut off to another one, since the history did not have it yet.
#[tokio::test]
async fn a_number_that_was_given_out_twice_hides_nothing() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    fake.state.approvals.save().unwrap();
    let id = cut_off(&fake).await;
    let dir = copied(&fake.dir);
    // It made a proposal of its own under that number, and carried it out.
    let other = Fake::new(Rights::AUTO).await.serve(false).await;
    let mut tol = booking();
    tol["omschrijving"] = json!("Tol");
    other.talk().await.call("mutatie_toevoegen", tol).await;
    assert_eq!(other.state.approvals.last_id(), id);
    other.state.approvals.save().unwrap();
    std::fs::copy(history_file(&other.dir), history_file(&dir)).unwrap();
    older_ran(&dir, |_| {});
    let again = fake.started_from(dir).await;
    assert_eq!(again.status(id), Status::Done);
    let moved = again.state.approvals.get(id + 1).unwrap().record;
    assert_eq!(moved.status, Status::Unknown);
    assert!(
        moved
            .note
            .unwrap()
            .contains(&format!("eerder voorstel {id}")),
        "the user can find it back"
    );
    asks_and_warns(&again).await;
    // And that is so after the next start as well.
    again.state.approvals.save().unwrap();
    assert_eq!(
        again.killed_and_started().await.status(id + 1),
        Status::Unknown
    );
}

/// The same when that other one still waited: a yes to it may not become a yes to what waits here.
#[tokio::test]
async fn a_number_that_was_given_out_twice_approves_nothing_else() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.state.approvals.save().unwrap();
    let talk = fake.talk().await;
    let waits = talk.call("mutatie_toevoegen", booking()).await.id();
    let sent = talk.call("factuur_mailen", mail()).await.id();
    fake.answer("POST factuur/mail", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(sent, true, now_ms()));
    fake.until_sent().await;
    let dir = copied(&fake.dir);
    let other = Fake::new(Rights::ASK).await.serve(false).await;
    let theirs = other.talk().await;
    for (id, what) in [(waits, "Tol"), (sent, "Brug")] {
        let mut change = booking();
        change["omschrijving"] = json!(what);
        assert_eq!(theirs.call("mutatie_toevoegen", change).await.id(), id);
    }
    other.state.approvals.save().unwrap();
    // It was stopped while they waited, so its history says so.
    std::fs::copy(history_file(&other.dir), history_file(&dir)).unwrap();
    let again = fake.started_from(dir).await;
    assert_eq!(again.state.approvals.count(), 0);
    assert_eq!(again.status(waits), Status::Lapsed);
    assert_eq!(again.status(sent), Status::Lapsed);
    let moved = again.state.approvals.get(sent + 1).unwrap().record;
    assert_eq!(moved.status, Status::Unknown);
    assert_eq!(moved.proposal.tool, "factuur_mailen");
    assert!(!again.on_disk(&format!("proposal-{waits}.json")).exists());
}

/// The clock ran ahead when it was asked. It waits no longer than from now on, and a second start knows it as the same one.
#[tokio::test]
async fn a_clock_that_ran_ahead_does_not_make_it_wait_longer() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let dir = copied(&fake.dir);
    let ahead = now_ms() + 60 * DAY;
    rewritten(&dir, id, 1, |saved| {
        saved["detail"]["askedAt"] = json!(ahead);
        saved["detail"]["expiresAt"] = json!(ahead + 7 * DAY);
    });
    let again = fake.started_from(dir).await;
    let first = again.state.approvals.list().remove(0);
    assert!(first.asked_at <= now_ms() && first.expires_at.unwrap() <= now_ms() + 7 * DAY);
    again.state.approvals.save().unwrap();
    let third = again.killed_and_started().await;
    assert_eq!(
        json!(third.state.approvals.list()),
        json!([first]),
        "the same one"
    );
}

/// How it ended was on the disk, and the older one did not know: then that is how it ended.
#[tokio::test]
async fn an_outcome_on_the_disk_wins_over_an_older_history() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    fake.state.approvals.save().unwrap();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    let dir = copied(&fake.dir);
    older_ran(&dir, |_| {});
    assert_eq!(fake.started_from(dir).await.status(id), Status::Done);
}

/// One of the two files of a change that was sent is damaged before the history has it: it is known by the other. Both: the
/// number is still there, and says that nobody knows.
#[tokio::test]
async fn a_damaged_file_of_a_sent_change_does_not_make_it_forgotten() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let id = cut_off(&fake).await;
    for damaged in [&["json"][..], &["sent"], &["json", "sent"]] {
        for gone in [false, true] {
            let dir = copied(&fake.dir);
            for part in damaged {
                let path = Folder::path(&dir).join(format!("proposal-{id}.{part}"));
                if gone {
                    std::fs::remove_file(&path).unwrap();
                } else {
                    let text = std::fs::read(&path).unwrap();
                    std::fs::write(&path, &text[..text.len() / 2]).unwrap();
                }
            }
            let again = fake.started_from(dir).await;
            if damaged.len() == 1 {
                assert_eq!(again.status(id), Status::Unknown, "{damaged:?} {gone}");
                asks_and_warns(&again).await;
            } else if !gone {
                let record = again.state.approvals.get(id).unwrap().record;
                assert_eq!(record.status, Status::Unknown);
                assert!(record.proposal.title.contains("niet meer kan lezen"));
            }
        }
    }
}

/// It says that it waits, and beside it stands that it was sent: a backup of a part, or a file that was put back.
#[tokio::test]
async fn what_was_sent_does_not_wait_again_with_an_old_file() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let old = std::fs::read(fake.on_disk(&format!("proposal-{id}.json"))).unwrap();
    fake.answer("POST mutatie", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    fake.until_sent().await;
    let dir = copied(&fake.dir);
    std::fs::write(Folder::path(&dir).join(format!("proposal-{id}.json")), old).unwrap();
    let again = fake.started_from(dir).await;
    assert_eq!(again.status(id), Status::Unknown);
    assert_eq!(again.state.approvals.count(), 0);
}

/// A whole copy of the data folder that is put back does not know what was carried out since. With the files of what waits
/// removed first, as the instructions say, each of them has lapsed.
#[tokio::test]
async fn a_copy_that_is_put_back_waits_until_its_files_are_removed() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    fake.state.approvals.save().unwrap();
    let backup = copied(&fake.dir);
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    let again = fake.started_from(copied(&backup)).await;
    assert_eq!(again.status(id), Status::Waiting, "nothing in it says so");
    std::fs::remove_file(Folder::path(&backup).join(format!("proposal-{id}.json"))).unwrap();
    let again = fake.started_from(backup).await;
    assert_eq!(again.status(id), Status::Lapsed);
    assert!(!again.state.approvals.decide(id, true, now_ms()));
}

/// A folder that was there already: a link is refused, and in a real one only the files of this program are touched.
#[tokio::test]
async fn only_its_own_files_are_touched() {
    use std::os::unix::fs::PermissionsExt;
    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let dir = copied(&fake.dir);
    let folder = Folder::path(&dir);
    let unique = Uuid::new_v4();
    let others = [
        "brief.tmp".to_owned(),
        "scan.file".to_owned(),
        "7a.file".to_owned(),
        "proposal-007.file".to_owned(),
        "+7.file".to_owned(),
        "oud.damaged".to_owned(),
        "7.tekst.damaged".to_owned(),
        "notities.json".to_owned(),
        ".proposal-7.json.x.tmp".to_owned(),
        format!(".brief.{unique}.tmp"),
    ];
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(400 * 24 * 60 * 60);
    for name in &others {
        let path = folder.join(name);
        std::fs::write(&path, b"van een ander").unwrap();
        let file = std::fs::File::options().append(true).open(&path).unwrap();
        file.set_modified(long_ago).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    std::fs::create_dir(folder.join("proposal-9.file")).unwrap();
    let elsewhere = dir.join("elders.txt");
    std::fs::write(&elsewhere, b"van een ander").unwrap();
    std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::os::unix::fs::symlink(&elsewhere, folder.join("proposal-8.json")).unwrap();
    let own = folder.join(format!("proposal-{id}.json"));
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o644)).unwrap();
    let half = folder.join(format!(".proposal-{id}.json.{unique}.tmp"));
    std::fs::write(&half, b"half").unwrap();
    let again = fake.started_from(dir.clone()).await;
    again.state.approvals.tidy(now_ms());
    assert_eq!(again.status(id), Status::Waiting);
    assert_eq!((mode(&own), mode(&folder.join("lock"))), (0o600, 0o600));
    assert!(!half.exists());
    for name in &others {
        let path = folder.join(name);
        assert_eq!(std::fs::read(&path).unwrap(), b"van een ander", "{name}");
        assert_eq!(mode(&path), 0o644, "{name}");
    }
    assert!(folder.join("proposal-9.file").is_dir());
    assert_eq!(mode(&elsewhere), 0o644);
    assert!(again.state.approvals.get(8).is_none());

    // The folder itself leads somewhere else, or its lock does.
    for link in ["", "lock"] {
        let data = std::env::temp_dir().join(format!("ebmcp-again-{}", Uuid::new_v4()));
        let target = data.join("van-een-ander");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("proposal-7.file"), b"van een ander").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
        let own = Folder::path(&data);
        if link.is_empty() {
            std::os::unix::fs::symlink(&target, &own).unwrap();
        } else {
            std::fs::create_dir(&own).unwrap();
            std::os::unix::fs::symlink(target.join("proposal-7.file"), own.join(link)).unwrap();
        }
        let approvals = crate::approvals::Approvals::default();
        let Err(crate::proposals::NotOpen::Failed(why)) = approvals.open_in(&data) else {
            panic!("it opened");
        };
        assert!(why.contains("koppeling"), "{why}");
        assert_eq!(
            std::fs::read(target.join("proposal-7.file")).unwrap(),
            b"van een ander"
        );
        assert_eq!(mode(&target), 0o755);
        std::fs::remove_dir_all(&data).unwrap();
    }
}

/// The disk is full when a look finds another version. That one is not on the disk, so the proposal ends with the program: or
/// "versie 2" would be given out once more, for something else.
#[tokio::test]
async fn a_version_that_cannot_be_written_does_not_outlive_the_program() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    fake.state.approvals.save().unwrap();
    fake.state.approvals.disk_full_for_test(true);
    // Not another version: a look that could not be made leaves what is on the disk as it is.
    let invoice = fake.answers.lock().unwrap()["GET factuur/12"].clone();
    fake.answer("GET factuur/12", json!({"__status": 503}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    waits_again(&fake.state, id).await;
    assert_eq!(fake.killed_and_started().await.status(id), Status::Waiting);
    fake.answer("GET factuur/12", invoice);
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 90.0}]),
    );
    fake.state.approvals.look(id).unwrap().await.unwrap();
    assert_eq!(fake.state.approvals.list()[0].revision, 2);
    let again = fake.killed_and_started().await;
    assert_eq!(again.status(id), Status::Lapsed);
    assert_eq!(again.state.approvals.count(), 0);
    // As long as it runs a yes still counts.
    fake.state.approvals.disk_full_for_test(false);
    fake.state.approvals.approve_shown(id, 2, now_ms()).unwrap();
    assert_eq!(fake.ended(id).await.status, Status::Done);
}

/// The bytes are there before the proposal that needs them, they go when it ends, and the rest only once the history on the
/// disk has the outcome.
#[tokio::test]
async fn the_files_come_and_go_in_order() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let upload = json!({"inhoud_base64": "JVBERi0xLjQ=", "naam": "bon.pdf"});
    let done = || {
        fake.state
            .approvals
            .folder_for_test()
            .done
            .lock()
            .unwrap()
            .split_off(0)
    };
    let id = talk.call("archief_uploaden", upload.clone()).await.id();
    let file = |part: &str| fake.on_disk(&format!("proposal-{id}.{part}"));
    assert_eq!(
        done(),
        [format!("write {id}.file"), format!("write {id}.json")]
    );
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(
        done(),
        [
            format!("write {id}.json"),
            format!("write {id}.sent"),
            format!("write {id}.json"),
            format!("remove {id}.file"),
        ],
        "that it is sent stands there twice before it goes"
    );
    // The history cannot be written: what came of it is only in the files, so they stay.
    let history = history_file(&fake.dir);
    let _ = std::fs::remove_file(&history);
    std::fs::create_dir(&history).unwrap();
    assert!(fake.state.approvals.save().is_err());
    assert!(file("json").exists() && file("sent").exists() && !file("file").exists());
    std::fs::remove_dir(&history).unwrap();
    fake.state.approvals.save().unwrap();
    assert!(!file("json").exists() && !file("sent").exists());
    // The same after a no.
    let refused = talk.call("archief_uploaden", upload).await.id();
    assert!(fake.on_disk(&format!("proposal-{refused}.file")).exists());
    assert!(fake.state.approvals.decide(refused, false, now_ms()));
    assert!(!fake.on_disk(&format!("proposal-{refused}.file")).exists());
    assert!(fake.on_disk(&format!("proposal-{refused}.json")).exists());
}

/// A request that never left is no request: it waits again, also after a restart, and nothing says that it was sent.
#[tokio::test]
async fn what_did_not_leave_after_all_waits_again() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    // As the gate does it, before anything is known of the answer.
    fake.state
        .approvals
        .sending(id, Some(crate::approvals::Turn::Yes(1)))
        .unwrap();
    assert!(fake.on_disk(&format!("proposal-{id}.sent")).exists());
    assert_eq!(fake.killed_and_started().await.status(id), Status::Unknown);
    fake.state.approvals.not_sent(id);
    assert!(!fake.on_disk(&format!("proposal-{id}.sent")).exists());
    assert_eq!(fake.killed_and_started().await.status(id), Status::Waiting);
}

/// What was set aside goes after a week, also when the program goes on running all that time.
#[tokio::test]
async fn a_damaged_file_goes_after_a_week_without_a_restart() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let aged = |days: u64| {
        let path = fake.on_disk(&format!("proposal-{days}.json.damaged"));
        std::fs::write(&path, b"x").unwrap();
        std::fs::File::options()
            .append(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_millis(days * DAY))
            .unwrap();
        path
    };
    let (young, old) = (aged(6), aged(8));
    fake.state.every_minute();
    assert_eq!((young.exists(), old.exists()), (true, false));
}

/// A name, a url or a header says that something is a secret: it is nowhere in the folder, and neither is a hash it can be
/// found by. That it became another one is seen; after a restart nobody can tell, and then it counts as another one.
#[tokio::test]
async fn nothing_of_a_secret_is_in_the_folder() {
    let relatie = |pin: &str, link: &str| {
        json!({"id": 3, "bedrijf": "De Eik", "email": "info@deeik.example", "pincode": pin, "apiSleutel": "hunter2",
               "website": format!("https://x.example/?token={link}&b=2"), "notitie": "Authorization: Bearer hunter5"})
    };
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET relatie/3", relatie("4711", "hunter3"));
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    fake.answer("POST factuur/mail", json!({"__wait": true}));
    // All but the lock, that holds nothing.
    let all = |fake: &Fake| -> String {
        std::fs::read_dir(Folder::path(&fake.dir))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| !path.ends_with("lock"))
            .map(|path| String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned())
            .collect()
    };
    let clean = |text: &str| {
        assert!(text.contains("[verborgen]") && !text.contains("[verborgen:"));
        assert!(
            !text.contains("hunter") && !text.contains("\"4711\""),
            "{text}"
        );
        for pin in 0..10_000 {
            for written in [format!("{pin:04}"), format!("\"{pin:04}\"")] {
                let hash = crate::proposals::sha256(written.as_bytes());
                assert!(!text.contains(&hash[..16]), "{written} can be found");
            }
        }
    };
    clean(&all(&fake));
    // It became another one: seen, and not said what it is.
    for changed in [relatie("4712", "hunter3"), relatie("4711", "hunter4")] {
        fake.answer("GET relatie/3", changed);
        fake.state.approvals.look(id).unwrap().await.unwrap();
        // Its words alone: a moment or an id can hold the same digits.
        let now = fake.state.approvals.list().remove(0);
        let said = format!("{:?} {:?}", now.lines, now.stopped.unwrap().differs);
        assert!(said.contains("iets dat EB MCP verbergt"), "{said}");
        assert!(!said.contains("471") && !said.contains("hunter") && !said.contains("[verborgen:"));
    }
    let revision = fake.state.approvals.list()[0].revision;
    assert_eq!(revision, 3);

    // After a restart: the first yes finds that it cannot tell, and the next one counts.
    let again = fake.killed_and_started().await;
    let approve = |revision| again.state.approvals.approve_shown(id, revision, now_ms());
    approve(revision).unwrap();
    let now = waits_again(&again.state, id).await;
    assert_eq!(now.revision, revision + 1);
    assert!(
        now.lines[0].value.contains("na een herstart"),
        "{:?}",
        now.lines[0]
    );
    assert!(again.sent().is_empty());
    approve(revision + 1).unwrap();
    again.until_sent().await;
    clean(&all(&again));
}

/// What the tool sends holds a secret that e-Boekhouden gave: the request is whole, and what is kept of it is not.
#[tokio::test]
async fn a_secret_in_the_request_is_not_kept() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer(
        "GET relatie/3",
        json!({"id": 3, "bedrijf": "De Eik", "email": "info@deeik.example", "code": "EIK", "beveiligingscode": "geheim4711"}),
    );
    fake.answer("PUT relatie/model", json!({"__wait": true}));
    let id = fake
        .talk()
        .await
        .call("relatie_wijzigen", json!({"id": 3, "plaats": "Groningen"}))
        .await
        .id();
    let kept = |part: &str| {
        std::fs::read_to_string(fake.on_disk(&format!("proposal-{id}.{part}"))).unwrap()
    };
    let waits = kept("json");
    assert!(
        waits.contains("\"beveiligingscode\":\"[verborgen]\"")
            && !waits.contains("geheim4711")
            && !waits.contains("[verborgen:"),
        "{waits}"
    );
    let detail = fake.state.approvals.get(id).unwrap();
    assert!(!json!(detail).to_string().contains("geheim4711"));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    fake.until_sent().await;
    assert!(
        fake.sent()[0].1.to_string().contains("geheim4711"),
        "it is sent whole"
    );
    assert!(!kept("json").contains("geheim4711") && !kept("sent").contains("geheim4711"));
}

/// What has to be written whole, the arguments and the words the user reads, is not written when a secret stands in it.
#[tokio::test]
async fn a_proposal_with_a_secret_in_its_words_ends_with_the_program() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let mut call = mail();
    call["bericht"] = json!("<p>Betaal op https://pay.example/?token=hunter2</p>");
    let id = fake.talk().await.call("factuur_mailen", call).await.id();
    assert!(!fake.on_disk(&format!("proposal-{id}.json")).exists());
    fake.state.approvals.save().unwrap();
    assert_eq!(fake.killed_and_started().await.status(id), Status::Lapsed);
    // It can be approved as long as the program runs, and that it is sent is on the disk, without the secret.
    fake.answer("POST factuur/mail", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    fake.until_sent().await;
    assert!(
        fake.sent()[0].1.to_string().contains("hunter2"),
        "the mail itself is whole"
    );
    for part in ["json", "sent"] {
        let text = std::fs::read_to_string(fake.on_disk(&format!("proposal-{id}.{part}"))).unwrap();
        assert!(!text.contains("hunter2"), "{text}");
    }
    assert_eq!(fake.killed_and_started().await.status(id), Status::Unknown);
}

/// The way back with the real 0.9.1 in between, by hand: `EB_DIR=<empty folder>`, this one, then 0.9.1 on that folder (its
/// `Approvals::open` and `save` are enough), then the next one. What the two hold is what `older_ran` only imitates.
#[tokio::test]
#[ignore = "by hand, with EB MCP 0.9.1 after it (docs/APPROVAL.md)"]
async fn the_way_back_writes() {
    let to = std::path::PathBuf::from(std::env::var("EB_DIR").unwrap());
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    // 1: without a clear answer, and the history has that.
    fake.answer("POST mutatie", json!({"__status": 500}));
    let mut tol = booking();
    tol["omschrijving"] = json!("Tol");
    fake.talk().await.call("mutatie_toevoegen", tol).await;
    // 2: waits.
    fake.answer(
        "GET factuur/12",
        json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 121.0}),
    );
    fake.talk().await.call("factuur_mailen", mail()).await.id();
    fake.state.approvals.save().unwrap();
    fake.sent.lock().unwrap().clear();
    // 3: cut off, before the history was saved or after it.
    assert_eq!(cut_off(&fake).await, 3);
    if std::env::var("EB_SAVED").is_ok() {
        fake.state.approvals.save().unwrap();
    }
    copy(&fake.dir, &to);
}

#[tokio::test]
#[ignore = "by hand, after the_way_back_writes and EB MCP 0.9.1"]
async fn the_way_back_reads() {
    let from = std::path::PathBuf::from(std::env::var("EB_DIR").unwrap());
    let fake = Fake::new(Rights::AUTO).await;
    let again = fake.started_from(copied(&from)).await;
    let mut tol = booking();
    tol["omschrijving"] = json!("Tol");
    assert_eq!(again.status(1), Status::Unknown);
    asks_and_warns_of(&again, tol).await;
    assert_eq!(again.status(2), Status::Lapsed);
    let cut_off = again
        .state
        .approvals
        .history(None)
        .into_iter()
        .filter(|r| r.status == Status::Unknown && r.proposal.id != 1)
        .collect::<Vec<_>>();
    assert_eq!(cut_off.len(), 1, "{cut_off:?}");
    assert_eq!(
        cut_off[0].proposal.title,
        "Mutatie toevoegen: Geld uitgegeven"
    );
    println!(
        "cut off is proposal {}: {:?}",
        cut_off[0].proposal.id, cut_off[0].note
    );
    asks_and_warns(&again).await;
}

/// What waits from a version that did not say whose words are whose is not asked in those words: it lapses, and says so. What may have gone
/// is something else, and stays not known.
#[tokio::test]
async fn what_waits_in_older_words_lapses() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let same = fake.started_from(copied(&fake.dir)).await;
    assert_eq!(same.state.approvals.count(), 1, "the words of this version");
    for older in [Value::Null, json!(0)] {
        let dir = copied(&fake.dir);
        rewritten(&dir, id, 1, |saved| {
            let waiting = saved["waiting"].as_object_mut().unwrap();
            assert!(waiting.remove("words").is_some());
            if !older.is_null() {
                waiting.insert("words".into(), older.clone());
            }
        });
        let again = fake.started_from(dir).await;
        assert_eq!(again.state.approvals.count(), 0);
        let record = again.state.approvals.get(id).unwrap().record;
        assert_eq!(record.status, Status::Lapsed);
        assert_eq!(
            record.error.as_deref(),
            Some(crate::approvals::LAPSED_OLD_WORDS)
        );
        assert!(!again.state.approvals.decide(id, true, now_ms()));
        assert!(again.sent().is_empty());
    }
}
