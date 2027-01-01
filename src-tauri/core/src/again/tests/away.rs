//! Taking a company away in Gideon: with a made-up checker, and the switch of the management on. Nothing of it reaches e-Boekhouden.

use std::os::unix::fs::PermissionsExt;

use super::socket::{Answer, Open, example, is};
use super::*;
use crate::accounts::Level;
use crate::owner::switch::COMPANIES;
use crate::yes::{Checker, LIFE};

fn checker(fake: &Fake) -> Checker {
    let program = fake.dir.join("gideon-yes");
    let text = "#!/bin/sh\nread -r all\n[ -f \"$(dirname \"$0\")/slow\" ] && sleep 1\ncase \"$all\" in\n*'\"signature\":\"good\"'*) echo '{\"good\": true, \"device\": \"Wachtwoord\"}' ;;\n*) echo '{\"good\": false, \"why\": \"signature\"}' ;;\nesac\n";
    std::fs::write(&program, text).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    Checker {
        program,
        wait: Duration::from_secs(5),
    }
}

/// With the switch of the management as it is said, and no other way to a yes.
async fn open(fake: Fake, on: bool) -> Open {
    let apart = COMPANIES.apart_with(&fake.dir, checker(&fake), |_| Ok(()));
    fake.state
        .open_yeses_for(&fake.dir, None, vec![apart], LIFE);
    if on {
        COMPANIES.on_for_test(&fake.dir);
    }
    Open::new(fake).await
}

async fn fake() -> Fake {
    Fake::new(Rights::ASK).await.serve(false).await
}

fn asked(id: &str) -> Value {
    json!({
        "draws": ["books/manage_books/1"], "of": {"id": id}, "secrets": {},
        "changes": [{"what": "company", "on": "", "to": {"is": "none", "text": null}, "more": [], "less": []}],
    })
}

fn given(statement: &Value, signature: &str) -> String {
    json!({"ticket": statement["ticket"], "device": "password", "signature": signature}).to_string()
}

impl Open {
    async fn ask_away(&self) -> Answer {
        let id = self.fake.account.id.to_string();
        self.give("/manage/prepare", &asked(&id).to_string()).await
    }

    async fn away(&self) -> Value {
        let answer = self.ask_away().await;
        assert_eq!(answer.status, 200, "{}", answer.json());
        serde_json::from_str(answer.json()["statement"].as_str().unwrap()).unwrap()
    }

    async fn yes_away(&self, statement: &Value) -> Value {
        let answer = self
            .give("/manage/confirm", &given(statement, "good"))
            .await;
        assert_eq!(answer.status, 200, "{}", answer.json());
        answer.json()
    }

    fn is_there(&self) -> bool {
        let list = crate::accounts::AccountStore::open(&self.fake.dir).unwrap();
        let there = list.get(self.fake.account.id).is_some();
        assert_eq!(
            there,
            self.fake.state.accounts.get(self.fake.account.id).is_some()
        );
        there
    }

    fn password_is_gone(&self) -> bool {
        let gone = crate::creds::FORGOTTEN.lock().unwrap();
        gone.contains(&self.fake.account.id)
    }
}

fn came(body: &Value) -> (&str, Option<&str>) {
    (body["outcome"].as_str().unwrap(), body["why"].as_str())
}

/// All of it: the list, the session, what waits and the password go, and nothing is asked of e-Boekhouden.
#[tokio::test]
async fn a_company_goes_with_all_there_is_of_it_here() {
    let fake = fake().await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    let second = talk.call("factuur_mailen", mail()).await.id();
    let open = open(fake, true).await;
    let list = open.get("/companies").await;
    assert_eq!(
        (&list["takes_away"], &list["last_tries"]),
        (&json!(true), &json!([]))
    );
    let before = open.fake.asked.lock().unwrap().len();
    let statement = open.away().await;
    let theirs = example("manage-books-none");
    assert_eq!(
        statement["about"]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["what"].clone())
            .collect::<Vec<_>>(),
        theirs["about"]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["what"].clone())
            .collect::<Vec<_>>(),
    );
    super::socket::same_shape(&statement, &theirs, "");
    assert_eq!(
        statement["about"]["of"],
        json!({"kind": "company", "id": open.fake.account.id, "name": "Studio Noord", "goes_to": "Studio Noord B.V.", "new": false})
    );
    assert_eq!(
        statement["about"]["changes"][1]["from"],
        json!({"is": "waiting", "text": "2"})
    );
    assert!(
        open.is_there() && !open.password_is_gone(),
        "asking does nothing"
    );

    let said = open.yes_away(&statement).await;
    assert_eq!(came(&said), ("done", None));
    assert_eq!(said["thing"], json!(open.fake.account.id));
    assert!(!open.is_there() && open.password_is_gone());
    assert!(open.fake.state.sessions().is_empty());
    for id in [first, second] {
        assert_eq!(open.fake.status(id), Status::Refused);
    }
    let list = open.get("/companies").await;
    assert_eq!(list["companies"], json!([]));
    let last = &list["last_tries"][0];
    assert_eq!(
        (came(last), &last["ticket"]),
        (("done", None), &statement["ticket"])
    );
    assert_eq!(
        open.fake.asked.lock().unwrap().len(),
        before,
        "nothing is asked of e-Boekhouden"
    );
    assert!(open.fake.sent().is_empty());
    assert!(!open.fake.dir.join("passwords-to-go.json").exists());
    // The ticket is used, and the company is not there to ask for again.
    let again = open
        .give("/manage/confirm", &given(&statement, "good"))
        .await;
    assert_eq!(again.refused(), is(409, "no_approval"));
    assert_eq!(open.ask_away().await.refused(), is(404, "not_found"));
}

/// Its switch is off until it is typed, and it opens this one thing: no booking, no more rights, nothing else that takes a yes.
#[tokio::test]
async fn the_switch_is_for_this_alone() {
    let fake = fake().await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let open = open(fake, false).await;
    assert_eq!(open.get("/companies").await["takes_away"], json!(false));
    assert_eq!(open.ask_away().await.refused(), is(403, "confirm_off"));
    let made_up = json!({"ticket": "x"});
    let said = open.give("/manage/confirm", &given(&made_up, "good")).await;
    assert_eq!(said.refused(), is(403, "confirm_off"));

    COMPANIES.on_for_test(&open.fake.dir);
    assert_eq!(open.get("/companies").await["takes_away"], json!(true));
    let status = open.get("/status").await;
    assert_eq!(
        (&status["yes"]["on"], &status["ways"]),
        (&json!(false), &json!([]))
    );
    let one = open.proposal(id).await;
    let company = open.path();
    let asks = [
        (
            "/proposals".to_owned(),
            json!({"draws": ["books/booking/1"], "proposals": [{"id": one["id"], "version": one["version"], "shown": one["shown"]}]}),
        ),
        (
            company,
            json!({"draws": ["books/right/1"], "rights": {"change": "self"}}),
        ),
        ("/test".to_owned(), json!({"draws": ["books/test/1"]})),
    ];
    let away = open.away().await;
    for (path, body) in asks {
        let asked = open
            .give(&format!("{path}/prepare"), &body.to_string())
            .await
            .json();
        let statement: Value = serde_json::from_str(asked["statement"].as_str().unwrap()).unwrap();
        for ticket in [&statement, &away] {
            let said = open
                .give(&format!("{path}/confirm"), &given(ticket, "good"))
                .await;
            assert_eq!(said.refused(), is(403, "confirm_off"), "{path}");
        }
        // Nor does a yes to that take a company away.
        let said = open
            .give("/manage/confirm", &given(&statement, "good"))
            .await;
        assert_eq!(said.refused(), is(409, "no_approval"), "{path}");
    }
    assert_eq!(open.proposal(id).await["state"], "waiting");
    assert_eq!(open.company().await["rights"]["change"], "asks");
    assert!(open.is_there() && open.fake.sent().is_empty());
    // Switched off again it is off at once, also for what was asked before.
    COMPANIES.off(&open.fake.dir).unwrap();
    let said = open.give("/manage/confirm", &given(&away, "good")).await;
    assert_eq!(said.refused(), is(403, "confirm_off"));
    assert!(open.is_there());
}

/// Whatever became another between the question and the yes stops it, and then nothing at all goes.
#[tokio::test]
async fn it_takes_only_what_was_shown() {
    for what in [
        "new",
        "gone",
        "version",
        "lower",
        "higher",
        "signed_out",
        "stopped",
    ] {
        let fake = fake().await;
        let id = fake
            .talk()
            .await
            .call("mutatie_toevoegen", booking())
            .await
            .id();
        let open = open(fake, true).await;
        let (state, account) = (&open.fake.state, open.fake.account.id);
        let statement = open.away().await;
        let mut why = "changed";
        match what {
            "new" => {
                open.fake
                    .talk()
                    .await
                    .call("factuur_mailen", mail())
                    .await
                    .id();
            }
            "gone" => assert!(state.approvals.refuse(id, now_ms())),
            "version" => {
                super::which::another_line(&open.fake);
                state.approvals.look(id).unwrap().await.unwrap();
                assert_eq!(open.proposal(id).await["version"], json!(2));
            }
            "lower" => {
                state
                    .change_accounts(|all| {
                        all.set_rights(account, |mut rights| {
                            rights.delete = Level::Off;
                            Ok(rights)
                        })
                    })
                    .unwrap();
            }
            "higher" => {
                state
                    .change_accounts(|all| {
                        all.set_rights(account, |mut rights| {
                            rights.change = Level::Auto;
                            Ok(rights)
                        })
                    })
                    .unwrap();
            }
            "signed_out" => {
                state.sign_out(account, "test");
            }
            _ => {
                // It comes while the yes is being checked.
                std::fs::write(open.fake.dir.join("slow"), "").unwrap();
                why = "stopped";
            }
        }
        let said = if why == "stopped" {
            let stop = async {
                tokio::time::sleep(Duration::from_millis(300)).await;
                // With this switch alone Gideon cannot stop it, so somebody else's was on.
                open.fake.state.yeses().unwrap().stop().unwrap()
            };
            let given = given(&statement, "good");
            let (said, stopped) = tokio::join!(open.give("/manage/confirm", &given), stop);
            assert!(stopped.is_some());
            said.json()
        } else {
            open.yes_away(&statement).await
        };
        if why == "stopped" {
            // The stop threw the ticket away before it was used.
            assert_eq!(said["code"], "no_approval", "{said}");
            assert_eq!(open.ask_away().await.refused(), is(403, "stopped"));
        } else {
            assert_eq!(came(&said), ("not_done", Some(why)), "{what}");
        }
        assert!(open.is_there() && !open.password_is_gone(), "{what}");
        assert!(
            !open.fake.dir.join("passwords-to-go.json").exists(),
            "{what}"
        );
        assert!(open.fake.sent().is_empty());
    }
}

/// A change that is under way, or of which nobody knows how it ended, keeps the company here. The owner can always let go of the second,
/// also when nobody is signed in and e-Boekhouden gives no answer.
#[tokio::test]
async fn a_change_that_is_not_over_stops_it() {
    let fake = fake().await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let open = open(fake, true).await;
    let state = &open.fake.state;
    let statement = open.away().await;
    open.fake.answer("POST mutatie", json!({"__wait": true}));
    assert!(state.approvals.decide(id, true, now_ms()));
    for _ in 0..500 {
        if !open.fake.sent().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(open.ask_away().await.refused(), is(409, "running"));
    assert_eq!(
        came(&open.yes_away(&statement).await),
        ("not_done", Some("running"))
    );
    assert!(open.is_there());
    open.fake.go_on.add_permits(1);
    assert_eq!(open.fake.ended(id).await.status, Status::Done);
    let mut other = booking();
    other["omschrijving"] = json!("Tol");
    let id = open
        .fake
        .talk()
        .await
        .call("mutatie_toevoegen", other)
        .await
        .id();
    let statement = open.away().await;
    open.fake.answer("POST mutatie", json!({"__cut": true}));
    assert!(state.approvals.decide(id, true, now_ms()));
    assert_eq!(open.fake.ended(id).await.status, Status::Unknown);
    assert_eq!(
        came(&open.yes_away(&statement).await),
        ("not_done", Some("unsettled"))
    );
    assert_eq!(open.ask_away().await.refused(), is(409, "unsettled"));

    state.sign_out(open.fake.account.id, "test");
    let asked = open.fake.asked.lock().unwrap().len();
    assert_eq!(
        open.call("POST", &format!("/proposals/{id}/settle"))
            .await
            .status,
        200
    );
    let statement = open.away().await;
    assert_eq!(came(&open.yes_away(&statement).await), ("done", None));
    assert!(!open.is_there());
    assert_eq!(open.fake.asked.lock().unwrap().len(), asked);
    assert_eq!(
        open.fake.status(id),
        Status::Unknown,
        "the history keeps it"
    );
}

/// The list goes first: when it cannot be written nothing went, and a password that stays is said and goes at a later start.
#[tokio::test]
async fn what_fails_halfway_is_said() {
    let fake = fake().await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let open = open(fake, true).await;
    let (dir, account) = (open.fake.dir.clone(), open.fake.account.id);
    let note = dir.join("passwords-to-go.json");
    let statement = open.away().await;
    let lock = open.fake.state.accounts.alone().unwrap();
    let said = open.yes_away(&statement).await;
    drop(lock);
    assert_eq!(came(&said), ("not_done", Some("cannot_keep")));
    assert!(open.is_there() && !open.password_is_gone() && !note.exists());
    assert_eq!(open.fake.status(id), Status::Waiting);
    assert_eq!(open.fake.state.sessions().len(), 1);

    crate::creds::NOT_FORGOTTEN.lock().unwrap().push(account);
    let (statement, second) = (open.away().await, open.away().await);
    let said = open.yes_away(&statement).await;
    assert_eq!(came(&said), ("done", Some("password_left")));
    // The oldest first.
    let tries = open.get("/companies").await["last_tries"].clone();
    assert_eq!(came(&tries[0]), ("not_done", Some("cannot_keep")));
    assert_eq!(came(&tries[1]), ("done", Some("password_left")));
    assert!(!open.is_there() && note.exists());
    // A second yes that was asked for before says that it is gone, and leaves that note where it is.
    let said = open.yes_away(&second).await;
    assert_eq!(came(&said), ("not_done", Some("not_there")));
    assert!(note.exists());
    let state = &open.fake.state;
    crate::owner::away::finish(&dir, &state.accounts);
    assert!(note.exists(), "it still does not go");
    let mut held = crate::creds::NOT_FORGOTTEN.lock().unwrap();
    held.retain(|one| *one != account);
    drop(held);
    // Without a list nobody knows which companies there are, and then no password goes.
    let (list, elsewhere) = (dir.join("accounts.json"), dir.join("elsewhere"));
    std::fs::rename(&list, &elsewhere).unwrap();
    crate::owner::away::finish(&dir, &state.accounts);
    assert!(!open.password_is_gone());
    std::fs::rename(&elsewhere, &list).unwrap();
    // Every start of a server does it. The app with windows does not know where that keeps its passwords.
    let starts = |server: bool| {
        let state = AppState::new(
            crate::accounts::AccountStore::open(&dir).unwrap(),
            crate::ebapi::EbClient::new(&open.fake.base),
            Arc::<crate::state::testing::FakeJar>::default(),
        );
        if server {
            state.set_headless();
        }
        state.take_up(&dir);
    };
    starts(false);
    assert!(!open.password_is_gone() && note.exists());
    starts(true);
    assert!(open.password_is_gone() && !note.exists());
}

/// The new list stands there and only the last step of writing it failed: that is no "nothing went". Its password waits for the next start.
#[tokio::test]
async fn a_list_that_is_not_sure_to_be_kept_is_not_known() {
    let fake = fake().await;
    let list = fake.dir.clone();
    let data = std::env::temp_dir().join(format!("ebmcp-away-{}", Uuid::new_v4()));
    std::fs::create_dir(&data).unwrap();
    let apart = COMPANIES.apart_with(&data, checker(&fake), |_| Ok(()));
    fake.state.open_yeses_for(&data, None, vec![apart], LIFE);
    COMPANIES.on_for_test(&data);
    let open = Open::new(fake).await;
    let statement = open.away().await;
    // It can be written in, and not be opened to make sure of it.
    let mode = |mode| {
        std::fs::set_permissions(&list, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o300);
    let said = open.yes_away(&statement).await;
    mode(0o700);
    assert_eq!(came(&said), ("not_known", None));
    assert!(!open.is_there() && !open.password_is_gone());
    let state = &open.fake.state;
    assert!(state.sessions().is_empty());
    crate::owner::away::finish(&data, &state.accounts);
    assert!(open.password_is_gone());
    std::fs::remove_dir_all(&data).unwrap();
}

/// Two yeses at one moment, of which one is to what is not so any more: it does not strike off the note of the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_at_once_leave_the_note() {
    for _ in 0..12 {
        let open = open(fake().await, true).await;
        let (state, id) = (&open.fake.state, open.fake.account.id);
        crate::creds::NOT_FORGOTTEN.lock().unwrap().push(id);
        let old = open.away().await;
        let set = |mut rights: Rights| {
            rights.send = Level::Off;
            Ok(rights)
        };
        state
            .change_accounts(|all| all.set_rights(id, set))
            .unwrap();
        let new = open.away().await;
        let (one, other) = tokio::join!(open.yes_away(&new), open.yes_away(&old));
        assert_eq!(came(&one), ("done", Some("password_left")));
        assert_eq!(came(&other).0, "not_done");
        assert!(open.fake.dir.join("passwords-to-go.json").exists());
    }
}

/// What is of another company neither stops it nor goes with it, and a note that is damaged stops nothing.
#[tokio::test]
async fn another_company_is_left_alone() {
    let fake = fake().await;
    let talk = fake.talk().await;
    let unknown = talk.call("mutatie_toevoegen", booking()).await.id();
    let waits = talk.call("factuur_mailen", mail()).await.id();
    let open = open(fake, true).await;
    let state = &open.fake.state;
    open.fake.answer("POST mutatie", json!({"__cut": true}));
    assert!(state.approvals.decide(unknown, true, now_ms()));
    assert_eq!(open.fake.ended(unknown).await.status, Status::Unknown);
    let other = crate::accounts::AccountInput {
        label: "Tikfout".into(),
        ..input(Rights::ASK)
    };
    let id = state.change_accounts(|all| all.add(other)).unwrap().id;
    let note = open.fake.dir.join("passwords-to-go.json");
    std::fs::write(&note, "[").unwrap();
    let asked = asked(&id.to_string()).to_string();
    let said = open.give("/manage/prepare", &asked).await;
    assert_eq!(said.status, 200, "{}", said.json());
    let said = said.json();
    let statement: Value = serde_json::from_str(said["statement"].as_str().unwrap()).unwrap();
    let changes = statement["about"]["changes"].as_array().unwrap();
    assert!(changes.iter().all(|one| one["what"] != "proposals"));
    assert_eq!(came(&open.yes_away(&statement).await), ("done", None));
    assert_eq!(open.fake.status(waits), Status::Waiting);
    assert!(open.is_there() && state.accounts.get(id).is_none());
}

/// A right that went down and up again is another one by then: the owner took something back in between.
#[tokio::test]
async fn a_right_that_was_taken_back_in_between_counts() {
    let open = open(fake().await, true).await;
    let (state, id) = (&open.fake.state, open.fake.account.id);
    let statement = open.away().await;
    for level in [Level::Off, Level::Ask] {
        let set = |mut rights: Rights| {
            rights.send = level;
            Ok(rights)
        };
        state
            .change_accounts(|all| all.set_rights(id, set))
            .unwrap();
    }
    let said = open.yes_away(&statement).await;
    assert_eq!(came(&said), ("not_done", Some("changed")));
}

/// The server gives its yeses a check for the management, with the switch of its own folder.
#[tokio::test]
async fn the_server_has_the_switch() {
    let fake = fake().await;
    fake.state.open_yeses(&fake.dir, None);
    let yeses = fake.state.yeses().unwrap();
    assert_eq!(
        yeses.has_apart(),
        ["booking", "manage_books", "right", "test", "resume"]
    );
    assert!(!yeses.manages() && !yeses.on() && !yeses.alone());
}

/// It stopped before the list was written: the company is there, and so is its password.
#[tokio::test]
async fn one_that_never_went_keeps_its_password() {
    let fake = fake().await;
    let id = fake.account.id;
    let list = crate::accounts::AccountStore::open(&fake.dir).unwrap();
    std::fs::write(
        fake.dir.join("passwords-to-go.json"),
        json!([id]).to_string(),
    )
    .unwrap();
    crate::owner::away::finish(&fake.dir, &list);
    assert!(!fake.dir.join("passwords-to-go.json").exists());
    assert!(!crate::creds::FORGOTTEN.lock().unwrap().contains(&id));
}

/// One that was typed wrong and never signed in goes as well: it has no name at e-Boekhouden, and nothing beside it.
#[tokio::test]
async fn one_that_never_signed_in_goes_too() {
    let open = open(fake().await, true).await;
    let state = &open.fake.state;
    let other = crate::accounts::AccountInput {
        label: "Tikfout".into(),
        ..input(Rights::OFF)
    };
    let id = state.change_accounts(|all| all.add(other)).unwrap().id;
    let asked = asked(&id.to_string()).to_string();
    let said = open.give("/manage/prepare", &asked).await.json();
    let statement: Value = serde_json::from_str(said["statement"].as_str().unwrap()).unwrap();
    super::socket::same_shape(&statement, &example("manage-books-never"), "");
    assert_eq!(statement["about"]["of"]["goes_to"], Value::Null);
    let changes = statement["about"]["changes"].as_array().unwrap();
    assert!(changes.len() == 1 && changes[0]["what"] == "company");
    assert_eq!(came(&open.yes_away(&statement).await), ("done", None));
    assert!(open.is_there(), "the other one stays");
    assert!(state.accounts.get(id).is_none() && state.sessions().len() == 1);
}

/// Exactly this is asked for, by an app that can draw it, and never without a yes.
#[tokio::test]
async fn nothing_else_goes_by_these_calls() {
    let open = open(fake().await, true).await;
    let id = open.fake.account.id.to_string();
    let with = |change: &dyn Fn(&mut Value)| {
        let mut body = asked(&id);
        change(&mut body);
        body
    };
    for (body, refused) in [
        (
            with(&|b| b["draws"] = json!(["books/right/1"])),
            is(409, "app_too_old"),
        ),
        (with(&|b| b["draws"] = Value::Null), is(409, "app_too_old")),
        (with(&|b| b["changes"] = json!([])), is(400, "bad_request")),
        (
            with(&|b| b["changes"][0]["what"] = json!("sign_in")),
            is(400, "bad_request"),
        ),
        (
            with(&|b| b["changes"][0]["to"]["is"] = json!("off")),
            is(400, "bad_request"),
        ),
        (
            with(&|b| b["changes"][0]["less"] = json!(["x"])),
            is(400, "bad_request"),
        ),
        (
            with(&|b| {
                let one = b["changes"][0].clone();
                b["changes"].as_array_mut().unwrap().push(one)
            }),
            is(400, "bad_request"),
        ),
        (
            with(&|b| b["secrets"] = json!({"password": "x"})),
            is(400, "bad_request"),
        ),
        (
            with(&|b| b["of"]["kind"] = json!("company")),
            is(400, "bad_request"),
        ),
        (with(&|b| b["of"]["id"] = json!("..")), is(404, "not_found")),
        (
            with(&|b| b["of"]["id"] = json!(Uuid::new_v4())),
            is(404, "not_found"),
        ),
    ] {
        let said = open.give("/manage/prepare", &body.to_string()).await;
        assert_eq!(said.refused(), refused, "{body}");
    }
    let less = json!({"id": id, "changes": asked(&id)["changes"]});
    assert_eq!(
        open.give("/manage/less", &less.to_string()).await.refused(),
        is(409, "needs_yes")
    );
    let statement = open.away().await;
    let said = open
        .give("/manage/confirm", &given(&statement, "bad"))
        .await;
    assert_eq!(said.refused(), is(403, "proof_refused"));
    assert!(open.is_there());
}
