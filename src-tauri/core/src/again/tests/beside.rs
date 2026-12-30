//! `eb-mcp-server yes on`: a yes in Gideon is a second way beside the question in the chat, and the first of the two counts. With a made-up checker, and with
//! what reached the stand-in as the measure: each change once, whoever was first.

use super::socket::{Open, is};
use super::yes::{NO, checker, given, outcome, test_draws};
use super::*;
use crate::approvals::Place;
use crate::owner::switch::BOOKINGS;
use crate::yes::LIFE;

const BOOK: &str = "mutatie_toevoegen";

/// A server that asks in the chat, with the switch as it is said.
async fn beside(fake: Fake, on: bool) -> Open {
    with(fake, on, NO).await
}

async fn with(fake: Fake, on: bool, otherwise: &str) -> Open {
    fake.state.approvals.set_rest(Duration::ZERO);
    let apart = BOOKINGS.apart_with(&fake.dir, checker(&fake, otherwise), |_| Ok(()));
    fake.state
        .open_yeses_for(&fake.dir, None, vec![apart], LIFE);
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
        let mut call = talk
            .fake
            .post(Some(&talk.session), json!({"jsonrpc": "2.0", "id": 77, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}))
            .await;
        let mut text = String::new();
        loop {
            let chunk = call.chunk().await.unwrap();
            let chunk = chunk.unwrap_or_else(|| panic!("no question in {text}"));
            text.push_str(&String::from_utf8_lossy(&chunk));
            let put = |one: &Value| one["method"] == "elicitation/create";
            if let Some(question) = messages(&text).into_iter().find(put) {
                return Put {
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
        let done = all.find(|m| m["id"] == 77 && m.get("method").is_none());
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

/// Off it takes nothing. On it takes a yes to what waits, a test and the end of a stop, and nothing else: no more rights, and no company goes. The other ways
/// to a yes stay, and off again counts at once.
#[tokio::test]
async fn the_switch_is_for_what_waits_alone() {
    let fake = server().await;
    let id = fake.talk().await.call(BOOK, booking()).await.id();
    let open = beside(fake, false).await;
    let state = &open.fake.state;
    let status = open.get("/status").await;
    assert_eq!(
        status["yes"],
        json!({"on": false, "stopped": false, "stopped_at": null, "stops": "only_on"})
    );
    assert_eq!(status["ways"], json!(["client"]));
    let statement = open.ask(&[id]).await;
    for path in ["/proposals", "/test", "/resume"] {
        let said = open.confirm(path, &statement).await;
        assert_eq!(said.refused(), is(403, "confirm_off"), "{path}");
    }
    BOOKINGS.on_for_test(&open.fake.dir);
    let status = open.get("/status").await;
    assert_eq!(
        status["yes"],
        json!({"on": true, "stopped": false, "stopped_at": null, "stops": "only_on"})
    );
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
            let taken_back = loop {
                let chunk = tokio::time::timeout(Duration::from_secs(20), other.chunk()).await;
                let chunk = chunk.expect("the question is not taken back");
                let chunk = chunk.unwrap().unwrap();
                text.push_str(&String::from_utf8_lossy(&chunk));
                let cancelled = |one: &Value| one["method"] == "notifications/cancelled";
                if let Some(one) = messages(&text).into_iter().find(cancelled) {
                    break one;
                }
            };
            assert_eq!(taken_back["params"]["requestId"], put.question["id"]);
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

/// The answer in the chat was first: the yes in Gideon finds something that waits no more. A no there ends it for both as well.
#[tokio::test]
async fn an_answer_in_the_chat_that_is_first_counts() {
    for action in ["accept", "decline"] {
        let open = beside(server().await, true).await;
        let talk = open.fake.talk().await;
        let put = Put::of(&talk, BOOK, booking()).await;
        let id = open.waits();
        let statement = open.ask(&[id]).await;
        put.answer(&talk, action).await;
        let (error, texts) = put.ends().await;
        assert_eq!(error, action == "decline", "{texts:?}");
        assert_eq!(texts.len(), 1, "nothing of Gideon: {texts:?}");
        let came = open.yes_to(&statement).await;
        assert_eq!(came, ("not_done".to_owned(), Some("changed".to_owned())));
        let went = usize::from(action == "accept");
        assert_eq!(open.fake.sent().len(), went);
        let record = open.fake.state.approvals.get(id).unwrap().record;
        assert_eq!(record.place, Some(Place::Question));
    }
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
        // The one over the socket has a program to start, so the other has to wait a little to meet it.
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
        assert_eq!(
            (came.as_str(), why.as_deref()),
            match in_gideon {
                true => ("done", None),
                false => ("not_done", Some("changed")),
            }
        );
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

/// What is too long for the questions of a client is refused when nobody could see it whole, and waits for Gideon when it can be seen there.
#[tokio::test]
async fn what_is_too_long_for_the_chat_waits_for_gideon() {
    for on in [false, true] {
        let open = beside(server().await, on).await;
        let mut long = mail();
        long["bericht"] = json!("Een regel van de brief. ".repeat(900));
        let said = open.fake.talk().await.call("factuur_mailen", long).await;
        assert!(said.questions.is_empty());
        assert_eq!(said.error, !on, "{}", said.text);
        if !on {
            assert_eq!(open.fake.state.approvals.count(), 0);
            continue;
        }
        let id = said.id();
        let words = said.json()["let_op"].as_str().unwrap().to_owned();
        assert!(words.contains("in Gideon"), "{words}");
        assert_eq!(open.proposal(id).await["ways"], json!(["gideon"]));
        assert_eq!(open.yes_to(&open.ask(&[id]).await).await.0, "done");
        assert_eq!(open.fake.sent().len(), 1);
    }
}

/// A stop from Gideon counts only while a yes does, and says that it does not before it wrote anything. What it does not know in the address is refused first.
#[tokio::test]
async fn a_stop_is_taken_only_while_it_is_on() {
    let fake = server().await;
    let id = fake.talk().await.call(BOOK, booking()).await.id();
    let open = beside(fake, true).await;
    let statement = open.ask(&[id]).await;
    let written = || open.fake.dir.join("stopped.json").exists();
    for on in [true, false] {
        for wrong in [
            "?only=",
            "?only=off",
            "?only=ON",
            "?only=on&only=on",
            "?only=on&more=1",
            "?on=1",
            "?more",
        ] {
            let said = open.call("POST", &format!("/stop{wrong}")).await;
            assert_eq!(said.refused(), is(400, "bad_request"), "{wrong}");
        }
        if on {
            BOOKINGS.off(&open.fake.dir).unwrap();
        }
    }
    for path in ["/stop?only=on", "/stop"] {
        let said = open.call("POST", path).await;
        assert_eq!(said.refused(), is(403, "confirm_off"), "{path}");
    }
    assert!(!written() && open.fake.state.stop_mark().is_some());
    // No ticket went by all that.
    BOOKINGS.on_for_test(&open.fake.dir);
    assert_eq!(open.yes_to(&statement).await.0, "done");
    let said = open.call("POST", "/stop?only=on").await;
    assert_eq!(said.status, 200);
    let at = said.json()["stopped_at"].clone();
    assert!(at.is_string() && written());
    let status = open.get("/status").await;
    assert_eq!(status["yes"]["stopped_at"], at);
    // And without the word it is the same stop.
    assert_eq!(open.call("POST", "/stop").await.json()["stopped_at"], at);
    let resume = open.prepare("/resume", test_draws()).await;
    assert_eq!(outcome(&open.confirm("/resume", &resume).await).0, "done");
    assert_eq!(open.get("/status").await["yes"]["stopped"], false);
}

/// The switch goes off while a stop stands: that stays, also for the chat, and who is told of it hears the command that ends it.
#[tokio::test]
async fn a_stop_stays_when_it_goes_off() {
    let open = beside(server().await, true).await;
    let talk = open.fake.talk().await;
    assert_eq!(open.call("POST", "/stop?only=on").await.status, 200);
    const COMMAND: &str = "eb-mcp-server resume";
    for on in [true, false] {
        if !on {
            BOOKINGS.off(&open.fake.dir).unwrap();
        }
        let said = talk.asked(BOOK, booking(), "accept", || {}).await;
        assert!(
            !said.questions[0].contains("in Gideon"),
            "nobody says yes there now"
        );
        assert!(said.text.contains("EB MCP is gestopt"), "{}", said.text);
        assert_eq!(said.text.contains(COMMAND), !on, "{}", said.text);
    }
    let status = open.get("/status").await["yes"].clone();
    assert_eq!(
        (&status["on"], &status["stopped"]),
        (&json!(false), &json!(true))
    );
    // On again, and what was written cannot be read: that is for the command as well.
    BOOKINGS.on_for_test(&open.fake.dir);
    std::fs::write(open.fake.dir.join("stopped.json"), "{").unwrap();
    let said = talk.asked(BOOK, booking(), "accept", || {}).await;
    assert!(said.text.contains(COMMAND), "{}", said.text);
    assert!(open.fake.sent().is_empty());
    crate::admin::resume(&open.fake.dir).unwrap();
    let said = talk.asked(BOOK, booking(), "accept", || {}).await;
    assert!(!said.error, "{}", said.text);
    assert_eq!(open.fake.sent().len(), 1);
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
                assert_eq!(open.call("POST", "/stop?only=on").await.status, 200);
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
    let apart = BOOKINGS.apart_with(&fake.dir, checker(&fake, NO), |_| Ok(()));
    fake.state
        .open_yeses_for(&fake.dir, None, vec![apart], LIFE);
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
    assert_eq!(gideon(&open.fake).await, (true, true, true));
}

/// Nothing was asked of what is too long for it, so asked again right after that it is no question that rests.
#[tokio::test]
async fn what_was_not_put_does_not_rest() {
    let open = beside(server().await, true).await;
    open.fake.state.approvals.set_rest(Duration::from_secs(60));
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

/// A stop that could not be written down is known to this server alone, and the command that ends one sees nothing. So another way is named.
#[tokio::test]
async fn a_stop_that_was_not_written_names_no_command_that_does_nothing() {
    let open = beside(server().await, true).await;
    let talk = open.fake.talk().await;
    let file = open.fake.dir.join("stopped.json");
    // A folder in its place: it cannot be written, and is no stop once it is gone.
    std::fs::create_dir(&file).unwrap();
    let said = open.call("POST", "/stop?only=on").await;
    assert_eq!(said.refused(), is(500, "internal"));
    std::fs::remove_dir(&file).unwrap();
    BOOKINGS.off(&open.fake.dir).unwrap();
    assert!(
        crate::admin::resume(&open.fake.dir)
            .unwrap()
            .contains("niet gestopt")
    );
    let said = talk.asked(BOOK, booking(), "accept", || {}).await;
    assert!(
        said.text.contains("tot de server opnieuw is gestart") && !said.text.contains("resume"),
        "{}",
        said.text
    );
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
                assert_eq!(open.call("POST", "/stop?only=on").await.status, 200);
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
