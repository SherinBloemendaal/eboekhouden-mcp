use super::*;
use crate::approvals::{Approvals, Decision, history_file, scrub};
use crate::proposals::{Folder, NotOpen};

pub(super) fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

pub(super) fn copied(from: &std::path::Path) -> std::path::PathBuf {
    let to = std::env::temp_dir().join(format!("ebmcp-again-{}", Uuid::new_v4()));
    copy(from, &to);
    to
}

impl Fake {
    /// EB MCP killed at this very moment and started again: a new one, on what the disk has now and nothing else.
    pub(super) async fn killed_and_started(&self) -> Fake {
        self.started_from(copied(&self.dir)).await
    }

    pub(super) async fn killed_and_started_as_server(&self) -> Fake {
        self.started_as(copied(&self.dir), true, |_| {}).await
    }

    pub(super) async fn started_from(&self, dir: std::path::PathBuf) -> Fake {
        self.started_as(dir, false, |_| {}).await
    }

    /// The same with settings of its own, as the program has them before it takes up what was kept. `server`: with
    /// Akkoord via de client.
    pub(super) async fn started_as(
        &self,
        dir: std::path::PathBuf,
        server: bool,
        settings: impl FnOnce(&AppState),
    ) -> Fake {
        let state = started_with(&dir, &self.base, |state| {
            if server {
                state.set_headless();
                state.set_client_approval(ClientApproval::All);
            }
            settings(state);
        });
        Fake {
            base: self.base.clone(),
            dir,
            state,
            account: self.account.clone(),
            answers: self.answers.clone(),
            asked: self.asked.clone(),
            sent: self.sent.clone(),
            go_on: self.go_on.clone(),
            meanwhile: self.meanwhile.clone(),
            from: self.from.clone(),
            url: String::new(),
            http: self.http.clone(),
            token: self.token.clone(),
        }
        .serve(server)
        .await
    }

    pub(super) fn on_disk(&self, name: &str) -> std::path::PathBuf {
        Folder::path(&self.dir).join(name)
    }

    pub(super) async fn until_sent(&self) {
        let sent = async {
            while self.sent().is_empty() {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), sent)
            .await
            .expect("nothing was sent");
    }

    pub(super) fn status(&self, id: u64) -> Status {
        self.state.approvals.get(id).unwrap().record.status
    }
}

/// A proposal waits on over a restart, with its file, its number and its place in the log; a yes then sends it once.
#[tokio::test]
async fn what_waits_goes_on_waiting_after_a_restart() {
    use base64::Engine;
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let path = fake.dir.join("bon.pdf");
    std::fs::write(&path, b"%PDF-1.4 bon").unwrap();
    let id = talk
        .call("archief_uploaden", json!({"pad": path.to_str().unwrap()}))
        .await
        .id();
    fake.state.log.save().unwrap();
    let before = fake.state.approvals.list();
    std::fs::remove_file(&path).unwrap();

    let again = fake.killed_and_started().await;
    let after = again.state.approvals.list();
    assert_eq!(
        serde_json::to_value(&after).unwrap(),
        serde_json::to_value(&before).unwrap(),
        "the user sees the very same"
    );
    let (_, preview) = again.state.approvals.waiting_file(id).unwrap();
    assert_eq!(&*preview, b"%PDF-1.4 bon");
    let entry = again.state.approvals.get(id).unwrap().log_id.unwrap();
    let outcome = |state: &AppState| match state.log.get(entry) {
        Some(crate::reqlog::Entry::Mcp(e)) => e.outcome,
        other => panic!("{other:?}"),
    };
    assert_eq!(outcome(&again.state), crate::reqlog::Outcome::Waiting);
    assert!(again.state.approvals.decide(id, true, now_ms()));
    assert_eq!(again.ended(id).await.status, Status::Done);
    assert_eq!(outcome(&again.state), crate::reqlog::Outcome::Ok);
    assert_eq!(again.sent().len(), 1);
    assert_eq!(
        again.sent()[0].1["data"],
        base64::engine::general_purpose::STANDARD.encode(b"%PDF-1.4 bon")
    );
    // Over: once the history has it, nothing of it is left in the folder.
    again.state.approvals.save().unwrap();
    assert!(!again.on_disk(&format!("proposal-{id}.json")).exists());
    assert!(!again.on_disk(&format!("proposal-{id}.file")).exists());
    let third = again.killed_and_started().await;
    assert_eq!(third.status(id), Status::Done);
    assert_eq!(third.state.approvals.count(), 0);
}

/// Killed between the request and its answer: `onbekend`, with where to look, and never sent again. Also a change that
/// needed no approval, and whether the history was saved in between or not.
#[tokio::test]
async fn killed_between_the_request_and_the_answer_it_is_unknown() {
    for (rights, saved) in [
        (Rights::ASK, false),
        (Rights::ASK, true),
        (Rights::AUTO, false),
        (Rights::AUTO, true),
    ] {
        let fake = Fake::new(rights).await.serve(false).await;
        fake.answer("POST mutatie", json!({"__wait": true}));
        let talk = fake.talk().await;
        let id = if rights == Rights::ASK {
            let id = talk.call("mutatie_toevoegen", booking()).await.id();
            assert!(fake.state.approvals.decide(id, true, now_ms()));
            fake.until_sent().await;
            id
        } else {
            tokio::select! {
                _ = talk.call("mutatie_toevoegen", booking()) => panic!("it was answered"),
                _ = fake.until_sent() => {}
            }
            fake.state.approvals.last_id()
        };
        if saved {
            fake.state.approvals.save().unwrap();
        }
        let again = fake.killed_and_started().await;
        let record = again.state.approvals.get(id).unwrap().record;
        assert_eq!(
            record.status,
            Status::Unknown,
            "{rights:?} {saved}: {record:?}"
        );
        let note = record.note.unwrap();
        assert!(
            note.contains("in e-Boekhouden bij de mutaties") && note.contains("kan eerder zijn"),
            "{note}"
        );
        assert_eq!(again.state.approvals.count(), 0);
        assert!(!again.state.approvals.decide(id, true, now_ms()));
        let status = again
            .talk()
            .await
            .call("akkoord_status", json!({"voorstel_id": id}))
            .await
            .json();
        assert_eq!(status["status"], "onbekend", "{status}");
        assert!(
            status["resultaat"]["let_op"]
                .as_str()
                .unwrap()
                .contains("NIET opnieuw")
        );
        assert_eq!(again.sent().len(), 1, "never a second time");
        // And it stays so.
        again.state.approvals.save().unwrap();
        assert_eq!(again.killed_and_started().await.status(id), Status::Unknown);
    }
}

/// Killed after the yes and before the request: nothing went out, so it waits again, for a yes of its own.
#[tokio::test]
async fn killed_while_it_was_looked_at_it_waits_again() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let line = fake.answers.lock().unwrap()["GET import/gridtable"].clone();
    fake.answer("GET import/gridtable", json!({"__wait": true}));
    let looks = fake.asked.lock().unwrap().len();
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    while fake.asked.lock().unwrap().len() < looks + 3 {
        tokio::task::yield_now().await;
    }
    fake.state.approvals.save().unwrap();
    assert_eq!(fake.status(id), Status::Running);

    let again = fake.killed_and_started().await;
    let record = again.state.approvals.get(id).unwrap().record;
    assert_eq!((record.status, record.decision), (Status::Waiting, None));
    assert!(fake.sent().is_empty(), "the yes from before sends nothing");
    fake.answer("GET import/gridtable", line);
    assert!(again.state.approvals.decide(id, true, now_ms()));
    assert_eq!(again.ended(id).await.status, Status::Done);
    assert_eq!(again.sent().len(), 1);
}

/// A no counts from the moment it was given, also when the program is killed before the history was saved.
#[tokio::test]
async fn a_no_is_still_a_no_after_a_kill() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    fake.state.approvals.save().unwrap();
    assert!(fake.state.approvals.decide(id, false, now_ms()));
    let again = fake.killed_and_started().await;
    assert_eq!(again.status(id), Status::Refused);
    assert_eq!(again.state.approvals.count(), 0);
    assert!(!again.state.approvals.decide(id, true, now_ms()));
}

/// The way back: EB MCP 0.9.1 knows no such files and lets what waited lapse. What it told an agent has ended does
/// not come back with the new one.
#[tokio::test]
async fn what_an_older_version_let_lapse_does_not_come_back() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    fake.state.approvals.save().unwrap();
    let dir = copied(&fake.dir);
    // As 0.9.1 starts: the history alone.
    let older = Approvals::default();
    older.open(history_file(&dir));
    assert_eq!(older.get(id).unwrap().record.status, Status::Lapsed);
    older.save().unwrap();
    let again = fake.started_from(dir).await;
    assert_eq!(again.status(id), Status::Lapsed);
    assert_eq!(again.state.approvals.count(), 0);
    assert!(!again.on_disk(&format!("proposal-{id}.json")).exists());
}

/// The account list as it is at the start counts: on a server a right only changes with a restart.
#[tokio::test]
async fn a_restart_ends_what_the_account_does_not_allow_any_more() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let mail = talk.call("factuur_mailen", mail()).await.id();
    let book = talk.call("mutatie_toevoegen", booking()).await.id();
    fn edit(
        change: impl FnOnce(&crate::accounts::AccountStore, Uuid),
    ) -> impl FnOnce(&std::path::Path) {
        |dir| {
            let accounts = crate::accounts::AccountStore::open(dir).unwrap();
            let id = accounts.list()[0].id;
            change(&accounts, id);
        }
    }
    let no_mail = Rights {
        send: Level::Off,
        ..Rights::ASK
    };
    type Edit = Box<dyn FnOnce(&std::path::Path)>;
    let cases: [(Edit, Status, Status); 3] = [
        (
            Box::new(edit(move |a, id| {
                a.update_as_it_is(id, input(no_mail)).unwrap();
            })),
            Status::Refused,
            Status::Waiting,
        ),
        (
            Box::new(edit(|a, id| {
                a.remove(id).unwrap();
            })),
            Status::Refused,
            Status::Refused,
        ),
        (
            Box::new(edit(|a, id| {
                let other = AccountInput {
                    username: "sem@studionoord.example".into(),
                    ..input(Rights::ASK)
                };
                a.update_as_it_is(id, other).unwrap();
            })),
            Status::Lapsed,
            Status::Lapsed,
        ),
    ];
    for (change, mailed, booked) in cases {
        let dir = copied(&fake.dir);
        change(&dir);
        let again = fake.started_from(dir).await;
        assert_eq!((again.status(mail), again.status(book)), (mailed, booked));
        assert!(!again.state.approvals.decide(mail, true, now_ms()));
    }
    assert!(fake.sent().is_empty());
}

/// Seven days, whether the program ran all that time or not.
#[tokio::test]
async fn a_proposal_waits_seven_days_and_no_longer() {
    const DAY: u64 = 24 * 60 * 60 * 1000;
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let said = talk.call("mutatie_toevoegen", booking()).await;
    let id = said.id();
    assert!(said.json()["wacht_tot"].is_string(), "{}", said.text);
    let proposal = fake.state.approvals.list().remove(0);
    let until = proposal.expires_at.unwrap();
    assert_eq!(until - proposal.asked_at, 7 * DAY);
    assert_eq!(fake.state.approvals.expire(until - 1), 0);
    let copy = fake.killed_and_started().await;
    // A yes that comes too late counts for nothing, also when nothing cleaned up yet.
    assert!(!copy.state.approvals.decide(id, true, until));
    assert_eq!(copy.status(id), Status::Lapsed);
    assert_eq!(fake.state.approvals.expire(until), 1);
    let record = fake.state.approvals.get(id).unwrap().record;
    assert_eq!(
        (record.status, record.decision),
        (Status::Lapsed, Some(Decision::Lapsed))
    );
    assert!(record.error.unwrap().contains("een week"));
    assert!(fake.sent().is_empty());
}

/// The files are for their user only and hold the arguments whole; nothing else does. No session, token or password
/// is in them.
#[tokio::test]
async fn the_files_are_private_and_nothing_of_them_goes_elsewhere() {
    use base64::Engine;
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    // Large enough that the history cuts it short.
    let bytes: Vec<u8> = (0..400_000u32).map(|n| (n * 31 % 251) as u8).collect();
    let whole = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let id = talk
        .call(
            "archief_uploaden",
            json!({"inhoud_base64": whole, "naam": "bon.pdf"}),
        )
        .await
        .id();
    // e-Boekhouden's own answer can hold something under such a name.
    fake.answer(
        "GET relatie/3",
        json!({"id": 3, "bedrijf": "De Eik", "email": "info@deeik.example", "portaalWachtwoord": "hunter2"}),
    );
    let mailed = talk.call("factuur_mailen", mail()).await.id();
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&Folder::path(&fake.dir)), 0o700);
        for name in [
            format!("proposal-{id}.json"),
            format!("proposal-{id}.file"),
            format!("proposal-{mailed}.json"),
        ] {
            assert_eq!(mode(&fake.on_disk(&name)), 0o600, "{name}");
        }
    }
    let left: Vec<_> = std::fs::read_dir(Folder::path(&fake.dir))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".tmp"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    let text = std::fs::read_to_string(fake.on_disk(&format!("proposal-{id}.json"))).unwrap();
    assert!(text.contains(&whole), "whole, to run it again");
    let both =
        text + &std::fs::read_to_string(fake.on_disk(&format!("proposal-{mailed}.json"))).unwrap();
    for secret in [
        "hunter2",
        "jwt",
        TOKEN,
        &talk.session,
        "lisa@studionoord.example\"",
    ] {
        // The sender of the mail is that address too, and is shown: as part of a line, never alone as a sign-in.
        if secret.starts_with("lisa") {
            assert!(!both.contains(&format!("\"username\":\"{secret}")));
        } else {
            assert!(!both.contains(secret), "{secret} is on the disk");
        }
    }
    // The history, the request log and what an agent is told have it cut short, as before.
    fake.state.approvals.save().unwrap();
    fake.state.log.save().unwrap();
    let status = talk
        .call("akkoord_status", json!({"voorstel_id": id}))
        .await
        .text;
    let lines = |file: std::path::PathBuf| {
        let mut text = String::new();
        std::io::Read::read_to_string(
            &mut flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap()),
            &mut text,
        )
        .unwrap();
        text
    };
    for text in [
        status,
        lines(history_file(&fake.dir)),
        lines(crate::logstore::log_file(&fake.dir)),
        serde_json::to_string(&fake.state.approvals.get(id).unwrap()).unwrap(),
    ] {
        assert!(!text.contains(&whole));
    }
    // What stands in for the secret still tells one from another.
    fake.answer(
        "GET relatie/3",
        json!({"id": 3, "bedrijf": "De Eik", "email": "info@deeik.example", "portaalWachtwoord": "hunter3"}),
    );
    assert!(fake.state.approvals.decide(mailed, true, now_ms()));
    let now = waits_again(&fake.state, mailed).await;
    assert!(now.stopped.is_some());
    assert!(!format!("{now:?}").contains("hunter"));
}

/// Arguments with something that looks like a secret are not written down: the proposal waits as long as the program runs.
#[tokio::test]
async fn arguments_with_a_secret_stay_off_the_disk() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let raw = json!({"opmaak": {"sessionHash": "abc123"}});
    assert_ne!(scrub(&raw), raw);
    let (proposal, _heard) = fake
        .state
        .approvals
        .ask(
            crate::approvals::Ask {
                account_id: fake.account.id,
                account: "Studio Noord".into(),
                client: "Claude".into(),
                tool: "sjabloon_wijzigen".into(),
                title: "Sjabloon".into(),
                lines: Vec::new(),
                danger: false,
                file: None,
                statement: None,
                facts: None,
                label: String::new(),
                batch: None,
            },
            crate::approvals::Technical {
                args: raw.clone(),
                body: Value::Null,
                log_id: None,
                conversation: None,
                again: crate::approvals::Again {
                    raw,
                    ..Default::default()
                },
                known: Default::default(),
            },
            None,
            now_ms(),
        )
        .unwrap();
    assert_eq!(fake.state.approvals.count(), 1);
    assert!(
        !fake
            .on_disk(&format!("proposal-{}.json", proposal.id))
            .exists()
    );
}

/// A file that was changed or cut short is not run. Nobody can say how far it was, so it is `onbekend`.
#[tokio::test]
async fn a_file_that_is_not_what_was_written_is_never_run() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call(
            "archief_uploaden",
            json!({"inhoud_base64": "JVBERi0xLjQ=", "naam": "bon.pdf"}),
        )
        .await
        .id();
    fake.state.approvals.save().unwrap();
    let json = format!("proposal-{id}.json");
    let file = format!("proposal-{id}.file");
    for (name, change) in [(&json, "Bon.pdf"), (&json, ""), (&file, "%PDF-1.5")] {
        let dir = copied(&fake.dir);
        let path = Folder::path(&dir).join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        let changed = match change {
            "Bon.pdf" => text.replace("bon.pdf", "Bon.pdf"),
            "" => text[..text.len() / 2].to_owned(),
            other => other.to_owned(),
        };
        assert_ne!(changed, text);
        std::fs::write(&path, changed).unwrap();
        let again = fake.started_from(dir).await;
        assert_eq!(again.state.approvals.count(), 0, "{name} {change:?}");
        assert_eq!(again.status(id), Status::Unknown);
        assert!(
            again.on_disk(&format!("{name}.damaged")).exists(),
            "kept to look at"
        );
    }
}

/// Killed in the middle of writing: the new file is only half there, under another name, and the whole one is still in its
/// place. That is what counts, and nothing half written stays.
#[tokio::test]
async fn a_half_written_file_changes_nothing_and_does_not_stay() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call(
            "archief_uploaden",
            json!({"inhoud_base64": "JVBERi0xLjQ=", "naam": "bon.pdf"}),
        )
        .await
        .id();
    let dir = copied(&fake.dir);
    let folder = Folder::path(&dir);
    let whole = std::fs::read(folder.join(format!("proposal-{id}.json"))).unwrap();
    let half = folder.join(format!(".proposal-{id}.json.{}.tmp", Uuid::new_v4()));
    std::fs::write(&half, &whole[..whole.len() / 2]).unwrap();
    // The bytes are written first: killed right after that, there is no proposal that has them.
    let alone = folder.join(format!("proposal-{}.file", id + 1));
    std::fs::write(&alone, b"%PDF-1.4 ander").unwrap();
    // Set aside by a start of long ago, and by one of just now.
    let (old, new) = (
        folder.join("proposal-1000.json.damaged"),
        folder.join("proposal-1001.json.damaged"),
    );
    for path in [&old, &new] {
        std::fs::write(path, b"x").unwrap();
    }
    let week = Duration::from_secs(8 * 24 * 60 * 60);
    std::fs::File::options()
        .append(true)
        .open(&old)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - week)
        .unwrap();
    let again = fake.started_from(dir).await;
    assert_eq!(again.status(id), Status::Waiting);
    assert_eq!(
        [half.exists(), alone.exists(), old.exists(), new.exists()],
        [false, false, false, true]
    );
    assert!(again.on_disk(&format!("proposal-{id}.file")).exists());
    assert!(again.state.approvals.decide(id, true, now_ms()));
    assert_eq!(again.ended(id).await.status, Status::Done);
}

/// Writes a proposal in the folder over as another program would have: whole, with the sum that belongs to it.
pub(super) fn rewritten(dir: &std::path::Path, id: u64, format: u64, change: impl Fn(&mut Value)) {
    let path = Folder::path(dir).join(format!("proposal-{id}.json"));
    let text = std::fs::read_to_string(&path).unwrap();
    let mut saved: Value = serde_json::from_str(text.split_once('\n').unwrap().1).unwrap();
    change(&mut saved);
    let content = saved.to_string();
    let header = json!({"format": format, "sha256": crate::proposals::sha256(content.as_bytes())});
    std::fs::write(&path, format!("{header}\n{content}")).unwrap();
}

/// A proposal of another version of the program. In a format this one does not know it is not read and not run, and nobody can
/// say how far it was. In the format it knows it is only ever compared: what this version makes of it is another change, or
/// none at all, and then nothing goes out for the yes to what it was.
#[tokio::test]
async fn a_proposal_of_another_version_is_never_sent_as_it_was() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    fake.state.approvals.save().unwrap();

    let dir = copied(&fake.dir);
    rewritten(&dir, id, 2, |_| {});
    let again = fake.started_from(dir).await;
    assert_eq!(again.status(id), Status::Unknown);
    assert!(!again.state.approvals.decide(id, true, now_ms()));

    // The same, with a field missing that this version needs.
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        saved["waiting"].as_object_mut().unwrap().remove("seen");
    });
    let again = fake.started_from(dir).await;
    assert_eq!(again.status(id), Status::Unknown);

    // It wrote a line another way.
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        saved["waiting"]["shown"]["lines"][0]["value"] = json!("zoals het vroeger stond");
        saved["waiting"]["seen"] = saved["waiting"]["shown"].clone();
    });
    let again = fake.started_from(dir).await;
    assert!(again.state.approvals.decide(id, true, now_ms()));
    let now = waits_again(&again.state, id).await;
    assert_eq!(now.revision, 2);
    assert!(now.lines[0].value.contains("vroeger"), "{:?}", now.lines[0]);

    // It had a tool that is not there any more.
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        assert_eq!(saved["detail"]["tool"], "mutatie_toevoegen");
        saved["detail"]["tool"] = json!("mutatie_van_vroeger");
    });
    let again = fake.started_from(dir).await;
    assert!(again.state.approvals.decide(id, true, now_ms()));
    let now = waits_again(&again.state, id).await;
    assert!(
        now.lines[0]
            .value
            .contains("deze versie van EB MCP kan dit voorstel niet meer uitvoeren"),
        "{now:?}"
    );
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
}

/// What a look found is still there after a restart: what differs is told against what the user last said yes to, and a yes
/// without a version does not count for it.
#[tokio::test]
async fn what_was_seen_and_what_differs_outlive_a_restart() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let total = |total: f64| json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": total});
    fake.answer("GET factuur/12", total(500.0));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let second = waits_again(&fake.state, id).await;

    let again = fake.killed_and_started().await;
    let after = again.state.approvals.list().remove(0);
    assert_eq!((after.revision, &after.lines), (2, &second.lines));
    assert!(
        !again.state.approvals.decide(id, true, now_ms()),
        "no version named"
    );
    // It became another one again: told against the 121 the yes was for, not against the 500 nobody answered.
    fake.answer("GET factuur/12", total(700.0));
    again.state.approvals.look(id).unwrap().await.unwrap();
    let said = again.state.approvals.list().remove(0).lines[0]
        .value
        .clone();
    assert!(
        said.contains("was 121,00, is nu 700,00") && said.contains("dan wat je eerder zag"),
        "{said}"
    );
    again
        .state
        .approvals
        .approve_shown(id, 3, now_ms())
        .unwrap();
    assert_eq!(again.ended(id).await.status, Status::Done);
    assert_eq!(again.sent().len(), 1);
}

/// Killed in the middle of a bulk mail: each of its invoices may be mailed, and that is still known after the restart. The
/// warning on a proposal outlives one as well.
#[tokio::test]
async fn an_invoice_of_a_bulk_mail_that_was_cut_off_is_remembered() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    fake.answer("POST factuur/mail", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    fake.until_sent().await;
    let again = fake.killed_and_started().await;
    assert_eq!(again.status(id), Status::Unknown);
    let one = again
        .talk()
        .await
        .call(
            "factuur_mailen",
            json!({"id": 13, "onderwerp": "Nogmaals", "bericht": "Anders"}),
        )
        .await
        .id();
    let third = again.killed_and_started().await;
    for state in [&again.state, &third.state] {
        let lines = state.approvals.get(one).unwrap().record.proposal.lines;
        assert!(
            lines
                .iter()
                .any(|l| l.label == "Let op, al eerder verstuurd"
                    && l.value.contains(&format!("voorstel {id} (gevraagd op "))
                    && l.value.contains("«factuur F00013»")),
            "{lines:?}"
        );
    }
    // Also when its lines are made anew, since the invoice became another one.
    fake.answer(
        "GET factuuritem/griditems 13",
        json!([{"id": 13, "prijs": 900.0}]),
    );
    third.state.approvals.look(one).unwrap().await.unwrap();
    let now = third.state.approvals.get(one).unwrap().record.proposal;
    assert_eq!(now.revision, 2);
    assert!(
        now.lines
            .iter()
            .any(|l| l.label == "Let op, al eerder verstuurd"),
        "{:?}",
        now.lines
    );
}

/// Whose word may approve it has to be on the disk. When that cannot be written the proposal does not outlive the program,
/// or after a restart the word of the client would do.
#[tokio::test]
async fn a_question_that_cannot_be_noted_does_not_outlive_the_program() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    fake.state.approvals.save().unwrap();
    fake.state.approvals.disk_full_for_test(true);
    fake.state.approvals.put_question(id, None).unwrap();
    assert_eq!(fake.status(id), Status::Waiting, "as long as it runs");
    let again = fake.killed_and_started().await;
    assert_eq!(again.status(id), Status::Lapsed);
}

/// The disk gets full after the request left. What came of it cannot be written, and the file goes on saying that it was sent:
/// after a restart nobody knows, and nobody reads that nothing was changed. A no that cannot be written is never a proposal
/// that waits again.
#[tokio::test]
async fn an_outcome_that_cannot_be_written_is_unknown_after_a_restart() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let refused = talk.call("factuur_mailen", mail()).await.id();
    // The history on the disk says that both wait.
    fake.state.approvals.save().unwrap();
    fake.answer("POST mutatie", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    fake.until_sent().await;
    fake.state.approvals.disk_full_for_test(true);
    fake.go_on.add_permits(1);
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert!(fake.state.approvals.decide(refused, false, now_ms()));

    let again = fake.killed_and_started().await;
    assert_eq!(again.status(id), Status::Unknown);
    assert_eq!(again.status(refused), Status::Lapsed);
    assert_eq!(again.state.approvals.count(), 0);
    // Once there is room the history has the outcome, and the file goes.
    fake.state.approvals.disk_full_for_test(false);
    fake.state.approvals.save().unwrap();
    assert!(!fake.on_disk(&format!("proposal-{id}.json")).exists());
    assert_eq!(fake.killed_and_started().await.status(id), Status::Done);
}

/// A disk that is full: nothing goes up and nothing leaves, what was there stays whole, and it goes on when there is room.
/// Run it with TMPDIR on a small disk of its own.
#[ignore = "needs a small disk to fill (docs/APPROVAL.md)"]
#[tokio::test]
async fn nothing_waits_or_leaves_on_a_full_disk() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let filler = fake.dir.join("vol");
    let mut file = std::fs::File::create(&filler).unwrap();
    let mut size = 1 << 20;
    while size > 0 {
        if std::io::Write::write_all(&mut file, &vec![0; size]).is_err() {
            size /= 2;
        }
    }
    assert!(std::fs::write(fake.dir.join("proef"), [0; 64]).is_err());
    let said = talk.call("factuur_mailen", mail()).await;
    assert!(
        said.error && said.text.contains("niet op de schijf bewaren"),
        "{}",
        said.text
    );
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let now = waits_again(&fake.state, id).await;
    assert!(
        now.lines[0].value.contains("niet op de schijf vastleggen"),
        "{now:?}"
    );
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    assert!(fake.state.approvals.save().is_err());
    drop(file);
    std::fs::remove_file(&filler).unwrap();
    let again = fake.killed_and_started().await;
    assert_eq!(again.status(id), Status::Waiting);
    assert!(again.state.approvals.decide(id, true, now_ms()));
    assert_eq!(again.ended(id).await.status, Status::Done);
    assert_eq!(again.sent().len(), 1);
}

/// One program at a time has the folder.
#[tokio::test]
async fn a_second_program_does_not_get_the_folder() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let second = Approvals::default();
    assert!(matches!(second.open_in(&fake.dir), Err(NotOpen::InUse)));
    assert_eq!(second.count(), 0);
    assert_eq!(fake.state.approvals.count(), 1);
}

/// What cannot be written down does not wait and does not leave.
#[tokio::test]
async fn nothing_waits_or_leaves_that_is_not_on_the_disk() {
    use std::os::unix::fs::PermissionsExt;
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let folder = Folder::path(&fake.dir);
    let mode =
        |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    mode(0o500);
    if std::fs::write(folder.join("proef"), b"").is_ok() {
        // Run as root: no folder is closed to it.
        return;
    }
    let said = talk.call("factuur_mailen", mail()).await;
    assert!(
        said.error && said.text.contains("niet op de schijf bewaren"),
        "{}",
        said.text
    );
    assert_eq!(fake.state.approvals.count(), 1);
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let now = waits_again(&fake.state, id).await;
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    assert!(
        now.lines[0].value.contains("niet op de schijf vastleggen"),
        "{:?}",
        now.lines[0]
    );
    mode(0o700);
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1);
}

/// A question nobody answers is no no: it goes on waiting, the agent hears `wacht` with the number, and hears the
/// outcome later. Only the user's own answer approves it, never what a client says he said.
#[tokio::test]
async fn a_question_without_an_answer_goes_on_waiting() {
    let fake = Fake::new(Rights::ASK).await;
    fake.state.set_chat_approval(true);
    let fake = fake.serve(true).await;
    let talk = fake.talk().await;
    let said = talk
        .asked("mutatie_toevoegen", booking(), "cancel", || {})
        .await;
    assert!(!said.error, "{}", said.text);
    let id = said.id();
    assert!(said.json()["wacht_tot"].is_string());
    assert!(said.text.contains("akkoord_status"), "{}", said.text);
    assert_eq!(fake.status(id), Status::Waiting);
    let given = talk
        .call(
            "akkoord_geven",
            json!({"voorstel_id": id, "antwoord_van_de_gebruiker": "ja"}),
        )
        .await;
    assert!(
        given.error
            && given
                .text
                .contains("wat jij namens de gebruiker doorgeeft telt niet"),
        "{}",
        given.text
    );
    assert!(fake.sent().is_empty());

    // The client that goes away in the middle of the question leaves it waiting as well.
    let mut other = booking();
    other["omschrijving"] = json!("Tol");
    let mut call = fake
        .post(Some(&talk.session), json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "mutatie_toevoegen", "arguments": other}}))
        .await;
    let mut text = String::new();
    while !text.contains("elicitation/create") {
        text.push_str(&String::from_utf8_lossy(
            &call.chunk().await.unwrap().unwrap(),
        ));
    }
    drop(call);
    let left = fake.state.approvals.last_id();
    assert_ne!(left, id);
    assert_eq!(fake.status(left), Status::Waiting);

    // The restart does not make it anybody else's to approve, and the question can be put again.
    let dir = copied(&fake.dir);
    let state = started(&dir, &fake.base);
    assert!(state.approvals.by_question(id));
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
    let said = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id": id}),
            "accept",
            || {},
        )
        .await;
    assert!(!said.error && said.text.contains("3908"), "{}", said.text);
    assert_eq!(fake.sent().len(), 1);
    // A real no is a refusal.
    let said = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id": left}),
            "decline",
            || {},
        )
        .await;
    assert!(said.error);
    assert_eq!(fake.ended(left).await.status, Status::Refused);
    assert_eq!(fake.sent().len(), 1);
}

/// A statement comes back as the user left it on the sheet, and that is what a yes sends.
#[tokio::test]
async fn a_statement_comes_back_as_it_was_on_the_sheet() {
    use crate::statement::{Edit, Test};
    use base64::Engine;
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer(
        "GET grootboekrekening/bankgiro",
        json!([{"id": 11, "code": "1010", "omschrijving": "Bank", "inactief": false}]),
    );
    let csv = "Datum;Omschrijving;Bedrag\n01-02-2026;Bakker;-1,50\n02-02-2026;BETALING;10,00\n";
    let id = fake
        .talk()
        .await
        .call(
            "afschrift_inlezen",
            json!({"rekening": "1010", "naam": "kaart.csv", "inhoud_base64": base64::engine::general_purpose::STANDARD.encode(csv)}),
        )
        .await
        .id();
    let edit = Edit::AddRule {
        test: Test::Contains {
            text: "betaling".into(),
        },
    };
    let view = fake
        .state
        .approvals
        .statement_edit(id, 1, edit, crate::approvals::nothing_before)
        .unwrap()
        .unwrap();
    let again = fake.killed_and_started().await;
    assert_eq!(again.state.approvals.statement(id), Some(view.clone()));
    assert_eq!(view.totals.included, 1);
    assert_eq!(
        again
            .state
            .approvals
            .job(id, crate::approvals::Turn::Look(view.revision))
            .unwrap()
            .statement
            .unwrap()
            .chosen()
            .len(),
        1
    );
}
