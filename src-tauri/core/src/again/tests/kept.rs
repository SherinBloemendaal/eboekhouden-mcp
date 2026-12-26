//! How long contents are kept: what goes, what is left of it, what stays whatever its age, and that it leaves the disk.

use super::disk::copied;
use super::*;
use crate::approvals::history_file;
use crate::clock::DAY;
use crate::logstore::log_file;
use crate::proposals::Folder;
use crate::settings::Keep;

/// Words that stand in what the changes of these tests are about, and in nothing that is left of them.
const WORDS: [&str; 7] = [
    "Parkeergarage",
    "Houthandel",
    "deeik",
    "F00012",
    "Hierbij",
    "Uw factuur",
    "bijzonder akkoord",
];

/// Everything in the data folder as text, unpacked, but for the accounts and the settings.
fn on_the_disk(dir: &std::path::Path) -> String {
    let mut all = String::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all += &on_the_disk(&path);
            continue;
        }
        // The lock holds nothing, and Windows lets nobody else read it.
        if path.ends_with("lock") || path.ends_with("accounts.json") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let mut text = String::new();
        if std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&*bytes), &mut text)
            .is_err()
        {
            text = String::from_utf8_lossy(&bytes).into_owned();
        }
        all += &format!("\n== {}\n{text}", path.display());
    }
    all
}

fn holds(text: &str) -> Vec<&'static str> {
    WORDS
        .into_iter()
        .filter(|word| text.contains(word))
        .collect()
}

fn save(state: &AppState) {
    state.approvals.save().unwrap();
    state.log.save().unwrap();
}

/// Lets a minute pass twice a day from now, for this many days. The moment after them.
pub(super) fn days_pass(state: &AppState, from: u64, days: u64) -> u64 {
    for half in 0..=days * 2 {
        state.runs_on(DAY / 2);
        state.minute_at(from + half * DAY / 2);
    }
    from + days * DAY
}

/// Ninety days after the decision only that it happened is left, in memory, in the answers and on the disk, and the program ran
/// all that time.
#[tokio::test]
async fn after_ninety_days_only_that_it_happened_is_left() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let mailed = talk.call("factuur_mailen", mail()).await.id();
    let how = format!(
        "{} Claude: \"bijzonder akkoord\"",
        crate::approvals::IN_THE_CHAT
    );
    let state = &fake.state;
    state
        .approvals
        .approve_in_chat(mailed, None, crate::approvals::Place::Chat, how, now_ms())
        .unwrap();
    assert_eq!(fake.ended(mailed).await.status, Status::Done);
    let refused = talk.call("mutatie_toevoegen", booking()).await.id();
    assert!(state.approvals.decide(refused, false, now_ms()));
    save(state);
    let start = now_ms();
    assert_eq!(
        holds(&on_the_disk(&fake.dir)),
        WORDS,
        "so the test sees them"
    );

    let after = days_pass(state, start, 89);
    save(state);
    assert!(!state.approvals.get(mailed).unwrap().record.forgotten);
    assert!(holds(&on_the_disk(&fake.dir)).contains(&"Hierbij"));
    days_pass(state, after, 2);
    save(state);
    let left = on_the_disk(&fake.dir);
    assert_eq!(holds(&left), [""; 0], "{left}");
    for (id, kind, status) in [
        (mailed, "Factuur mailen", Status::Done),
        (refused, "Mutatie toevoegen", Status::Refused),
    ] {
        let detail = state.approvals.get(id).unwrap();
        let record = &detail.record;
        assert!(record.forgotten);
        assert_eq!(
            (record.proposal.title.as_str(), record.status),
            (kind, status)
        );
        assert_eq!(record.proposal.account, fake.account.label);
        assert!(record.proposal.asked_at <= start && record.decided_at.unwrap() <= start);
        assert_eq!(record.version, crate::reqlog::APP_VERSION);
        assert_eq!(holds(&serde_json::to_string(&detail).unwrap()), [""; 0]);
    }
    let how = state.approvals.get(mailed).unwrap().record.approved_in_chat;
    assert_eq!(how.as_deref(), Some("Akkoord in de chat"));
    let said = talk
        .call("akkoord_status", json!({"voorstel_id": mailed}))
        .await;
    assert_eq!(said.json()["status"], "uitgevoerd");
    assert!(
        said.json()["let_op"]
            .as_str()
            .unwrap()
            .contains("is verwijderd"),
        "{}",
        said.text
    );
    // The next number goes on, also after a restart, and what is left loads.
    let again = fake.killed_and_started().await;
    assert!(again.state.approvals.get(mailed).unwrap().record.forgotten);
    assert_eq!(
        again
            .talk()
            .await
            .call("mutatie_toevoegen", booking())
            .await
            .id(),
        refused + 1
    );
}

/// What waits, runs or is not known stays whole, however old. Once the user looked, its days count from there, and until then
/// it goes on counting as one that may have come through.
#[tokio::test]
async fn what_is_not_settled_stays_whole() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let unknown = talk.call("mutatie_toevoegen", booking()).await.id();
    fake.answer("POST mutatie", json!({"__status": 500}));
    let state = &fake.state;
    assert!(state.approvals.decide(unknown, true, now_ms()));
    assert_eq!(fake.ended(unknown).await.status, Status::Unknown);
    let start = now_ms();
    // What runs, on the clock of the approvals alone: a proposal does not wait longer than a week.
    let runs = talk.call("factuur_mailen", mail()).await.id();
    fake.answer("POST factuur/mail", json!({"__wait": true}));
    assert!(state.approvals.decide(runs, true, now_ms()));
    fake.sent.lock().unwrap().clear();
    fake.until_sent().await;
    let after = days_pass(state, start, 400);
    for id in [unknown, runs] {
        let detail = state.approvals.get(id).unwrap();
        assert!(!detail.record.forgotten && !detail.args.is_null(), "{id}");
    }
    let why = state.approvals.settle(runs, after).unwrap_err();
    assert!(why.contains("loopt"), "{why}");
    assert!(state.approvals.settle(99, after).is_err());
    state.approvals.settle(unknown, after).unwrap();
    // Once more does not begin the days anew.
    let settled = state.approvals.get(unknown).unwrap();
    state.approvals.settle(unknown, after + 80 * DAY).unwrap();
    assert_eq!(
        state.approvals.get(unknown).unwrap().record.settled_at,
        Some(after)
    );
    assert_eq!(
        settled.record.status,
        Status::Unknown,
        "nobody knows it now either"
    );
    let after = days_pass(state, after, 89);
    assert!(!state.approvals.get(unknown).unwrap().record.forgotten);
    days_pass(state, after, 2);
    let left = state.approvals.get(unknown).unwrap();
    assert!(left.record.forgotten && left.record.status == Status::Unknown);
    assert_eq!(holds(&serde_json::to_string(&left).unwrap()), [""; 0]);
}

/// A change that was looked at still warns for the week: that is what keeps it from being done twice.
#[tokio::test]
async fn settling_and_clearing_do_not_weaken_never_twice() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let talk = fake.talk().await;
    fake.answer("POST mutatie", json!({"__status": 500}));
    talk.call("mutatie_toevoegen", booking()).await;
    let unknown = fake.state.approvals.last_id();
    fake.state.approvals.settle(unknown, now_ms()).unwrap();
    assert_eq!(fake.state.approvals.clear().unwrap(), 0);
    // Whatever the settings say.
    fake.state.set_keep(Keep {
        history_days: 0,
        request_days: 0,
    });
    days_pass(&fake.state, now_ms(), 8);
    let again = fake.killed_and_started().await;
    for state in [&fake, &again] {
        let next = state
            .talk()
            .await
            .call("mutatie_toevoegen", booking())
            .await;
        let lines = state
            .state
            .approvals
            .get(next.id())
            .unwrap()
            .record
            .proposal
            .lines;
        assert!(
            lines
                .iter()
                .any(|l| l.label == "Let op, al eerder verstuurd"),
            "{lines:?}"
        );
    }
    assert_eq!(fake.sent().len(), 1);
}

/// Leegmaken takes what is over off the disk at once, with what was set aside, and leaves what waits, runs or is not known. A
/// change that was carried out while another one waits is still known to be the same, without its contents.
#[tokio::test]
async fn clearing_leaves_what_is_open() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("PUT relatie/model", json!({"id": 3}));
    let talk = fake.talk().await;
    let state = &fake.state;
    let old = talk.call("factuur_mailen", mail()).await.id();
    assert!(state.approvals.decide(old, true, now_ms()));
    fake.ended(old).await;
    let unknown = talk.call("mutatie_toevoegen", booking()).await.id();
    fake.answer("POST mutatie", json!({"__status": 500}));
    assert!(state.approvals.decide(unknown, true, now_ms()));
    fake.ended(unknown).await;
    let over = state.approvals.get(unknown).unwrap().finished_at.unwrap();
    while now_ms() <= over {
        tokio::task::yield_now().await;
    }
    // One waits, and a look will make it what the other one did.
    let waits = talk
        .call("relatie_wijzigen", json!({"id": 3, "plaats": "Groningen"}))
        .await
        .id();
    let mut relatie = fake.answers.lock().unwrap()["GET relatie/3"].clone();
    relatie["plaats"] = json!("Assen");
    fake.answer("GET relatie/3", relatie);
    let same = json!({"id": 3, "plaats": "Groningen", "email": "info@deeik.example"});
    let done = talk.call("relatie_wijzigen", same).await.id();
    assert!(state.approvals.decide(done, true, now_ms()));
    assert_eq!(fake.ended(done).await.status, Status::Done);
    // Still with files of its own: the history was not saved since.
    let refused = talk.call("factuur_mailen", mail()).await.id();
    assert!(state.approvals.decide(refused, false, now_ms()));
    assert!(fake.on_disk(&format!("proposal-{refused}.json")).exists());
    let aside = history_file(&fake.dir).with_extension("gz.damaged");
    std::fs::write(&aside, b"Uw factuur").unwrap();

    assert_eq!(state.approvals.clear().unwrap(), 2);
    assert!(!aside.exists());
    let again = fake.killed_and_started().await;
    for state in [state, &again.state] {
        let mut left: Vec<u64> = state
            .approvals
            .history(None)
            .iter()
            .map(|r| r.proposal.id)
            .collect();
        left.sort();
        assert_eq!(left, [unknown, waits, done]);
        assert_eq!(state.approvals.count(), 1);
        assert!(!state.approvals.get(unknown).unwrap().args.is_null());
        let detail = state.approvals.get(done).unwrap();
        assert!(detail.record.forgotten && detail.body.is_null());
        assert!(!serde_json::to_string(&detail).unwrap().contains("deeik"));
    }
    // It has what the mails were about nowhere: what waits is about the same relatie.
    let left = on_the_disk(&fake.dir);
    assert!(
        !left.contains("Hierbij") && !left.contains("Uw factuur"),
        "{left}"
    );
    state.approvals.look(waits).unwrap().await.unwrap();
    let lines = state.approvals.get(waits).unwrap().record.proposal.lines;
    assert!(
        lines
            .iter()
            .any(|l| l.label == "Let op, al gedaan"
                && l.value.contains(&format!("voorstel {done} "))),
        "{lines:?}"
    );
    // By what it is known goes as well in the end.
    days_pass(state, now_ms(), 91);
    assert!(state.approvals.get(done).unwrap().known == Default::default());
}

/// It cannot be written that the history was cleared: that is said, and the files go with the next save that does work.
#[tokio::test]
async fn clearing_that_cannot_be_written_is_said_and_done_later() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let state = &fake.state;
    assert!(state.approvals.decide(id, false, now_ms()));
    let file = history_file(&fake.dir);
    // A folder in its place: nothing can be renamed over it.
    std::fs::create_dir_all(file.join("in")).unwrap();
    assert!(state.approvals.clear().is_err());
    let json = fake.on_disk(&format!("proposal-{id}.json"));
    assert!(
        json.exists(),
        "as long as the history does not say it, the file does"
    );
    std::fs::remove_dir_all(&file).unwrap();
    // Every minute it asks to be saved until it was.
    let mut events = state.events.subscribe();
    state.minute_at(now_ms());
    assert!(matches!(
        events.try_recv(),
        Ok(crate::state::AppEvent::ApprovalsChanged)
    ));
    assert!(state.approvals.save().unwrap());
    while events.try_recv().is_ok() {}
    state.minute_at(now_ms());
    assert!(events.try_recv().is_err());
    assert!(!json.exists());
    assert!(
        fake.killed_and_started()
            .await
            .state
            .approvals
            .history(None)
            .is_empty()
    );
}

/// The first week nothing goes, so it can be read before. A clock that jumps ahead throws nothing away, however often it
/// jumps and also over a restart; and a change that was decided by a wrong clock counts from when that is seen.
#[tokio::test]
async fn a_wrong_clock_throws_nothing_away() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let state = &fake.state;
    let start = now_ms();
    // From long before this version, and one that a clock ahead wrote.
    let mut ids = Vec::new();
    for at in [start - 200 * DAY, start + 3000 * DAY, 1000] {
        let mut call = mail();
        call["onderwerp"] = json!(format!("Uw factuur {at}"));
        let id = talk.call("factuur_mailen", call).await.id();
        assert!(state.approvals.decide(id, false, at));
        ids.push(id);
    }
    let [old, ahead, before] = ids[..] else {
        panic!()
    };
    let whole = |state: &AppState, id: u64| !state.approvals.get(id).unwrap().record.forgotten;
    assert_eq!(
        state
            .forgetting_starts_at()
            .map(|at| (at - start + DAY / 2) / DAY),
        Some(7)
    );
    let after = days_pass(state, start, 6);
    for id in &ids {
        assert!(whole(state, *id), "{id}");
    }
    assert!(state.forgetting_starts_at().is_some());
    let after = days_pass(state, after, 2);
    assert_eq!(state.forgetting_starts_at(), None);
    assert!(
        !whole(state, old),
        "more than ninety days, by a date that can be"
    );
    assert!(whole(state, ahead) && whole(state, before));
    // Ahead by ten years, twice, and right again.
    let logged = state.log.len();
    assert!(logged > 0);
    for jump in [3650, 7000] {
        state.minute_at(after + jump * DAY);
        state.minute_at(after + jump * DAY + 60_000);
    }
    save(state);
    let again = fake.started_from(copied(&fake.dir)).await;
    again.state.minute_at(after + 7300 * DAY);
    for state in [state, &again.state] {
        assert!(whole(state, ahead) && whole(state, before));
        assert_eq!(state.log.len(), logged);
    }
    // They count from when it was seen that their dates are no dates.
    let after = days_pass(state, after, 85);
    assert!(whole(state, ahead) && whole(state, before));
    days_pass(state, after, 6);
    assert!(!whole(state, ahead) && !whole(state, before));
}

/// The calls go after two weeks, whole, and the counts of the Dashboard stay. One that waits stays.
#[tokio::test]
async fn the_calls_go_after_two_weeks() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let state = &fake.state;
    talk.call("relatie", json!({"id": 3})).await;
    save(state);
    assert!(holds(&on_the_disk(&fake.dir)).contains(&"deeik"));
    let start = now_ms();
    let counted = state.log.stats(None);
    let after = days_pass(state, start, 13);
    assert!(!state.log.is_empty());
    // What came later stays until its own time.
    let waiting = state
        .log
        .start_mcp("Claude", "mutatie_toevoegen", json!({}), None);
    state.log.wait_mcp(waiting);
    days_pass(state, after, 2);
    assert_eq!(state.log.len(), 1);
    state.log.resume_mcp(waiting);
    days_pass(state, after, 30);
    assert_eq!(state.log.len(), 1, "it runs");
    save(state);
    let left = on_the_disk(&fake.dir);
    assert_eq!(holds(&left), [""; 0], "{left}");
    let now = state.log.stats(None);
    assert_eq!((now.mcp, now.eb), (counted.mcp, counted.eb));
}

/// The date of a call that a clock ahead wrote is no date: it would stay for years.
#[test]
fn a_call_from_a_clock_that_was_ahead_goes_as_well() {
    let log = crate::reqlog::RequestLog::default();
    let id = log.start_mcp("Claude", "relaties", json!({}), None);
    log.finish_mcp(id, crate::reqlog::Outcome::Ok, None, None);
    // Seen from a clock that was right all the time.
    let right = now_ms() - 60 * DAY;
    assert_eq!(log.forget(right, 0), 0, "a day at least, whatever is asked");
    assert_eq!(log.forget(right, 14), 0);
    assert_eq!(log.forget(right + 13 * DAY, 14), 0);
    assert_eq!(log.forget(right + 14 * DAY, 14), 1);
}

/// No older copy stays beside the files: not a half written one, and one that was set aside for a week.
#[tokio::test]
async fn no_copy_stays_beside_the_files() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    save(&fake.state);
    let dir = copied(&fake.dir);
    let (history, log) = (history_file(&dir), log_file(&dir));
    let beside = |file: &std::path::Path| {
        let name = file.file_name().unwrap().to_str().unwrap().to_owned();
        let half = dir.join(format!(".{name}.{}.tmp", Uuid::new_v4()));
        std::fs::write(&half, b"Uw factuur").unwrap();
        half
    };
    let halves = [beside(&history), beside(&log)];
    // Of somebody else.
    let other = dir.join(".brief.json.gz.x.tmp");
    let another = dir.join(format!(
        ".{}.x.tmp",
        history.file_name().unwrap().to_str().unwrap()
    ));
    for path in [&other, &another] {
        std::fs::write(path, b"van een ander").unwrap();
    }
    // Both damaged: set aside at the start.
    for file in [&history, &log] {
        std::fs::write(file, b"Uw factuur").unwrap();
    }
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(400 * 24 * 60 * 60);
    std::fs::File::options()
        .append(true)
        .open(&history)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    // The clock proved itself before, so from the first minute on things can go.
    let clock = json!({"format": 1, "believed": now_ms(), "last": null, "proved": 0});
    std::fs::write(crate::clock::file(&dir), clock.to_string()).unwrap();
    let again = fake.started_from(dir.clone()).await;
    assert!(halves.iter().all(|half| !half.exists()));
    assert!(other.exists() && another.exists());
    let aside = [&history, &log].map(|file| file.with_extension("gz.damaged"));
    assert!(aside.iter().all(|path| path.exists()));
    let after = days_pass(&again.state, now_ms(), 6);
    assert!(
        aside.iter().all(|path| path.exists()),
        "a week to look at it, from when it was set aside"
    );
    days_pass(&again.state, after, 2);
    assert!(aside.iter().all(|path| !path.exists()));
    // The folder of what waits is as it was.
    assert!(Folder::path(&dir).join("lock").exists());

    // Leegmaken of the calls takes it along at once.
    std::fs::write(&aside[1], b"Uw factuur").unwrap();
    again.state.log.clear().unwrap();
    assert!(!aside[1].exists());
}

/// The way back with a history that was cut down, by hand with the real 0.9.1 in between, as `the_way_back_writes` (folder.rs).
#[tokio::test]
#[ignore = "by hand, with EB MCP 0.9.1 after it (docs/APPROVAL.md)"]
async fn cut_down_writes() {
    let to = std::path::PathBuf::from(std::env::var("EB_DIR").unwrap());
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let approvals = &fake.state.approvals;
    // 1: refused long ago. 2: without a clear answer, and settled long ago. 3: whole.
    let refused = talk.call("factuur_mailen", mail()).await.id();
    assert!(approvals.decide(refused, false, now_ms() - 100 * DAY));
    fake.answer("POST mutatie", json!({"__status": 500}));
    let unknown = talk.call("mutatie_toevoegen", booking()).await.id();
    assert!(approvals.decide(unknown, true, now_ms()));
    fake.ended(unknown).await;
    approvals.settle(unknown, now_ms() - 100 * DAY).unwrap();
    let whole = talk.call("factuur_mailen", mail()).await.id();
    assert!(approvals.decide(whole, false, now_ms()));
    assert_eq!(approvals.forget_contents(now_ms(), 90), 2);
    assert_eq!((refused, unknown, whole), (1, 2, 3));
    save(&fake.state);
    super::disk::copy(&fake.dir, &to);
}

#[tokio::test]
#[ignore = "by hand, after cut_down_writes and EB MCP 0.9.1"]
async fn cut_down_reads() {
    let from = std::path::PathBuf::from(std::env::var("EB_DIR").unwrap());
    let fake = Fake::new(Rights::ASK).await;
    let again = fake.started_from(copied(&from)).await;
    let approvals = &again.state.approvals;
    let of = |id: u64| approvals.get(id).unwrap();
    for (id, status, title) in [
        (1, Status::Refused, "Factuur mailen"),
        (2, Status::Unknown, "Mutatie toevoegen"),
    ] {
        let detail = of(id);
        assert_eq!(
            (detail.record.status, detail.record.proposal.title.as_str()),
            (status, title)
        );
        assert_eq!(holds(&serde_json::to_string(&detail).unwrap()), [""; 0]);
    }
    assert_eq!(of(3).record.status, Status::Refused);
    assert!(!of(3).args.is_null());
    // 0.9.1 dropped the mark, and it comes back with the next time that is looked. That the second one was settled is gone too.
    assert_eq!(approvals.forget_contents(now_ms(), 90), 1);
    assert!(of(1).record.forgotten && !of(2).record.forgotten);
}

/// What is not over cannot be looked at yet, and it says which of the two it is.
#[tokio::test]
async fn settling_says_why_not() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let approvals = &fake.state.approvals;
    let why = approvals.settle(id, now_ms()).unwrap_err();
    assert!(
        why.contains("wacht nog") && !why.contains("al bekend"),
        "{why}"
    );
    assert!(approvals.decide(id, false, now_ms()));
    let why = approvals.settle(id, now_ms()).unwrap_err();
    assert!(why.contains("al bekend"), "{why}");
}

/// A number that was given out and is gone may have been carried out: no tool says of it that it never was, also after a restart.
#[tokio::test]
async fn a_number_that_was_cleared_is_not_one_that_never_was() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    fake.state.set_chat_approval(true);
    let talk = fake.talk().await;
    let said = talk.asked("factuur_mailen", mail(), "accept", || {}).await;
    assert!(!said.error, "{}", said.text);
    let id = fake.state.approvals.last_id();
    assert_eq!(fake.state.approvals.clear().unwrap(), 1);
    let again = fake.killed_and_started_as_server().await;
    again.state.set_chat_approval(true);
    for state in [&fake, &again] {
        let talk = state.talk().await;
        for (tool, more) in [
            ("akkoord_status", json!({})),
            ("akkoord_opnieuw_vragen", json!({})),
            ("akkoord_intrekken", json!({})),
            ("akkoord_geven", json!({"antwoord_van_de_gebruiker": "ja"})),
        ] {
            let of = async |id: u64| {
                let mut call = more.clone();
                call["voorstel_id"] = json!(id);
                let said = talk.call(tool, call).await;
                assert!(said.error, "{tool}: {}", said.text);
                said.text
            };
            let gone = of(id).await;
            assert!(
                gone.contains("leeggemaakt")
                    && gone.contains("kan zijn uitgevoerd")
                    && gone.contains("NIET zomaar opnieuw"),
                "{tool}: {gone}"
            );
            for never in [0, id + 1] {
                assert!(
                    of(never).await.contains("Er is geen voorstel met id"),
                    "{tool}"
                );
            }
        }
    }
}

/// Done, but for a part of it: that stays with the outcome, in words that name nothing. And after Leegmaken of one that was carried
/// out while another waited, not even the name of what it was about is left.
#[tokio::test]
async fn what_is_left_names_nothing() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let state = &fake.state;
    // The booking stands, and its file does not come along.
    fake.answer(
        "POST folder/upload",
        json!({"errorMessage": "vol", "saved": false}),
    );
    let mut call = booking();
    call["bijlage_base64"] = json!("JVBERi0xLjQ=");
    call["bijlage_naam"] = json!("bon-hunter.pdf");
    let part = talk.call("mutatie_toevoegen", call).await.id();
    assert!(state.approvals.decide(part, true, now_ms()));
    let record = fake.ended(part).await;
    assert_eq!(record.status, Status::Done);
    assert!(record.note.is_some(), "{record:?}");
    // One that waits, asked before the mail that is carried out.
    let waits = talk.call("mutatie_toevoegen", booking()).await.id();
    let mailed = talk.call("factuur_mailen", mail()).await.id();
    assert!(state.approvals.decide(mailed, true, now_ms()));
    assert_eq!(fake.ended(mailed).await.status, Status::Done);
    let text = |id: u64| serde_json::to_string(&state.approvals.get(id).unwrap()).unwrap();
    assert!(text(mailed).contains("factuur F00012"));
    state.approvals.clear().unwrap();
    assert_eq!(state.approvals.count(), 1, "{waits} waits");
    let left = text(mailed);
    assert!(state.approvals.get(mailed).unwrap().record.forgotten);
    assert!(!left.contains("F00012"), "{left}");

    let fresh = Fake::new(Rights::ASK).await.serve(false).await;
    fresh.answer(
        "POST folder/upload",
        json!({"errorMessage": "vol", "saved": false}),
    );
    let mut call = booking();
    call["bijlage_base64"] = json!("JVBERi0xLjQ=");
    call["bijlage_naam"] = json!("bon-hunter.pdf");
    let id = fresh
        .talk()
        .await
        .call("mutatie_toevoegen", call)
        .await
        .id();
    assert!(fresh.state.approvals.decide(id, true, now_ms()));
    fresh.ended(id).await;
    assert_eq!(
        fresh
            .state
            .approvals
            .forget_contents(now_ms() + 91 * DAY, 90),
        1
    );
    let record = fresh.state.approvals.get(id).unwrap().record;
    assert_eq!(
        record.note.as_deref(),
        Some("Een deel van deze wijziging is niet uitgevoerd.")
    );
}
