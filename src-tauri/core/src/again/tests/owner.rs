//! What the owner does from Gideon: an answer to what was shown there, also after a yes, and a look that does not sign in.

use std::sync::atomic::AtomicUsize;

use super::*;
use crate::approvals::{AsShown, Detail, Looked, NotAnswered, Place};
use crate::ebapi::Unread;

/// What Gideon has of a proposal at this moment.
fn seen(fake: &Fake, id: u64) -> (u64, String) {
    let detail = fake.state.approvals.get(id).unwrap();
    let word = fake.state.approvals.shown(id).unwrap();
    assert!(word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit()));
    (detail.record.proposal.revision, word)
}

fn refuse(state: &AppState, id: u64, (revision, word): &(u64, String)) -> Result<(), NotAnswered> {
    let revision = *revision;
    state
        .approvals
        .refuse_shown(id, AsShown { revision, word }, now_ms())
}

fn give_back(fake: &Fake, id: u64, (revision, word): &(u64, String)) -> Result<(), NotAnswered> {
    let (revision, answer) = (*revision, |remark: &str, _: Option<&_>| remark.to_owned());
    let seen = AsShown { revision, word };
    let approvals = &fake.state.approvals;
    approvals.give_back_shown(id, seen, "Dit is privé", answer, now_ms())
}

async fn until(what: impl Fn() -> bool) {
    for _ in 0..500 {
        if what() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it did not happen");
}

fn detail(fake: &Fake, id: u64) -> Detail {
    fake.state.approvals.get(id).unwrap()
}

#[tokio::test]
async fn a_no_is_to_what_was_shown_and_to_nothing_else() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let shown = seen(&fake, id);
    assert_eq!(
        seen(&fake, id),
        shown,
        "the same as long as nothing changes"
    );

    let no = |id, seen: &(u64, String)| refuse(&fake.state, id, seen);
    assert_eq!(no(id + 1, &shown), Err(NotAnswered::Unknown));
    assert_eq!(no(id, &(2, shown.1.clone())), Err(NotAnswered::Changed));
    assert_eq!(no(id, &(1, "0".repeat(64))), Err(NotAnswered::Changed));
    // Another line in it, and no other version: what was shown is not what is there.
    fake.answer("GET import/gridtable", json!({"__status": 500}));
    let looked = fake.state.approvals.look_only(id).unwrap().unwrap();
    assert_eq!(looked.await, Ok(Looked::Not(Unread::NoAnswer)));
    let now = seen(&fake, id);
    assert!(now.0 == shown.0 && now.1 != shown.1);
    assert_eq!(no(id, &shown), Err(NotAnswered::Changed));
    assert_eq!(give_back(&fake, id, &shown), Err(NotAnswered::Changed));

    assert_eq!(no(id, &now), Ok(()));
    let record = detail(&fake, id).record;
    assert_eq!(record.status, Status::Refused);
    assert_eq!(record.place, Some(Place::Gideon));
    assert!(record.error.unwrap().contains("geweigerd in Gideon"));
    assert_eq!(no(id, &now), Err(NotAnswered::Ended));
    assert_eq!(give_back(&fake, id, &now), Err(NotAnswered::Ended));
    assert!(fake.sent().is_empty());
}

/// The client that has the question open hears it at once, and a yes to that question comes too late.
#[tokio::test]
async fn an_open_question_hears_the_no() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let said = talk
        .asked("mutatie_toevoegen", booking(), "accept", || {
            let id = fake.state.approvals.list()[0].id;
            assert_eq!(refuse(&fake.state, id, &seen(&fake, id)), Ok(()));
        })
        .await;
    assert!(
        said.error && said.text.contains("geweigerd in Gideon"),
        "{}",
        said.text
    );
    assert!(fake.sent().is_empty());
}

/// After a yes EB MCP looks first. As long as nothing left, a no stops it: also when the program stops right after that.
#[tokio::test]
async fn a_no_after_a_yes_stops_what_did_not_leave() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let shown = seen(&fake, id);
    let line = json!([[7, "2026-11-06T00:00:00", -2.0, "Parkeergarage", 11]]);
    fake.answer(
        "GET import/gridtable",
        json!({"__wait": true, "then": bank_lines(line)}),
    );
    let reads = || {
        let asked = fake.asked.lock().unwrap();
        asked.iter().filter(|a| a.contains("import/")).count()
    };
    let before = reads();
    let how = "Akkoord in de chat via test".to_owned();
    let approvals = &fake.state.approvals;
    let yes = approvals.approve_in_chat(id, Some(1), Place::Chat, how, now_ms());
    assert_eq!(yes, Ok(()));
    assert_eq!(detail(&fake, id).record.place, Some(Place::Chat));
    until(|| reads() > before).await;
    assert_eq!(seen(&fake, id), shown, "a yes changes nothing in it");
    assert_eq!(give_back(&fake, id, &shown), Err(NotAnswered::Running));
    assert_eq!(refuse(&fake.state, id, &shown), Ok(()));
    let refused = |detail: Detail| {
        let record = detail.record;
        assert_eq!(record.status, Status::Refused);
        assert_eq!(record.place, Some(Place::Gideon));
        assert_eq!(record.approved_in_chat, None, "that yes led to nothing");
    };
    refused(detail(&fake, id));
    // Killed at this moment it does not come back, and nothing says that it may have left.
    let again = fake.killed_and_started().await;
    refused(detail(&again, id));
    assert_eq!(again.state.approvals.count(), 0);

    // The run that was on its way ends without a trace: the next change of this company comes after it.
    fake.go_on.add_permits(1);
    fake.answer(
        "GET import/gridtable",
        bank_lines(json!([[
            7,
            "2026-11-06T00:00:00",
            -2.0,
            "Parkeergarage",
            11
        ]])),
    );
    let next = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    assert!(approvals.decide(next, true, now_ms()));
    assert_eq!(fake.ended(next).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1, "only the next one: {:?}", fake.sent());
    refused(detail(&fake, id));
}

/// From the moment its request is let go a no comes too late, and says so.
#[tokio::test]
async fn what_was_let_go_is_not_stopped() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let shown = seen(&fake, id);
    let heard: Arc<Mutex<Vec<Result<(), NotAnswered>>>> = Arc::default();
    let no = {
        let (state, heard, shown) = (Arc::downgrade(&fake.state), heard.clone(), shown.clone());
        move || {
            let state = state.upgrade().unwrap();
            let said = refuse(&state, id, &shown);
            heard.lock().unwrap().push(said);
        }
    };
    // It waits for its turn, and nothing left yet: it is let go all the same.
    *fake.state.at_turn.lock().unwrap() = Some(Box::new(no));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let record = fake.ended(id).await;
    assert_eq!(record.status, Status::Done);
    assert_eq!(record.place, Some(Place::Window));
    assert_eq!(*heard.lock().unwrap(), [Err(NotAnswered::Running)]);
    assert_eq!(fake.sent().len(), 1);
}

/// What was let go and came back without leaving can be stopped again, and is not tried a second time after that.
#[tokio::test]
async fn what_came_back_can_be_stopped() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let shown = seen(&fake, id);
    fake.state.set_fresh(Duration::ZERO);
    let state = Arc::downgrade(&fake.state);
    *fake.state.after_turn.lock().unwrap() = Some(Box::new(move || {
        let state = state.upgrade().unwrap();
        assert_eq!(refuse(&state, id, &shown), Ok(()));
        state.set_fresh(FRESH);
    }));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Refused);
    // Whatever is still going on ends before the next one of this company.
    *fake.state.after_turn.lock().unwrap() = None;
    let next = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let looked = fake.state.approvals.look(next).unwrap().await.unwrap();
    assert_eq!(looked, Looked::Done);
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    assert_eq!(detail(&fake, id).record.status, Status::Refused);
}

/// A no and the moment it leaves, at once, many times: either nothing goes and it is refused, or it goes and the no says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_no_and_the_request_do_not_pass_each_other() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let (mut stopped, mut left) = (0, 0);
    for round in 0..40u64 {
        let mut call = booking();
        call.as_object_mut().unwrap().remove("bankregel_id");
        call["regels"][0]["bedrag"] = json!(round + 1);
        let id = talk.call("mutatie_toevoegen", call).await.id();
        let (shown, sent) = (seen(&fake, id), fake.sent().len());
        let state = fake.state.clone();
        assert!(state.approvals.decide(id, true, now_ms()));
        let no = tokio::task::spawn_blocking(move || {
            std::thread::sleep(Duration::from_micros(round * 150));
            refuse(&state, id, &shown)
        });
        let no = no.await.unwrap();
        let record = fake.ended(id).await;
        // The run is over once another look of this company was made.
        let mut other = booking();
        other["omschrijving"] = json!(format!("Ronde {round}"));
        let other = talk.call("mutatie_toevoegen", other).await.id();
        fake.state.approvals.look(other).unwrap().await.unwrap();
        assert!(fake.state.approvals.decide(other, false, now_ms()));
        let went = fake.sent().len() - sent;
        match no {
            Ok(()) => {
                stopped += 1;
                assert_eq!((record.status, went), (Status::Refused, 0));
            }
            Err(why) => {
                left += 1;
                assert!(matches!(why, NotAnswered::Running | NotAnswered::Ended));
                assert_eq!((record.status, went), (Status::Done, 1));
            }
        }
    }
    println!("{stopped} stopped, {left} left");
}

/// A change that needed no yes runs in its own call, and nothing here can stop it.
#[tokio::test]
async fn what_runs_without_a_yes_is_not_stopped() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let heard: Arc<Mutex<Vec<Result<(), NotAnswered>>>> = Arc::default();
    let (state, said) = (Arc::downgrade(&fake.state), heard.clone());
    *fake.state.at_turn.lock().unwrap() = Some(Box::new(move || {
        let state = state.upgrade().unwrap();
        let id = state.approvals.history(None)[0].proposal.id;
        let shown = (1, state.approvals.shown(id).unwrap());
        said.lock().unwrap().push(refuse(&state, id, &shown));
    }));
    let said = fake.talk().await.call("mutatie_toevoegen", booking()).await;
    assert!(!said.error, "{}", said.text);
    assert_eq!(*heard.lock().unwrap(), [Err(NotAnswered::Running)]);
    let record = fake.state.approvals.history(None).remove(0);
    assert_eq!((record.status, record.place), (Status::Done, None));
}

#[tokio::test]
async fn it_goes_back_to_the_client_with_a_remark() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    assert_eq!(give_back(&fake, id, &seen(&fake, id)), Ok(()));
    let record = detail(&fake, id).record;
    assert_eq!(record.status, Status::Returned);
    assert_eq!(record.place, Some(Place::Gideon));
    assert_eq!(record.remark.as_deref(), Some("Dit is privé"));
    assert!(fake.sent().is_empty());
}

/// Each way to answer leaves where it was, and it is still there after a restart.
#[tokio::test]
async fn where_he_answered_is_kept() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let said = talk
        .asked("mutatie_toevoegen", booking(), "decline", || {})
        .await;
    assert!(
        said.error && said.text.contains("in de vraag om akkoord"),
        "{}",
        said.text
    );
    let said = talk
        .asked("mutatie_toevoegen", booking(), "accept", || {})
        .await;
    assert!(!said.error, "{}", said.text);
    let mut other = another_booking(&fake);
    let waits = talk
        .call("mutatie_toevoegen", other.clone())
        .await
        .json()
        .get("voorstel_id")
        .and_then(Value::as_u64)
        .unwrap();
    assert!(fake.state.approvals.decide(waits, false, now_ms()));
    other["omschrijving"] = json!("Tol, nog eens");
    let gone = talk.call("mutatie_toevoegen", other).await.json();
    let gone = gone["voorstel_id"].as_u64().unwrap();
    fake.rights(Rights::OFF);
    let identity = |_| false;
    fake.state.approvals.check_accounts(
        &fake.state.accounts,
        fake.state.headless(),
        &identity,
        now_ms(),
    );
    let places = |state: &AppState| -> Vec<(Status, Option<Place>)> {
        let mut history = state.approvals.history(None);
        history.sort_by_key(|r| r.proposal.id);
        history.iter().map(|r| (r.status, r.place)).collect()
    };
    let expected = [
        (Status::Refused, Some(Place::Question)),
        (Status::Done, Some(Place::Question)),
        (Status::Refused, Some(Place::Window)),
        // Nobody said this no: the right went.
        (Status::Refused, None),
    ];
    assert_eq!(places(&fake.state), expected);
    assert_eq!(gone, waits + 1);
    let kept = serde_json::to_value(detail(&fake, waits)).unwrap();
    assert_eq!(kept["place"], "window");
    let back: Detail = serde_json::from_value(kept).unwrap();
    assert_eq!(back.record.place, Some(Place::Window));
}

/// A look for the owner uses the sign-in that is there. When e-Boekhouden ended that, it says so, and starts nothing.
#[tokio::test]
async fn a_look_of_the_owner_does_not_sign_in() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let started = Arc::new(AtomicUsize::new(0));
    let count = started.clone();
    fake.state.on_sign_in(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let looked = fake.state.approvals.look_only(id).unwrap().unwrap();
    assert_eq!(looked.await, Ok(Looked::Done));
    fake.answer("GET grootboekrekening/gridtable", json!({"__status": 401}));
    // Once when the session turns out to be over, and once when that is known.
    for _ in 0..2 {
        let looked = fake.state.approvals.look_only(id).unwrap().unwrap();
        assert_eq!(looked.await, Ok(Looked::Not(Unread::SignedOut)));
    }
    assert_eq!(started.load(Ordering::SeqCst), 0);
    let proposal = detail(&fake, id).record.proposal;
    assert_eq!(proposal.lines[0].label, "Let op, niet nagekeken");
    assert!(
        !proposal.lines[0].value.contains("akkoord"),
        "{:?}",
        proposal.lines[0]
    );
    assert_eq!(proposal.why_it_waits(), None, "nobody said yes");
    assert_eq!(proposal.revision, 1);
}

/// After a yes that led to nothing it goes on saying so, also when a look after it could not be made either.
#[tokio::test]
async fn a_look_that_fails_does_not_hide_a_yes_that_led_to_nothing() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    fake.answer("GET import/gridtable", json!({"__status": 500}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    waits_again(&fake.state, id).await;
    let looked = fake.state.approvals.look_only(id).unwrap().unwrap();
    assert_eq!(looked.await, Ok(Looked::Not(Unread::NoAnswer)));
    let proposal = detail(&fake, id).record.proposal;
    assert_eq!(proposal.lines[0].label, "Nog niet verstuurd");
    assert!(proposal.why_it_waits().is_some());
    assert!(fake.sent().is_empty());
}

/// One look at a time for a proposal, also when whoever asked for it does not wait any more.
#[tokio::test]
async fn one_look_of_the_owner_at_a_time() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let approvals = &fake.state.approvals;
    assert!(approvals.look_only(id + 1).unwrap().is_none());
    let line = json!([[7, "2026-11-06T00:00:00", -2.0, "Parkeergarage", 11]]);
    fake.answer(
        "GET import/gridtable",
        json!({"__wait": true, "then": bank_lines(line)}),
    );
    drop(approvals.look_only(id).unwrap().unwrap());
    assert_eq!(approvals.look_only(id).err(), Some(Unread::Busy));
    fake.go_on.add_permits(2);
    // The same lane, so after the first one.
    assert_eq!(approvals.look(id).unwrap().await, Ok(Looked::Done));
    fake.go_on.add_permits(1);
    let looked = approvals.look_only(id).unwrap().unwrap();
    assert_eq!(looked.await, Ok(Looked::Done));
    assert!(
        approvals.look_only(id).is_ok(),
        "it was over before he heard"
    );
}

/// The word is the same after a restart, so an answer to what was shown before it still counts.
#[tokio::test]
async fn the_word_outlives_the_program() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let shown = seen(&fake, id);
    let again = fake.killed_and_started().await;
    assert_eq!(seen(&again, id), shown);
    assert_eq!(refuse(&again.state, id, &shown), Ok(()));
}

/// Two mails that differ only in what the history hides are two words: what he saw is not what is there.
#[tokio::test]
async fn the_word_is_over_what_is_shown_and_not_over_what_is_kept() {
    let mut words = Vec::new();
    for code in ["Zomer-2026!", "Herfst-2026!"] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        fake.answer(
            "GET factuuritem/griditems",
            json!([{"id": 1, "omschrijving": format!("Beheer, wachtwoord: {code}"), "aantal": 1, "prijsExcl": 100.0}]),
        );
        let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
        let mut detail = detail(&fake, id);
        assert!(!format!("{:?}", detail.facts).contains(code));
        // Apart from the company and the moment, which are of each run.
        let shown = |detail: &Detail| fake.state.approvals.word_for_test(id, detail);
        detail.record.proposal.account_id = Uuid::nil();
        detail.record.proposal.asked_at = 0;
        detail.record.proposal.expires_at = None;
        words.push(shown(&detail));
    }
    assert_ne!(words[0], words[1]);
}

/// After his yes in a chat the right went, so EB MCP refused it by itself: that is no no of his, wherever he said yes.
#[tokio::test]
async fn a_refusal_nobody_gave_has_no_place() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    fake.rights(Rights::OFF);
    let how = "Akkoord in de chat via test".to_owned();
    let approvals = &fake.state.approvals;
    let yes = approvals.approve_in_chat(id, Some(1), Place::Chat, how.clone(), now_ms());
    assert_eq!(yes, Ok(()));
    let record = fake.ended(id).await;
    assert_eq!((record.status, record.place), (Status::Refused, None));
    assert_eq!(record.approved_in_chat, Some(how), "that he said yes stays");
    assert!(fake.sent().is_empty());
}

/// Looking again at what cannot be made any more finds the same, and an answer to what was shown before it still counts.
#[tokio::test]
async fn a_look_that_finds_the_same_changes_nothing_of_what_was_shown() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    fake.answer("GET import/gridtable", bank_lines(json!([])));
    fake.answer("GET mutatie/gridtable", day(json!([])));
    let look = || fake.state.approvals.look_only(id).unwrap().unwrap();
    assert_eq!(look().await, Ok(Looked::Done));
    let shown = seen(&fake, id);
    assert_eq!(shown.0, 2);
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert_eq!(look().await, Ok(Looked::Done));
    assert_eq!(seen(&fake, id), shown);
    assert_eq!(refuse(&fake.state, id, &shown), Ok(()));
}

/// A yes that led to nothing leaves no place behind, nor does one the program stopped in the middle of.
#[tokio::test]
async fn a_yes_that_led_to_nothing_leaves_no_place() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    fake.answer("GET import/gridtable", json!({"__status": 500}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    waits_again(&fake.state, id).await;
    assert_eq!(detail(&fake, id).record.place, None);

    let before = fake.asked.lock().unwrap().len();
    fake.answer("GET import/gridtable", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(detail(&fake, id).record.place, Some(Place::Window));
    until(|| fake.asked.lock().unwrap().len() > before).await;
    fake.state.approvals.save().unwrap();
    // The file is from before the yes; one that says it had a yes is held to the same.
    let dir = super::disk::copied(&fake.dir);
    super::disk::rewritten(&dir, id, 1, |saved| {
        saved["detail"]["place"] = json!("window");
    });
    let again = fake.started_from(dir).await;
    let record = detail(&again, id).record;
    assert_eq!((record.status, record.place), (Status::Waiting, None));
    fake.go_on.add_permits(1);
}

/// Another file under the same name, of the same size, is another word: he looks at the paper too.
#[tokio::test]
async fn the_file_is_part_of_the_word() {
    let mut words = Vec::new();
    let account = Uuid::nil();
    for text in ["%PDF-1.4 bon 2,00", "%PDF-1.4 bon 9,00"] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let mut call = booking();
        let bytes = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, text);
        call["bijlage_base64"] = json!(bytes);
        call["bijlage_naam"] = json!("bon.pdf");
        let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
        let mut detail = detail(&fake, id);
        let proposal = &mut detail.record.proposal;
        (proposal.account_id, proposal.asked_at, proposal.expires_at) = (account, 0, None);
        // What the record itself has of the file: not what is told apart here.
        proposal.file.as_mut().unwrap().fingerprint.clear();
        words.push(fake.state.approvals.word_for_test(id, &detail));
    }
    assert_ne!(words[0], words[1]);
}

/// What only a look found is gone after a restart; that a yes led to nothing is still told.
#[tokio::test]
async fn after_a_restart_only_a_yes_that_failed_is_told() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let first = |fake: &Fake| detail(fake, id).record.proposal.lines[0].label.clone();
    fake.answer("GET import/gridtable", json!({"__status": 500}));
    let looked = fake.state.approvals.look_only(id).unwrap().unwrap();
    looked.await.unwrap();
    assert_eq!(first(&fake), "Let op, niet nagekeken");
    assert_eq!(first(&fake.killed_and_started().await), "Soort");
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    waits_again(&fake.state, id).await;
    assert_eq!(
        first(&fake.killed_and_started().await),
        "Nog niet verstuurd"
    );
}
