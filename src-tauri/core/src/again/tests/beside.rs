//! `eb-mcp-server yes on`: a yes in Gideon is a second way beside the question in the chat, and the first of the two counts. With a made-up checker, and with
//! what reached the stand-in as the measure: each change once, whoever was first.

use std::sync::atomic::{AtomicU64, Ordering};

use super::socket::{Open, is};
use super::yes::{NO, checker, given, outcome, test_draws, yes_is};
use super::*;
use crate::approvals::Place;
use crate::owner::switch::{BOOKINGS, always_with};
use crate::yes::LIFE;

const BOOK: &str = "mutatie_toevoegen";

/// A server that asks in the chat, with the switch as it is said.
async fn beside(fake: Fake, on: bool) -> Open {
    with(fake, on, NO).await
}

async fn with(fake: Fake, on: bool, otherwise: &str) -> Open {
    let checker = checker(&fake, otherwise);
    with_checker(fake, on, &checker).await
}

pub(super) async fn with_checker(fake: Fake, on: bool, checker: &crate::yes::Checker) -> Open {
    fake.state.approvals.set_rest(Duration::ZERO);
    let sure = |_: &std::path::Path| Ok(());
    let the_same = || crate::yes::Checker {
        program: checker.program.clone(),
        wait: checker.wait,
    };
    let apart = vec![
        BOOKINGS.apart_with(&fake.dir, the_same(), sure),
        always_with(the_same(), sure),
    ];
    fake.state.open_yeses_for(&fake.dir, None, apart, LIFE);
    if on {
        BOOKINGS.on_for_test(&fake.dir);
    }
    Open::new(fake).await
}

async fn server() -> Fake {
    Fake::new(Rights::ASK).await.serve(true).await
}

/// Reads of the bank lines wait from here on, so that what has its yes is on its way until `go_on`.
fn hold(open: &Open) {
    let line = json!([[7, "2026-11-06T00:00:00", -2.0, "Parkeergarage", 11]]);
    let slow = json!({"__wait": true, "then": bank_lines(line)});
    open.fake.answer("GET import/gridtable", slow);
}

/// A call whose question is on the screen of the user.
struct Put {
    id: u64,
    call: reqwest::Response,
    text: String,
    question: Value,
}

impl Put {
    /// Of one that waits already.
    async fn of_waiting(talk: &Talk<'_>, id: u64) -> Put {
        Put::of(talk, "akkoord_opnieuw_vragen", json!({"voorstel_id": id})).await
    }

    async fn of(talk: &Talk<'_>, tool: &str, arguments: Value) -> Put {
        // Two of them can be open in one conversation, and each has a number of its own.
        static IDS: AtomicU64 = AtomicU64::new(1_000);
        let id = IDS.fetch_add(1, Ordering::Relaxed);
        let mut call = talk
            .fake
            .post(Some(&talk.session), json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}))
            .await;
        let mut text = String::new();
        loop {
            let chunk = call.chunk().await.unwrap();
            let chunk = chunk.unwrap_or_else(|| panic!("no question in {text}"));
            text.push_str(&String::from_utf8_lossy(&chunk));
            let put = |one: &Value| one["method"] == "elicitation/create";
            if let Some(question) = messages(&text).into_iter().find(put) {
                return Put {
                    id,
                    call,
                    text,
                    question,
                };
            }
        }
    }

    async fn answer(&self, talk: &Talk<'_>, action: &str) {
        let said = json!({"jsonrpc": "2.0", "id": self.question["id"], "result": {"action": action, "content": {}}});
        talk.fake.post(Some(&talk.session), said).await;
    }

    fn says(&self) -> String {
        crate::question::unbroken(self.question["params"]["message"].as_str().unwrap())
    }

    /// The answer of the tool: whether it is an error, and its texts.
    async fn ends(mut self) -> (bool, Vec<String>) {
        while let Some(chunk) = self.call.chunk().await.unwrap() {
            self.text.push_str(&String::from_utf8_lossy(&chunk));
        }
        let mut all = messages(&self.text).into_iter();
        let done = all.find(|m| m["id"] == self.id && m.get("method").is_none());
        let done = done.unwrap_or_else(|| panic!("no answer in {}", self.text));
        let texts = done["result"]["content"].as_array().unwrap();
        let text = |one: &Value| one["text"].as_str().unwrap().to_owned();
        (
            done["result"]["isError"] == true,
            texts.iter().map(text).collect(),
        )
    }
}

impl Open {
    /// The app on the phone says that it draws a booking, as it does with each `prepare`.
    async fn draws(&self) {
        let draws = json!({"draws": ["books/test/1", "books/booking/1"]});
        self.prepare("/test", draws).await;
    }

    fn waits(&self) -> u64 {
        let all = self.fake.state.approvals.list();
        assert_eq!(all.len(), 1);
        all[0].id
    }

    /// What came of the only proposal of a yes.
    async fn yes_to(&self, statement: &Value) -> (String, Option<String>) {
        let body = self.confirm("/proposals", statement).await.json();
        let part = &body["parts"][0];
        (
            part["outcome"].as_str().unwrap().to_owned(),
            part["why"].as_str().map(str::to_owned),
        )
    }

    async fn is_running(&self, id: u64) {
        for _ in 0..2_000 {
            if self.fake.state.approvals.get(id).unwrap().record.status == Status::Running {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("proposal {id} got no yes");
    }
}

/// Off it takes no yes to what waits, and on it does, and nothing else: no more rights, and no company goes. The other ways to a yes stay, and off again counts
/// at once. A test and the end of a stop are taken whether it is on or not.
#[tokio::test]
async fn the_switch_is_for_what_waits_alone() {
    let fake = server().await;
    let id = fake.talk().await.call(BOOK, booking()).await.id();
    let open = beside(fake, false).await;
    let state = &open.fake.state;
    let status = open.get("/status").await;
    assert_eq!(status["yes"], yes_is(false, Value::Null, "phone"));
    assert_eq!(status["ways"], json!(["client"]));
    let statement = open.ask(&[id]).await;
    let said = open.confirm("/proposals", &statement).await;
    assert_eq!(said.refused(), is(403, "confirm_off"));
    let test = open.prepare("/test", test_draws()).await;
    assert_eq!(outcome(&open.confirm("/test", &test).await).0, "done");
    BOOKINGS.on_for_test(&open.fake.dir);
    let status = open.get("/status").await;
    assert_eq!(status["yes"], yes_is(true, Value::Null, "phone"));
    assert_eq!(status["ways"], json!(["client", "gideon"]));
    assert_eq!(open.proposal(id).await["ways"], json!(["client", "gideon"]));
    // The question in the chat is as it was: this is no server on which only the owner approves.
    assert!(!state.asks_owner() && state.asks_client(true, true));
    assert_eq!(open.get("/companies").await["takes_away"], false);
    let company = format!("{}/confirm", open.path());
    for path in [company.as_str(), "/manage/confirm"] {
        let said = open.give(path, &given(&statement, "good")).await;
        assert_eq!(said.refused(), is(403, "confirm_off"), "{path}");
    }
    let test = open.prepare("/test", test_draws()).await;
    assert_eq!(outcome(&open.confirm("/test", &test).await).0, "done");
    BOOKINGS.off(&open.fake.dir).unwrap();
    let said = open.confirm("/proposals", &statement).await;
    assert_eq!(said.refused(), is(403, "confirm_off"));
    assert!(open.fake.sent().is_empty());
    // The ticket stood, for nothing was looked at.
    BOOKINGS.on_for_test(&open.fake.dir);
    assert_eq!(open.yes_to(&statement).await.0, "done");
    assert_eq!(open.fake.sent().len(), 1);
}

/// Switched off while the program looks at a yes: it is none any more, and nothing leaves.
#[tokio::test]
async fn a_yes_that_is_looked_at_as_it_goes_off_is_none() {
    let fake = server().await;
    let id = fake.talk().await.call(BOOK, booking()).await.id();
    let slow = "touch \"$(dirname \"$0\")/looks\"; while [ ! -f \"$(dirname \"$0\")/go\" ]; do sleep 0.02; done; echo '{\"good\": true, \"device\": \"x\"}'";
    let open = with(fake, true, slow).await;
    let statement = open.ask(&[id]).await;
    let dir = &open.fake.dir;
    let body = given(&statement, "slow");
    let yes = open.give("/proposals/confirm", &body);
    let off = async {
        while !dir.join("looks").exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        BOOKINGS.off(dir).unwrap();
        std::fs::write(dir.join("go"), "").unwrap();
    };
    let (said, ()) = tokio::join!(yes, off);
    assert_eq!(said.refused(), is(403, "confirm_off"));
    assert!(open.fake.sent().is_empty() && open.tries().await.is_empty());
    assert_eq!(open.proposal(id).await["state"], "waiting");
}

/// The yes comes from Gideon while the question is open in the chat. The question is taken back at once, before the change went out, and the call that waited
/// says where the yes came from. What is said to the question after that is for nobody: yes and no alike.
#[tokio::test]
async fn an_open_question_goes_when_the_yes_comes_from_gideon() {
    for late in [None, Some("accept"), Some("decline")] {
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        // What is not of one call goes over this one.
        let mut other = open
            .fake
            .http
            .get(&open.fake.url)
            .bearer_auth(TOKEN)
            .header("accept", "text/event-stream")
            .header("mcp-protocol-version", "2025-06-18")
            .header("mcp-session-id", &talk.session)
            .send()
            .await
            .unwrap();
        let put = Put::of(&talk, BOOK, booking()).await;
        assert!(
            put.says().contains("ook in Gideon goedkeuren"),
            "{}",
            put.says()
        );
        let id = open.waits();
        let statement = open.ask(&[id]).await;
        hold(&open);
        let yes = open.yes_to(&statement);
        let chat = async {
            open.is_running(id).await;
            let mut text = String::new();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
            let taken_back = loop {
                let chunk = tokio::time::timeout_at(deadline, other.chunk()).await;
                let chunk = chunk.expect("the question is not taken back");
                let chunk = chunk.unwrap().unwrap();
                text.push_str(&String::from_utf8_lossy(&chunk));
                let cancelled = |one: &Value| one["method"] == "notifications/cancelled";
                if let Some(one) = messages(&text).into_iter().find(cancelled) {
                    break one;
                }
            };
            assert_eq!(taken_back["params"]["requestId"], put.question["id"]);
            assert_eq!(
                taken_back["params"]["reason"],
                "Dit voorstel is al goedgekeurd."
            );
            assert!(open.fake.sent().is_empty(), "before anything went");
            if let Some(late) = late {
                put.answer(&talk, late).await;
            }
            open.fake.go_on.add_permits(9);
            put.ends().await
        };
        let (came, (error, texts)) = tokio::join!(yes, chat);
        assert_eq!(came, ("done".to_owned(), None), "{late:?}");
        assert!(!error, "{texts:?}");
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert!(
            texts[1].contains("gaf dit akkoord in Gideon, op "),
            "{texts:?}"
        );
        assert_eq!(open.fake.sent().len(), 1, "{late:?}");
        let record = open.fake.ended(id).await;
        assert_eq!(
            (record.status, record.place),
            (Status::Done, Some(Place::Gideon))
        );
        assert_eq!(record.approved_in_chat, None);
        let line = open.get("/history").await["items"][0].clone();
        assert_eq!(
            (&line["by"], &line["place"]),
            (&json!("owner"), &json!("gideon"))
        );
    }
}

/// The answer in the chat was first: the yes in Gideon does nothing any more, and hears what came of the other one. That surely nothing went is said only when
/// that is so.
#[tokio::test]
async fn an_answer_in_the_chat_that_is_first_counts() {
    let says = |outcome: &str, why: Option<&str>| (outcome.to_owned(), why.map(str::to_owned));
    for (action, answer, came) in [
        ("accept", None, says("done", None)),
        (
            "accept",
            Some(json!({"__status": 409})),
            says("not_known", None),
        ),
        (
            "accept",
            Some(json!({"__cut": true})),
            says("not_known", None),
        ),
        (
            "accept",
            Some(json!({"__status": 400, "message": "De periode is afgesloten"})),
            says("not_done", Some("failed")),
        ),
        ("decline", None, says("not_done", Some("refused"))),
    ] {
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        let put = Put::of(&talk, BOOK, booking()).await;
        let id = open.waits();
        let statement = open.ask(&[id]).await;
        let went = usize::from(action == "accept");
        if let Some(answer) = answer {
            open.fake.answer("POST mutatie", answer);
        }
        put.answer(&talk, action).await;
        let (_, texts) = put.ends().await;
        assert_eq!(texts.len(), 1, "nothing of Gideon: {texts:?}");
        assert_eq!(open.yes_to(&statement).await, came, "{action}");
        assert_eq!(open.fake.sent().len(), went);
        let record = open.fake.state.approvals.get(id).unwrap().record;
        assert_eq!(record.place, Some(Place::Question));
    }
}

/// A call that is open loses what it waited for, before anybody said anything: it says that it waits for a yes, and never that there was one.
#[tokio::test]
async fn a_call_that_lost_its_answer_names_no_yes() {
    let open = beside(server().await, true).await;
    let talk = open.fake.talk().await;
    let put = Put::of(&talk, BOOK, booking()).await;
    let id = open.waits();
    open.fake.state.approvals.tells_nobody();
    let (error, texts) = put.ends().await;
    assert!(!error, "{texts:?}");
    let said: Value = serde_json::from_str(&texts[0]).unwrap();
    assert_eq!(
        (&said["status"], &said["voorstel_id"]),
        (&json!("wacht"), &json!(id))
    );
    let words = said["let_op"].as_str().unwrap();
    assert!(
        words.contains("nog geen antwoord van de gebruiker") && !words.contains("gaf akkoord"),
        "{words}"
    );
    assert!(open.fake.sent().is_empty());
}

/// The yes in the chat is on its way when the one in Gideon comes: that one waits for what comes of it, and says that.
#[tokio::test]
async fn a_yes_in_gideon_waits_for_the_one_in_the_chat() {
    let open = beside(server().await, true).await;
    let talk = open.fake.talk().await;
    let put = Put::of(&talk, BOOK, booking()).await;
    let id = open.waits();
    let statement = open.ask(&[id]).await;
    hold(&open);
    put.answer(&talk, "accept").await;
    open.is_running(id).await;
    let let_go = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(open.fake.sent().is_empty());
        open.fake.go_on.add_permits(9);
    };
    let (came, ()) = tokio::join!(open.yes_to(&statement), let_go);
    assert_eq!(came, ("done".to_owned(), None));
    assert!(!put.ends().await.0);
    assert_eq!(open.fake.sent().len(), 1);
}

/// What was carried out is another version than the one on the phone. That is not what was said yes to there, and it is not nothing either.
#[tokio::test]
async fn a_yes_to_a_version_of_before_does_not_hear_that_it_is_done() {
    let open = beside(server().await, true).await;
    let talk = open.fake.talk().await;
    let ledgers = "GET grootboekrekening/gridtable";
    let before = open.fake.answers.lock().unwrap()[ledgers].clone();
    let renamed = before
        .to_string()
        .replace("Bankkosten", "Kosten van de bank");
    let id = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
    let of_before = [
        open.ask(&[id]).await,
        open.ask(&[id]).await,
        open.ask(&[id]).await,
    ];
    open.fake
        .answer(ledgers, serde_json::from_str(&renamed).unwrap());
    // By the first of them it becomes version 2, and waits. The second is of version 1 as well: surely nothing went.
    let changed = ("not_done".to_owned(), Some("changed".to_owned()));
    for statement in &of_before[..2] {
        assert_eq!(open.yes_to(statement).await, changed);
        assert_eq!(open.proposal(id).await["version"], 2);
    }
    assert!(open.fake.sent().is_empty());
    let again = json!({"voorstel_id": id});
    let said = talk
        .asked("akkoord_opnieuw_vragen", again, "accept", || {})
        .await;
    assert!(!said.error, "{}", said.text);
    assert_eq!(open.fake.sent().len(), 1, "{}", said.text);
    let came = open.yes_to(&of_before[2]).await;
    assert_eq!(came, ("not_known".to_owned(), None));
}

/// The program stops while the yes on the phone is written down and before it counted, and the change was carried out by the chat: that is not told as what came
/// of the yes on the phone. By that very yes it is.
#[tokio::test]
async fn after_a_restart_a_yes_hears_only_of_itself() {
    use crate::owner::tries::{Tries, Try};
    for by_phone in [false, true] {
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        let id = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
        let statement = open.ask(&[id]).await;
        if by_phone {
            assert_eq!(open.yes_to(&statement).await.0, "done");
        } else {
            let again = json!({"voorstel_id": id});
            let said = talk
                .asked("akkoord_opnieuw_vragen", again, "accept", || {})
                .await;
            assert!(!said.error, "{}", said.text);
        }
        assert_eq!(open.fake.sent().len(), 1);
        let approvals = &open.fake.state.approvals;
        for (versions, ticket, known) in [
            (vec![1], statement["ticket"].as_str().unwrap(), by_phone),
            (vec![2], statement["ticket"].as_str().unwrap(), false),
            (vec![], statement["ticket"].as_str().unwrap(), false),
            (vec![1], "another", false),
        ] {
            let dir = open.fake.dir.join(Uuid::new_v4().to_string());
            std::fs::create_dir(&dir).unwrap();
            let begins = Try {
                ticket: ticket.into(),
                action: "booking".into(),
                device: "iPhone".into(),
                at: now_ms() / 1000,
                since: None,
                ids: vec![id],
                versions: versions.clone(),
                ended: None,
            };
            Tries::open(&dir, approvals).begin(begins, None).unwrap();
            // Broken off here, and started again.
            let tries = Tries::open(&dir, approvals).last(&["booking"], None);
            let told = tries.unwrap()[0]["parts"][0]["outcome"].clone();
            let is = if known { "done" } else { "not_known" };
            assert_eq!(told, is, "{by_phone} {versions:?} {ticket}");
        }
    }
}

/// The company gets another sign-in after the yes and before it left: by then it can be another administration. So nothing leaves, on a yes from anywhere, without
/// one, and of a series not the rest either.
#[tokio::test]
async fn another_sign_in_ends_what_is_on_its_way() {
    let other = |state: &AppState, id: Uuid, list: bool| {
        let mut to = state.accounts.get(id).unwrap().shown();
        to.username = "iemand@anders.example".into();
        if list {
            state.accounts.update_as_it_is(id, to).unwrap();
            return state.add_session(id, "Studio Noord", "sessie");
        }
        // The list is as it was, and the session that is there is not of it.
        let of = "iemand anders".to_owned();
        state.add_session_of(id, of, "Studio Noord", "sessie");
    };
    for list in [true, false] {
        // Another one in the list while a yes of the phone waits for its turn.
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        let id = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
        let statement = open.ask(&[id]).await;
        hold(&open);
        let changes = async {
            open.is_running(id).await;
            other(&open.fake.state, open.fake.account.id, list);
            open.fake.go_on.add_permits(9);
        };
        let (came, ()) = tokio::join!(open.yes_to(&statement), changes);
        assert_eq!(came, ("not_done".to_owned(), Some("refused".to_owned())));
        let ended = open.fake.ended(id).await;
        assert_eq!(ended.status, Status::Refused, "{ended:?}");
        let why = format!("{:?} {:?}", ended.note, ended.error);
        assert!(why.contains("inloggegevens van dit account"), "{why}");
        assert!(open.fake.sent().is_empty());

        // At the very moment of its turn, with a yes and without one.
        for rights in [Rights::ASK, Rights::AUTO] {
            let fake = Fake::new(rights).await.serve(false).await;
            let (state, account) = (Arc::downgrade(&fake.state), fake.account.id);
            *fake.state.at_turn.lock().unwrap() = Some(Box::new(move || {
                other(&state.upgrade().unwrap(), account, list);
            }));
            let talk = fake.talk().await;
            let said = talk.call(BOOK, booking()).await;
            if rights == Rights::ASK {
                let id = said.id();
                assert!(fake.state.approvals.decide(id, true, now_ms()));
                assert_eq!(fake.ended(id).await.status, Status::Refused);
            } else {
                assert!(said.error, "{}", said.text);
                let says = "inloggegevens van dit account";
                assert!(said.text.contains(says), "{}", said.text);
            }
            assert!(fake.sent().is_empty(), "{:?}", fake.sent());
        }
    }
    // One mail of two went.
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    let (state, account) = (Arc::downgrade(&fake.state), fake.account.id);
    *fake.state.after_turn.lock().unwrap() = Some(Box::new(move || {
        other(&state.upgrade().unwrap(), account, true);
    }));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let ended = fake.ended(id).await;
    let mails = fake
        .sent()
        .iter()
        .filter(|(key, _)| key.contains("mail"))
        .count();
    assert_eq!(mails, 1, "{ended:?}");
}

/// The account list changed at the last check, while the session still matches the approved company.
#[tokio::test]
async fn a_changed_account_alone_stops_the_request_at_its_turn() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call(BOOK, booking()).await.id();
    let (state, account) = (Arc::downgrade(&fake.state), fake.account.id);
    let who = fake.state.signed_in_as(account).unwrap();
    *fake.state.at_turn.lock().unwrap() = Some(Box::new(move || {
        let state = state.upgrade().unwrap();
        let mut other = state.accounts.get(account).unwrap().shown();
        other.username = "ander@voorbeeld.example".into();
        state.accounts.update_as_it_is(account, other).unwrap();
        assert_eq!(state.signed_in_as(account).as_deref(), Some(who.as_str()));
    }));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    let record = fake.ended(id).await;
    assert!(fake.sent().is_empty(), "the old session still works");
    assert_eq!(record.status, Status::Refused);
    assert_eq!(
        record.error.as_deref(),
        Some(crate::approvals::REFUSED_ACCOUNT_CHANGED)
    );
}

/// Another program gave the company another sign-in: the session of the one before it ends, for what is read with it is of another company.
#[tokio::test]
async fn a_session_of_another_sign_in_ends() {
    let fake = Fake::new(Rights::ASK).await;
    let id = fake.account.id;
    let command = crate::accounts::AccountStore::open(&fake.dir).unwrap();
    fake.state.every_minute();
    assert_eq!(fake.state.session_count(), 1);
    command
        .use_password(id, Some("iemand@anders.example"))
        .unwrap();
    fake.state.every_minute();
    assert_eq!(fake.state.session_count(), 0);
}

/// Both at one moment, many times: one of them counts, and it goes out once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_two_yeses_at_one_moment_one_counts() {
    let mut from = [0, 0];
    for turn in 0..24u64 {
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        let put = Put::of(&talk, BOOK, booking()).await;
        let id = open.waits();
        let statement = open.ask(&[id]).await;
        // Whoever is first, the other hears that it is done. The one over the socket has a program to start, so the other has to wait a little to meet it.
        let gideon = open.yes_to(&statement);
        let chat = async {
            tokio::time::sleep(Duration::from_millis(turn)).await;
            put.answer(&talk, "accept").await;
            put.ends().await
        };
        let ((came, why), (error, texts)) = tokio::join!(gideon, chat);
        assert!(!error, "{texts:?}");
        assert_eq!(open.fake.sent().len(), 1, "turn {turn}");
        let place = open.fake.ended(id).await.place;
        let in_gideon = place == Some(Place::Gideon);
        assert!(in_gideon || place == Some(Place::Question));
        assert_eq!((came.as_str(), why.as_deref()), ("done", None));
        assert_eq!(texts.len(), 1 + usize::from(in_gideon), "{texts:?}");
        from[usize::from(in_gideon)] += 1;
    }
    println!("in the chat {}, in Gideon {}", from[0], from[1]);
}

/// Who says yes in the chat after the one in Gideon hears that it has its yes, and how it stands. That is no error: an agent tries those again.
#[tokio::test]
async fn a_late_yes_in_the_chat_hears_where_it_was_given() {
    let fake = Fake::new(Rights::ASK).await;
    fake.state.set_chat_approval(true);
    let open = beside(fake.serve(true).await, true).await;
    let talk = open.fake.talk().await;
    // Closed without an answer, so it waits.
    let id = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
    let statement = open.ask(&[id]).await;
    hold(&open);
    let late = async |status: &str| {
        for (tool, more) in [
            ("akkoord_opnieuw_vragen", json!({})),
            ("akkoord_geven", json!({"antwoord_van_de_gebruiker": "ja"})),
        ] {
            let mut call = more;
            call["voorstel_id"] = json!(id);
            let said = talk.call(tool, call).await;
            assert!(!said.error, "{tool}: {}", said.text);
            assert!(said.questions.is_empty(), "{tool}");
            let said = said.json();
            assert_eq!(said["status"], status, "{tool}");
            let words = said["let_op"].as_str().unwrap();
            assert!(
                words.contains("heeft zijn akkoord al: de gebruiker gaf het in Gideon, op "),
                "{tool}: {words}"
            );
        }
    };
    let chat = async {
        open.is_running(id).await;
        late("bezig").await;
        open.fake.go_on.add_permits(9);
    };
    let (came, ()) = tokio::join!(open.yes_to(&statement), chat);
    assert_eq!(came.0, "done");
    late("uitgevoerd").await;
    let status = talk
        .call("akkoord_status", json!({"voorstel_id": id}))
        .await;
    let gave = status.json()["akkoord_gegeven"].clone();
    assert!(
        gave.as_str().unwrap().starts_with("in Gideon, op "),
        "{gave}"
    );
    assert_eq!(open.fake.sent().len(), 1);
}

/// The question names Gideon only while a yes counts there.
#[tokio::test]
async fn the_question_says_where_else_it_can_be_answered() {
    let open = beside(server().await, false).await;
    let talk = open.fake.talk().await;
    const SAYS: &str = "Je kunt dit ook in Gideon goedkeuren, op je telefoon";
    for on in [false, true, false] {
        match on {
            true => BOOKINGS.on_for_test(&open.fake.dir),
            false => BOOKINGS.off(&open.fake.dir).unwrap(),
        }
        let said = talk.asked(BOOK, booking(), "cancel", || {}).await;
        assert_eq!(said.questions.len(), 1);
        assert_eq!(
            said.questions[0].contains(SAYS),
            on,
            "{}",
            said.questions[0]
        );
    }
}

#[tokio::test]
async fn gideon_is_no_second_way_when_the_client_asks_nothing() {
    let open = beside(server().await, true).await;
    let talk = open.fake.talk().await;
    open.fake.state.set_client_approval(ClientApproval::Off);
    assert!(open.fake.state.also_in_gideon());
    let status = talk.call("status", json!({})).await.json();
    assert_eq!(status["akkoord_ook"], Value::Null);
}

/// What is too long for the questions of a client waits for Gideon when it can be seen there. Else the agent hears at once that nobody can approve it and what
/// can be done, and nothing waits a week for a yes that never comes: when the switch is off, and when the phone does not draw a booking or did not say so yet.
#[tokio::test]
async fn what_is_too_long_for_the_chat_waits_for_gideon() {
    let mut long = mail();
    long["bericht"] = json!("Een regel van de brief. ".repeat(900));
    for (on, draws) in [
        (false, Some(true)),
        (true, None),
        (true, Some(false)),
        (true, Some(true)),
    ] {
        let open = beside(server().await, on).await;
        if draws.is_some() {
            open.draws().await;
        }
        let talk = open.fake.talk().await;
        if draws == Some(false) {
            let short = talk.call(BOOK, booking()).await.id();
            let one = open.proposal(short).await;
            let body = json!({"draws": ["books/test/1"], "proposals": [{"id": one["id"], "version": one["version"], "shown": one["shown"]}]});
            let said = open.give("/proposals/prepare", &body.to_string()).await;
            assert_eq!(said.refused(), is(409, "app_too_old"));
            open.fake.state.approvals.refuse(short, now_ms());
        }
        let said = talk.call("factuur_mailen", long.clone()).await;
        assert!(said.questions.is_empty());
        let waits = on && draws == Some(true);
        assert_eq!(said.error, !waits, "{on} {draws:?}: {}", said.text);
        if !waits {
            assert!(said.text.contains("in kleinere delen"), "{}", said.text);
            assert_eq!(open.fake.state.approvals.count(), 0);
            continue;
        }
        let id = said.id();
        let words = said.json()["let_op"].as_str().unwrap().to_owned();
        assert!(words.contains("in Gideon"), "{words}");
        assert_eq!(open.proposal(id).await["ways"], json!(["gideon"]));
        // The switch goes off while it waits: who asks after it hears that nobody can say yes to it, and what can be done. A short one is asked in the chat.
        let short = talk.call(BOOK, booking()).await.id();
        let status = async |id: u64| {
            let said = talk.call("akkoord_status", json!({"voorstel_id": id}));
            said.await.json()["niemand_kan_goedkeuren"].clone()
        };
        assert!(status(id).await.is_null());
        BOOKINGS.off(&open.fake.dir).unwrap();
        let words = status(id).await.as_str().unwrap().to_owned();
        assert!(
            words.contains("in kleinere delen") && words.contains("akkoord_intrekken"),
            "{words}"
        );
        assert!(status(short).await.is_null());
        // Asked anew it ends by no question that cannot be put: he may be looking at it on his phone.
        for on in [false, true] {
            if on {
                BOOKINGS.on_for_test(&open.fake.dir);
                open.fake.state.forgets_the_phone();
            }
            let again = json!({"voorstel_id": id});
            let said = talk.call("akkoord_opnieuw_vragen", again).await;
            assert!(!said.error && said.questions.is_empty(), "{}", said.text);
            let words = said.json()["let_op"].as_str().unwrap().to_owned();
            assert_eq!(words.contains("niemand kan het nu"), !on, "{words}");
        }
        assert!(status(id).await.is_null());
        // During a stop it can be approved nowhere, also not in Gideon.
        let at = open.call("POST", "/stop").await.json();
        assert_eq!(at["resumes"], "phone");
        let again = json!({"voorstel_id": id});
        let said = talk.call("akkoord_opnieuw_vragen", again).await;
        let words = said.json()["let_op"].as_str().unwrap().to_owned();
        assert!(words.contains("EB MCP is gestopt"), "{words}");
        assert!(!words.contains("daar goedkeuren"), "{words}");
        let resume = open.prepare("/resume", test_draws()).await;
        assert_eq!(outcome(&open.confirm("/resume", &resume).await).0, "done");
        assert_eq!(open.yes_to(&open.ask(&[id]).await).await.0, "done");
        assert_eq!(open.fake.sent().len(), 1);
    }
}

/// A stop from Gideon is always taken, whether a yes to a booking is or not, and a yes on the phone ends it both ways. Anything in the address is refused, and
/// then nothing stands still by it.
#[tokio::test]
async fn a_stop_is_always_taken() {
    for on in [true, false] {
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        let id = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
        let statement = open.ask(&[id]).await;
        if !on {
            BOOKINGS.off(&open.fake.dir).unwrap();
        }
        let written = || open.fake.dir.join("stopped.json").exists();
        for wrong in ["?only=on", "?only=", "?on=1", "?more"] {
            let said = open.call("POST", &format!("/stop{wrong}")).await;
            assert_eq!(said.refused(), is(400, "bad_request"), "{wrong}");
        }
        assert!(!written() && open.fake.state.stop_mark().is_some());
        let said = open.call("POST", "/stop").await.json();
        let at = said["stopped_at"].clone();
        assert!(at.is_string() && written());
        assert_eq!(said["resumes"], "phone");
        // The moment of the first.
        assert_eq!(open.call("POST", "/stop").await.json()["stopped_at"], at);
        let status = open.get("/status").await["yes"].clone();
        assert_eq!(status, yes_is(on, at, "phone"));
        // It holds for the chat as well, and who is told of it hears no command, for the phone ends it.
        let said = talk.asked(BOOK, booking(), "accept", || {}).await;
        assert!(!said.questions[0].contains("in Gideon"));
        assert!(said.text.contains("EB MCP is gestopt"), "{}", said.text);
        assert!(!said.text.contains("eb-mcp-server resume"), "{}", said.text);
        assert!(open.fake.sent().is_empty());
        let resume = open.prepare("/resume", test_draws()).await;
        assert_eq!(outcome(&open.confirm("/resume", &resume).await).0, "done");
        assert_eq!(open.get("/status").await["yes"]["stopped"], false);
        // The yes of before it is none any more.
        BOOKINGS.on_for_test(&open.fake.dir);
        let said = open.confirm("/proposals", &statement).await;
        assert_eq!(said.refused(), is(409, "no_approval"));
    }
}

/// Without the program that checks a yes a stop is taken all the same, and then only the computer of the server ends it. So it is with one that is damaged. Who
/// is told of the stop hears the command.
#[tokio::test]
async fn a_stop_that_no_phone_ends_names_the_command() {
    const COMMAND: &str = "eb-mcp-server resume";
    for damaged in [false, true] {
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        if damaged {
            std::fs::write(open.fake.dir.join("stopped.json"), "{").unwrap();
        } else {
            std::fs::remove_file(open.fake.dir.join("gideon-yes")).unwrap();
        }
        let before = open.get("/status").await["yes"]["resumes"].clone();
        assert_eq!(before, "server");
        let said = open.call("POST", "/stop").await.json();
        assert_eq!(said["resumes"], "server");
        assert_eq!(said["stopped_at"].is_null(), damaged);
        // The owner is told so before his finger.
        let said = open
            .give("/resume/prepare", &test_draws().to_string())
            .await;
        assert_eq!(said.refused(), is(403, "stopped"));
        let status = open.get("/status").await["yes"].clone();
        assert_eq!(
            (&status["on"], &status["stopped"], &status["kept"]),
            (&json!(damaged), &json!(true), &json!(true))
        );
        let said = talk.asked(BOOK, booking(), "accept", || {}).await;
        assert!(said.text.contains("EB MCP is gestopt"), "{}", said.text);
        assert!(said.text.contains(COMMAND), "{}", said.text);
        assert!(open.fake.sent().is_empty());
        crate::admin::resume(&open.fake.dir).unwrap();
        let said = talk.asked(BOOK, booking(), "accept", || {}).await;
        assert!(!said.error, "{}", said.text);
        assert_eq!(open.fake.sent().len(), 1);
    }
}

/// A proposal says the name of its administration at e-Boekhouden as well, for two companies can have one name here.
#[tokio::test]
async fn a_proposal_says_its_administration() {
    let fake = server().await;
    let id = fake.talk().await.call(BOOK, booking()).await.id();
    let open = beside(fake, true).await;
    let before = open.proposal(id).await;
    assert_eq!(before["company"]["administration"], "Studio Noord B.V.");
    let account = open.fake.account.id;
    let accounts = &open.fake.state.accounts;
    accounts
        .set_administration(account, "Atelier Zuid B.V.")
        .unwrap();
    let after = open.proposal(id).await;
    assert_eq!(after["company"]["administration"], "Atelier Zuid B.V.");
    assert_eq!(after["shown"], before["shown"], "it is the same proposal");
    let listed = open.get("/proposals").await["proposals"][0].clone();
    assert_eq!(listed["company"], after["company"]);
}

/// The yes came from Gideon while the question was open, and it was not carried out: e-Boekhouden gave no answer, or somebody stopped it meanwhile. The call
/// says that there was a yes and why nothing went, and never that nobody answered.
#[tokio::test]
async fn a_yes_that_was_not_carried_out_is_told_as_one() {
    for stop in [true, false] {
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        let put = Put::of(&talk, BOOK, booking()).await;
        let id = open.waits();
        let statement = open.ask(&[id]).await;
        match stop {
            true => hold(&open),
            false => open
                .fake
                .answer("GET import/gridtable", json!({"__status": 500})),
        }
        let chat = async {
            if stop {
                open.is_running(id).await;
                assert_eq!(open.call("POST", "/stop").await.status, 200);
                open.fake.go_on.add_permits(9);
            }
            put.ends().await
        };
        let (came, (error, texts)) = tokio::join!(open.yes_to(&statement), chat);
        assert_eq!(came.0, "not_done", "{stop}");
        assert!(!error, "{texts:?}");
        let said: Value = serde_json::from_str(&texts[0]).unwrap();
        assert_eq!(said["status"], "wacht", "{said}");
        let words = said["let_op"].as_str().unwrap();
        assert!(
            words.starts_with("De gebruiker gaf akkoord, maar EB MCP heeft niets gewijzigd")
                && !words.contains("geen antwoord van de gebruiker"),
            "{words}"
        );
        let why = said["voor_de_gebruiker"].as_str().unwrap();
        assert!(why.starts_with("Niet uitgevoerd: "), "{why}");
        assert_eq!(why.contains("EB MCP is gestopt"), stop, "{why}");
        assert!(open.fake.sent().is_empty());
    }
}

/// Without the socket Gideon sees nothing of what waits, so nobody is sent there, whatever the switch says.
#[tokio::test]
async fn without_the_socket_gideon_is_not_named() {
    let fake = server().await;
    fake.state.approvals.set_rest(Duration::ZERO);
    let sure = |_: &std::path::Path| Ok(());
    let apart = vec![
        BOOKINGS.apart_with(&fake.dir, checker(&fake, NO), sure),
        always_with(checker(&fake, NO), sure),
    ];
    fake.state.open_yeses_for(&fake.dir, None, apart, LIFE);
    BOOKINGS.on_for_test(&fake.dir);
    let gideon = async |fake: &Fake| {
        let talk = fake.talk().await;
        let said = talk.asked(BOOK, booking(), "cancel", || {}).await;
        let status = talk.call("status", json!({})).await.json();
        let mut long = mail();
        long["bericht"] = json!("Een regel van de brief. ".repeat(900));
        let long = talk.call("factuur_mailen", long).await;
        // The next one is asked in another conversation, where one that waits is only told.
        for one in fake.state.approvals.list() {
            fake.state.approvals.refuse(one.id, now_ms());
        }
        (
            said.questions[0].contains("in Gideon"),
            !status["akkoord_ook"].is_null(),
            !long.error,
        )
    };
    assert_eq!(gideon(&fake).await, (false, false, false));
    let open = Open::new(fake).await;
    // What is too long waits only once the phone draws it.
    assert_eq!(gideon(&open.fake).await, (true, true, false));
    open.draws().await;
    assert_eq!(gideon(&open.fake).await, (true, true, true));
}

/// Nothing was asked of what is too long for it, so asked again right after that it is no question that rests.
#[tokio::test]
async fn what_was_not_put_does_not_rest() {
    let open = beside(server().await, true).await;
    open.fake.state.approvals.set_rest(Duration::from_secs(60));
    open.draws().await;
    let talk = open.fake.talk().await;
    let mut long = mail();
    long["bericht"] = json!("Een regel van de brief. ".repeat(900));
    let id = talk.call("factuur_mailen", long).await.id();
    for _ in 0..2 {
        let again = talk
            .call("akkoord_opnieuw_vragen", json!({"voorstel_id": id}))
            .await;
        let words = again.json()["let_op"].as_str().unwrap().to_owned();
        assert!(words.contains("te veel om in een vraag"), "{words}");
    }
    // One that was put does.
    talk.asked(BOOK, booking(), "cancel", || {}).await;
    let again = talk.call(BOOK, booking()).await;
    assert!(
        again.text.contains("is net nog aan de gebruiker gesteld"),
        "{}",
        again.text
    );
}

/// A stop that could not be written down holds, and is said not to be kept until it is there: the server tries it again by itself. A yes on the phone ends it, and
/// where none can the words name no command that does nothing.
#[tokio::test]
async fn a_stop_that_was_not_written_is_tried_again() {
    let open = beside(server().await, true).await;
    let talk = open.fake.talk().await;
    let (dir, state) = (&open.fake.dir, &open.fake.state);
    let (file, lock) = (dir.join("stopped.json"), dir.join("stopped.lock"));
    let blocks = |on: bool| {
        let _ = std::fs::remove_file(&lock);
        match on {
            // A folder in its place: it cannot be opened.
            true => std::fs::create_dir(&lock).unwrap(),
            false => std::fs::remove_dir(&lock).unwrap(),
        }
    };
    let kept = async || {
        let yes = open.get("/status").await["yes"].clone();
        assert_eq!(yes["stopped"], true);
        yes["kept"] == true
    };
    blocks(true);
    let said = open.call("POST", "/stop").await;
    assert_eq!(said.refused(), is(500, "internal"));
    assert!(!kept().await && !file.exists());
    let at = open.get("/status").await["yes"]["stopped_at"].clone();
    state.every_minute();
    assert!(!kept().await, "it still cannot be written");
    // The program that checks a yes goes: only a restart ends it then, for the command finds no stop.
    let program = dir.join("gideon-yes");
    std::fs::rename(&program, dir.join("away")).unwrap();
    assert!(crate::admin::resume(dir).unwrap().contains("niet gestopt"));
    let said = talk.asked(BOOK, booking(), "accept", || {}).await;
    assert!(
        said.text.contains("tot de server opnieuw is gestart"),
        "{}",
        said.text
    );
    std::fs::rename(dir.join("away"), &program).unwrap();
    blocks(false);
    state.every_minute();
    assert!(kept().await && file.exists());
    assert_eq!(open.get("/status").await["yes"]["stopped_at"], at);
    // It outlives the program from here on.
    let again = open.fake.killed_and_started().await;
    again.state.open_yeses(&again.dir, None);
    assert_eq!(again.state.stop_mark(), None);
    let resume = open.prepare("/resume", test_draws()).await;
    assert_eq!(outcome(&open.confirm("/resume", &resume).await).0, "done");
    state.every_minute();
    assert_eq!(open.get("/status").await["yes"]["stopped"], false);
    assert!(open.fake.sent().is_empty());
}

/// It became another, he said yes to that version, and then it was not carried out: he hears that reason, and not once more what was another before.
#[tokio::test]
async fn a_second_yes_that_led_to_nothing_says_its_own_reason() {
    for stop in [true, false] {
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        let ledgers = "GET grootboekrekening/gridtable";
        let before = open.fake.answers.lock().unwrap()[ledgers].clone();
        let renamed = before
            .to_string()
            .replace("Bankkosten", "Kosten van de bank");
        let renamed: Value = serde_json::from_str(&renamed).unwrap();
        assert_ne!(before, renamed);
        let id = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
        open.fake.answer(ledgers, renamed);
        assert_eq!(open.yes_to(&open.ask(&[id]).await).await.0, "not_done");
        let stopped = || {
            open.fake
                .state
                .approvals
                .get(id)
                .unwrap()
                .record
                .proposal
                .stopped
        };
        assert!(stopped().is_some(), "it became another");

        let question = Put::of_waiting(&talk, id).await;
        let statement = open.ask(&[id]).await;
        match stop {
            true => hold(&open),
            false => open
                .fake
                .answer("GET import/gridtable", json!({"__status": 500})),
        }
        let chat = async {
            if stop {
                open.is_running(id).await;
                assert_eq!(open.call("POST", "/stop").await.status, 200);
                open.fake.go_on.add_permits(9);
            }
            question.ends().await
        };
        let (came, (_, texts)) = tokio::join!(open.yes_to(&statement), chat);
        assert_eq!(came.0, "not_done");
        let said: Value = serde_json::from_str(&texts[0]).unwrap();
        let words = said["let_op"].as_str().unwrap();
        assert!(
            words.starts_with("De gebruiker gaf akkoord, maar"),
            "{words}"
        );
        let why = said["voor_de_gebruiker"].as_str().unwrap();
        assert_eq!(why.contains("EB MCP is gestopt"), stop, "{why}");
        assert!(!why.contains("intussen"), "{why}");
        assert_eq!(stopped(), None);
        assert!(open.fake.sent().is_empty());
    }
}

/// Only this phone's attempt failed to start. The chat may already have carried out the very same proposal.
#[tokio::test]
async fn an_unwritable_try_still_reports_what_the_chat_did() {
    for (running, answer, outcome) in [
        (false, None, "done"),
        (true, None, "done"),
        (false, Some(json!({"__status": 409})), "not_known"),
    ] {
        let fake = server().await;
        std::fs::create_dir(fake.dir.join("yeses.json")).unwrap();
        let open = beside(fake, true).await;
        let talk = open.fake.talk().await;
        let put = Put::of(&talk, BOOK, booking()).await;
        let id = open.waits();
        let statement = open.ask(&[id]).await;
        if running {
            hold(&open);
        }
        if let Some(answer) = answer {
            open.fake.answer("POST mutatie", answer);
        }
        put.answer(&talk, "accept").await;
        let came = if running {
            open.is_running(id).await;
            let let_go = async {
                tokio::time::sleep(Duration::from_millis(300)).await;
                open.fake.go_on.add_permits(9);
            };
            let (came, ()) = tokio::join!(open.yes_to(&statement), let_go);
            put.ends().await;
            came
        } else {
            put.ends().await;
            open.yes_to(&statement).await
        };
        assert_eq!(came, (outcome.to_owned(), None));
        assert_eq!(open.fake.sent().len(), 1);
    }
}

/// The old server saved the list username even when the environment supplied a different one.
/// Removing that override at upgrade makes the old hash look like a match.
#[tokio::test]
async fn a_server_lapses_a_legacy_proposal_even_if_the_list_username_matches() {
    use super::disk::{copied, rewritten};

    let fake = server().await;
    let talk = fake.talk().await;
    let id = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
    let old = crate::creds::ServerCredentials {
        environment: HashMap::from([(
            fake.account.id,
            ("ander@voorbeeld.example".into(), "made up".into()),
        )]),
        passwords: Box::new(crate::secrets::memory::MemoryStore::default()),
    };
    assert_ne!(
        old.read(&fake.account).unwrap().username,
        fake.account.username
    );
    let dir = copied(&fake.dir);
    rewritten(&dir, id, 1, |saved| {
        let waiting = saved["waiting"].as_object_mut().unwrap();
        waiting.remove("effectiveLogin");
        waiting.insert(
            "identity".into(),
            json!(crate::proposals::sha256(fake.account.username.as_bytes())),
        );
    });
    let desktop = fake.started_from(copied(&dir)).await;
    assert_eq!(desktop.status(id), Status::Waiting);
    let again = fake.started_as(dir, true, |_| {}).await;
    assert_eq!(
        again.state.signed_in_as(fake.account.id),
        Some(crate::proposals::sha256(fake.account.username.as_bytes()))
    );
    assert_eq!(again.status(id), Status::Lapsed);
    assert!(!again.state.approvals.decide(id, true, now_ms()));
    assert!(again.sent().is_empty());
    assert_eq!(
        fake.killed_and_started_as_server().await.status(id),
        Status::Waiting
    );
}

/// Server credentials are installed once per process. Isolate this restart from the other sign-in tests.
#[tokio::test]
async fn a_different_server_username_lapses_an_old_proposal() {
    const CHILD: &str = "EB_MCP_TEST_CHANGED_LOGIN";
    if std::env::var_os(CHILD).is_none() {
        let name = std::thread::current().name().unwrap().to_owned();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && report.contains("1 passed"),
            "{report}"
        );
        return;
    }
    let fake = server().await;
    let talk = fake.talk().await;
    let id = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
    let account = fake.account.id;
    let changed = "ander@voorbeeld.example";
    crate::creds::use_server(crate::creds::ServerCredentials {
        environment: HashMap::from([(account, (changed.into(), "made up".into()))]),
        passwords: Box::new(crate::secrets::memory::MemoryStore::default()),
    });
    let again = fake.killed_and_started_as_server().await;
    assert_eq!(
        again.state.accounts.get(account).unwrap().username,
        fake.account.username
    );
    assert_eq!(again.status(id), Status::Lapsed);
    assert!(!again.state.approvals.decide(id, true, now_ms()));
    assert!(again.sent().is_empty());
    assert!(
        again
            .state
            .signed_in_as(account)
            .is_some_and(|who| who == crate::proposals::sha256(changed.as_bytes()))
    );
    let talk = again.talk().await;
    let next = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
    let same = again.killed_and_started_as_server().await;
    assert_eq!(same.status(next), Status::Waiting);
}

#[tokio::test]
async fn two_conversations_cannot_open_a_second_question() {
    let fake = server().await;
    let shows = || json!({"elicitation": {}, "extensions": {crate::kaart::EXTENSION: {"mimeTypes": [crate::kaart::MIME]}}});
    let talk = fake.talk_of(shows()).await;
    let other = fake.talk_of(shows()).await;
    let id = talk
        .asked("mutatie_toevoegen", booking(), "cancel", || {})
        .await
        .id();
    for retry in [
        json!({"voorstel_id":id}),
        json!({"voorstel_id":id,"versie":1}),
    ] {
        let open = Put::of_waiting(&talk, id).await;
        let chat = other
            .asked("akkoord_opnieuw_vragen", retry.clone(), "accept", || {})
            .await;
        assert!(chat.questions.is_empty() && chat.text.contains("al open"));
        open.answer(&talk, "cancel").await;
        open.ends().await;
    }
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn a_card_names_gideon_only_while_available() {
    for on in [false, true] {
        let open = beside(server().await, on).await;
        open.fake
            .state
            .accounts
            .set_card_first(open.fake.account.id, true)
            .unwrap();
        let caps = json!({"elicitation": {}, "extensions": {crate::kaart::EXTENSION: {"mimeTypes": [crate::kaart::MIME]}}});
        let talk = open.fake.talk_of(caps).await;
        let id = talk.call(BOOK, booking()).await.id();
        talk.call("voorstel_tonen", json!({"voorstel_id":id})).await;
        let no = talk
            .asked(
                "akkoord_opnieuw_vragen",
                json!({"voorstel_id":id,"versie":1}),
                "decline",
                || {},
            )
            .await;
        assert_eq!(no.questions.len(), 1);
        assert_eq!(
            no.json()["let_op"]
                .as_str()
                .unwrap()
                .contains("in Gideon staan"),
            on
        );
        assert_eq!(open.waits(), id);
    }
}

/// A client that went away in the middle says nothing of it. The next call of its conversation has the question, and the old one counts no more.
#[tokio::test]
async fn the_same_conversation_takes_its_question_over() {
    let fake = server().await;
    let talk = fake.talk().await;
    let id = talk
        .asked("mutatie_toevoegen", booking(), "cancel", || {})
        .await
        .id();
    let old = Put::of_waiting(&talk, id).await;
    let new = Put::of_waiting(&talk, id).await;
    old.answer(&talk, "accept").await;
    let (error, said) = old.ends().await;
    assert!(!error && said[0].contains("latere aanroep"), "{said:?}");
    assert!(fake.sent().is_empty());
    assert_eq!(fake.status(id), Status::Waiting);
    // The place is that of the new one, also after the old call ended.
    let other = fake.talk().await;
    let chat = other
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id": id}),
            "accept",
            || {},
        )
        .await;
    assert!(chat.questions.is_empty() && chat.text.contains("al open"));
    new.answer(&talk, "accept").await;
    assert!(!new.ends().await.0);
    assert_eq!(fake.sent().len(), 1);
}

/// A call that comes too soon asks nothing, and leaves the question that is open.
#[tokio::test]
async fn a_call_that_comes_too_soon_takes_no_question_over() {
    let fake = server().await;
    let talk = fake.talk().await;
    let id = talk
        .asked("mutatie_toevoegen", booking(), "cancel", || {})
        .await
        .id();
    let open = Put::of_waiting(&talk, id).await;
    fake.state.approvals.set_rest(Duration::from_secs(60));
    let soon = talk
        .call("akkoord_opnieuw_vragen", json!({"voorstel_id": id}))
        .await;
    assert!(soon.error && soon.text.contains("net nog"), "{}", soon.text);
    open.answer(&talk, "accept").await;
    assert!(!open.ends().await.0);
    assert_eq!(fake.sent().len(), 1);
}

/// The one lock says whose question it is: an answer that is there keeps the place, and one that was taken over has none to give.
#[tokio::test]
async fn an_answer_and_a_later_call_do_not_both_count() {
    let fake = server().await;
    let talk = fake.talk().await;
    let id = talk.asked(BOOK, booking(), "cancel", || {}).await.id();
    let approvals = &fake.state.approvals;
    let mut first = approvals.begin_question(id, Some("a")).unwrap();
    assert!(approvals.question_is_taken(id, Some("b")));
    assert!(approvals.begin_question(id, Some("b")).is_none());
    let mut second = approvals.begin_question(id, Some("a")).unwrap();
    first.taken_over().await;
    assert!(first.is_taken_over() && !first.has_its_answer());
    // The end of the first leaves the place of the second.
    drop(first);
    assert!(!second.is_taken_over() && second.has_its_answer());
    assert!(approvals.question_is_taken(id, Some("a")));
    assert!(approvals.begin_question(id, Some("a")).is_none());
    assert!(!second.is_taken_over());
    drop(second);
    assert!(!approvals.question_is_taken(id, Some("b")));
    assert!(approvals.begin_question(id, Some("b")).is_some());
}
