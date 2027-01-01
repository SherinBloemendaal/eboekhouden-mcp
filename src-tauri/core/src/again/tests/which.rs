//! Which version a yes is for.

use super::*;
use base64::Engine;

fn csv(more: &str) -> String {
    let csv = format!(
        "Datum;Omschrijving;Bedrag\n01-02-2026;Bakker;-1,50\n02-02-2026;Slager;10,00\n{more}"
    );
    base64::engine::general_purpose::STANDARD.encode(csv)
}

fn accounts() -> Value {
    json!([
        {"id": 11, "code": "1010", "omschrijving": "Bank", "inactief": false},
        {"id": 12, "code": "1020", "omschrijving": "Spaarrekening", "inactief": false}
    ])
}

/// The bank line of the booking says something else at e-Boekhouden by now.
pub(super) fn another_line(fake: &Fake) {
    let line = json!([[7, "2026-11-06T00:00:00", -2.0, "Iets heel anders", 11]]);
    fake.answer("GET import/gridtable", bank_lines(line));
}

fn version(fake: &Fake, id: u64) -> u64 {
    fake.state
        .approvals
        .get(id)
        .unwrap()
        .record
        .proposal
        .revision
}

/// However a yes is given, it is for the version that was shown. When another one waits by then nothing goes, and the yes is not kept
/// for that one either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_is_for_the_version_that_was_shown() {
    for way in [
        "window",
        "group",
        "group without versions",
        "question",
        "chat",
        "chat without a version",
    ] {
        let fake = Fake::new(Rights::ASK).await;
        fake.state.set_chat_approval(way.starts_with("chat"));
        let fake = fake.serve(way == "question").await;
        let talk = match way {
            "question" => fake.talk().await,
            _ => fake.talk_of(json!({})).await,
        };
        let changed = |id: u64| {
            another_line(&fake);
            let _looked = fake.state.approvals.look(id).unwrap();
            for _ in 0..1_000 {
                if version(&fake, id) == 2 {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("{way}: it did not change");
        };
        let id = match way {
            "question" => {
                let waits = || fake.state.approvals.list()[0].id;
                talk.asked(
                    "mutatie_toevoegen",
                    booking(),
                    "accept",
                    || changed(waits()),
                )
                .await
                .id()
            }
            _ => {
                let id = talk.call("mutatie_toevoegen", booking()).await.id();
                assert_eq!(version(&fake, id), 1, "{way}");
                changed(id);
                id
            }
        };
        let approvals = &fake.state.approvals;
        let yes = |version: Value| json!({"voorstel_id": id, "versie": version, "antwoord_van_de_gebruiker": "ja"});
        match way {
            "window" => assert_eq!(
                approvals.approve_shown(id, 1, now_ms()),
                Err(crate::approvals::NotApproved::Changed(2))
            ),
            "group" => assert_eq!(
                approvals
                    .decide_all_shown(&[(id, Some(1))], true, now_ms())
                    .gone,
                [id]
            ),
            "group without versions" => {
                assert_eq!(approvals.decide_all(&[id], true, now_ms()).gone, [id])
            }
            "chat" => assert!(talk.call("akkoord_geven", yes(json!(1))).await.error),
            "chat without a version" => {
                assert!(talk.call("akkoord_geven", yes(Value::Null)).await.error)
            }
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(fake.sent().is_empty(), "{way}: {:?}", fake.sent());
        assert_eq!(
            approvals.get(id).unwrap().record.status,
            Status::Waiting,
            "{way}"
        );
        assert_eq!(version(&fake, id), 2, "{way}");
        // The version that waits can have its yes.
        assert_eq!(approvals.approve_shown(id, 2, now_ms()), Ok(()), "{way}");
        assert_eq!(fake.ended(id).await.status, Status::Done, "{way}");
        assert_eq!(fake.sent().len(), 1, "{way}");
    }
}

/// The sheet of a statement stands open while its proposal becomes another. What the sheet shows has a version of its own, and that is
/// the one a yes on it is for.
#[tokio::test]
async fn the_sheet_of_a_statement_has_the_version_it_shows() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET grootboekrekening/bankgiro", accounts());
    let ask = json!({"rekening": "1010", "naam": "kaart.csv", "inhoud_base64": csv("")});
    let id = fake.talk().await.call("afschrift_inlezen", ask).await.id();
    let approvals = &fake.state.approvals;
    let sheet = approvals.statement(id).unwrap();
    // Account 1010 is another one at e-Boekhouden by now.
    fake.answer(
        "GET grootboekrekening/bankgiro",
        json!([
            {"id": 12, "code": "1010", "omschrijving": "Spaarrekening", "inactief": false},
            {"id": 11, "code": "1020", "omschrijving": "Bank", "inactief": false}
        ]),
    );
    assert!(crate::again::look(&fake.state, id).await);
    let now = approvals.list().remove(0);
    assert_eq!((sheet.revision, now.revision), (1, 2));
    assert_eq!(
        approvals.approve_shown(id, sheet.revision, now_ms()),
        Err(crate::approvals::NotApproved::Changed(2))
    );
    assert!(fake.sent().is_empty());
    // Nor is a change made on that sheet done to what waits now: account 1 in its list was another one.
    let edit = || crate::statement::Edit::Ledger { index: 0 };
    let late = approvals
        .statement_edit(id, sheet.revision, edit(), crate::approvals::nothing_before)
        .unwrap();
    assert!(late.unwrap_err().contains("intussen veranderd"));
    assert_eq!(approvals.statement(id).unwrap().revision, 2);
    // On the sheet as it is now both are done, each for its own version.
    let next = approvals
        .statement_edit(id, 2, edit(), crate::approvals::nothing_before)
        .unwrap()
        .unwrap();
    assert_eq!(next.revision, 3);
    assert_eq!(approvals.approve_shown(id, 3, now_ms()), Ok(()));
}

/// A remark is about what stood on the screen as well: to another version it does not go, and the agent hears nothing of it.
#[tokio::test]
async fn a_remark_is_for_the_version_that_was_shown() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    another_line(&fake);
    fake.state.approvals.look(id).unwrap().await.unwrap();
    assert_eq!(version(&fake, id), 2);
    let give_back = |revision| {
        let approvals = &fake.state.approvals;
        let answer = |remark: &str, _: Option<&crate::statement::Statement>| remark.to_owned();
        approvals.give_back(id, revision, "Regel 1 klopt niet", answer, now_ms())
    };
    assert_eq!(give_back(1), Err(crate::approvals::NotApproved::Changed(2)));
    assert_eq!(fake.status(id), Status::Waiting);
    assert_eq!(give_back(2), Ok(()));
    let record = fake.state.approvals.get(id).unwrap().record;
    assert_eq!(record.status, Status::Returned);
    assert_eq!(record.remark.as_deref(), Some("Regel 1 klopt niet"));
    assert_eq!(give_back(2), Err(crate::approvals::NotApproved::Gone));
    assert!(fake.sent().is_empty());
}

/// The file of a statement was taken, and not known as one: nothing of it is in the books, so no part of it is done.
#[tokio::test]
async fn a_statement_that_was_not_known_is_not_half_done() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET grootboekrekening/bankgiro", accounts());
    fake.answer(
        "POST importfile/uploadfile",
        json!({"fileId": 5, "customFileId": 0, "fileFormat": "onbekend"}),
    );
    let ask = json!({"rekening": "1010", "naam": "kaart.csv", "inhoud_base64": csv("")});
    let id = fake.talk().await.call("afschrift_inlezen", ask).await.id();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Failed, "{ended:?}");
    assert_eq!(fake.sent().len(), 1, "the file was sent");
    assert!(!fake.state.approvals.get(id).unwrap().some_done);
}

/// The right goes between the first request and the second. What is said is of what is left: that it asks now, or is not allowed, and of a statement that
/// nothing of it is in the books.
#[tokio::test]
async fn what_is_held_after_the_first_request_says_what_is_left() {
    use crate::accounts::Level;
    let after_the_first = |fake: &Fake, change: Level| {
        let (state, account) = (Arc::downgrade(&fake.state), fake.account.id);
        let turns = std::sync::atomic::AtomicUsize::new(0);
        *fake.state.at_turn.lock().unwrap() = Some(Box::new(move || {
            if turns.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                let state = state.upgrade().unwrap();
                let set = |rights| {
                    Ok(Rights {
                        change,
                        heavy: change,
                        ..rights
                    })
                };
                state.accounts.set_rights(account, set).unwrap();
            }
        }));
    };
    // A booking that needs no yes, with a file. It stands, and the file does not come along.
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    after_the_first(&fake, Level::Ask);
    let mut call = booking();
    call["bijlage_base64"] = json!("JVBERi0xLjQ=");
    call["bijlage_naam"] = json!("bon.pdf");
    let said = fake.talk().await.call("mutatie_toevoegen", call).await;
    assert_eq!(fake.sent().len(), 1, "{:?}", fake.sent());
    assert!(
        said.text
            .contains("vraagt voor dit account intussen akkoord"),
        "{}",
        said.text
    );
    let record = fake.state.approvals.history(None).remove(0);
    assert_eq!(record.status, Status::Done, "{record:?}");

    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET grootboekrekening/bankgiro", accounts());
    fake.answer(
        "POST importfile/uploadfile",
        json!({"fileId": 5, "customFileId": 6}),
    );
    let columns = json!({"requiredTargetColumns": ["Datum", "Omschrijving", "Bedrag"]});
    fake.answer(
        "GET importfile/csv/response",
        json!({"request": {}, "response": columns}),
    );
    let ask = json!({"rekening": "1010", "naam": "kaart.csv", "inhoud_base64": csv("")});
    let id = fake.talk().await.call("afschrift_inlezen", ask).await.id();
    after_the_first(&fake, Level::Off);
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let ended = fake.ended(id).await;
    let why = ended.error.clone().unwrap_or_default();
    assert!(
        why.contains("mag voor dit account intussen niet meer"),
        "{ended:?}"
    );
    assert!(why.ends_with("Er is niets ingelezen."), "{why}");
    assert_eq!(ended.status, Status::Failed);
    assert!(!fake.state.approvals.get(id).unwrap().some_done);
}
