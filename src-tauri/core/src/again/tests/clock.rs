//! When the ten seconds begin after a yes: with the first read that decides what goes out, from the moment that read has its turn.

use super::goes_out::example;
use super::money::{SUBSCRIPTIONS, with_subscriptions};
use super::reminder::{REMINDER, reminder, with_reminders};
use super::*;

/// Every answer to `key` takes this long, as long as the task runs.
fn slow(fake: &Fake, key: &str, takes: Duration) -> tokio::task::JoinHandle<()> {
    let answer = fake.answers.lock().unwrap()[key].clone();
    fake.answer(key, json!({"__wait": true, "then": answer}));
    let (asked, go_on, key) = (fake.asked.clone(), fake.go_on.clone(), key.to_owned());
    tokio::spawn(async move {
        let count = || asked.lock().unwrap().iter().filter(|a| **a == key).count();
        let mut answered = count();
        loop {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if count() > answered {
                tokio::time::sleep(takes).await;
                go_on.add_permits(1);
                answered += 1;
            }
        }
    })
}

/// After a yes `key` takes longer than a look may be old: the change does not leave.
async fn is_held(fake: &Fake, tool: &str, call: Value, key: &str) {
    let id = fake.talk().await.call(tool, call).await.id();
    let fresh = Duration::from_millis(150);
    fake.state.set_fresh(fresh);
    let slowly = slow(fake, key, fresh * 2);
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    slowly.abort();
    let said = &now.lines[0].value;
    assert!(said.contains("te veel tijd"), "{tool}, {key}: {said:?}");
    let sent = fake.sent();
    assert!(sent.is_empty(), "{tool}, {key}: {sent:?}");
}

/// A tool that says nothing of its own (`Run::deciding`): from its very first read.
#[tokio::test]
async fn without_a_word_it_begins_at_the_first_read() {
    const TOOL: &str = "mutatie_verwijderen";
    let source = include_str!("../../tools.rs");
    let body = source.split(&format!("async fn {TOOL}(")).nth(1).unwrap();
    let body = body.split("\n    #[tool(").next().unwrap();
    assert!(
        !body.contains("deciding()"),
        "this one has a word of its own"
    );
    let (fake, call) = example(TOOL, 0).await;
    is_held(&fake, TOOL, call, "GET mutatie/nr/16/model").await;
}

#[tokio::test]
async fn of_a_quote_by_mail_all_that_is_read_decides() {
    for key in [
        "GET relatie/3",
        "GET user",
        "GET offerteregel/getbyofferteid/7",
    ] {
        let (fake, call) = example("offerte_mailen", 0).await;
        is_held(&fake, "offerte_mailen", call, key).await;
    }
}

/// The addresses, the text and what is open.
#[tokio::test]
async fn of_a_reminder_all_that_decides_is_within_it() {
    for key in [
        "GET relatie/7",
        "GET aanmaansjabloon/5",
        "GET factuuritem/griditems 21",
    ] {
        let fake = with_reminders(&["F001"]).await;
        is_held(&fake, REMINDER, reminder(&["F001"], true), key).await;
    }
}

/// Of subscriptions all that is read decides, of few and of many.
#[tokio::test]
async fn of_subscriptions_all_that_is_read_decides() {
    for (many, key) in [
        (4, "GET relatie/3"),
        (12, "GET relatie/3"),
        (12, "GET abonnement/gridtable"),
    ] {
        let fake = with_subscriptions(many).await;
        is_held(&fake, SUBSCRIPTIONS, json!({}), key).await;
    }
}

/// The wait for a turn is not counted: what is read after it is as it is then.
#[tokio::test]
async fn it_begins_when_the_read_has_its_turn() {
    let (fake, call) = example("abonnement_verwijderen", 0).await;
    let said = fake.talk().await.call("abonnement_verwijderen", call).await;
    let id = said.id();
    let account = fake.state.accounts.list()[0].id;
    let read = "GET abonnement/71";
    let looks = || {
        fake.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|a| *a == read)
            .count()
    };
    let before = looks();
    // Two others have the two places of this account.
    fake.answer("GET bezet", json!({"__wait": true}));
    let others = [(); 2].map(|()| {
        let state = fake.state.clone();
        tokio::spawn(async move {
            let call = state.api_get(account, "bezet", &[], None, "test").await;
            assert!(call.ok());
        })
    });
    let busy = || {
        fake.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|a| *a == "GET bezet")
            .count()
    };
    while busy() < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let fresh = Duration::from_secs(1);
    fake.state.set_fresh(fresh);
    assert!(fake.state.approvals.decide(id, true, 1));
    tokio::time::sleep(fresh * 3 / 2).await;
    assert_eq!(looks(), before, "it waits for its turn");
    fake.go_on.add_permits(2);
    for other in others {
        other.await.unwrap();
    }
    fake.ended(id).await;
    assert_eq!(fake.sent().len(), 1, "{:?}", fake.sent());
    assert_eq!(looks(), before + 1, "one look was enough");
}

/// After a restart nobody knows how many calls a proposal takes, and others can use up the minute: then its reads wait it out, longer than any other read.
#[tokio::test]
async fn after_a_yes_a_read_waits_out_the_minute() {
    let (fake, call) = example("abonnement_verwijderen", 0).await;
    let said = fake.talk().await.call("abonnement_verwijderen", call).await;
    let id = said.id();
    fake.state.approvals.forget_calls(id);
    let minute = Duration::from_secs(2);
    fake.state.client.minute_is(minute);
    fake.state.client.at_most(6);
    let account = fake.state.accounts.list()[0].id;
    fake.answer("GET bezet", json!({}));
    let other = async || {
        fake.state
            .api_get(account, "bezet", &[], None, "test")
            .await
    };
    // All six of one moment, so there is no room before a whole minute later.
    tokio::time::sleep(minute).await;
    for _ in 0..6 {
        other().await;
    }
    let start = std::time::Instant::now();
    assert!(fake.state.approvals.decide(id, true, 1));
    let refused = other().await;
    assert!(!refused.ok(), "another read gives up");
    fake.ended(id).await;
    assert!(start.elapsed() > minute * 3 / 4, "{:?}", start.elapsed());
    assert_eq!(fake.sent().len(), 1);
}

/// Before a question somebody waits for it: then a read does not wait a minute for its turn, and the app hears that the call still goes on.
#[tokio::test]
async fn the_look_before_a_question_says_that_it_goes_on() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk_of(json!({"elicitation": {}})).await;
    let said = talk
        .asked("mutatie_toevoegen", booking(), "cancel", || {})
        .await;
    let slowly = slow(&fake, "GET import/gridtable", Duration::from_millis(700));
    let call = json!({"jsonrpc": "2.0", "id": 78, "method": "tools/call", "params": {
        "name": "akkoord_opnieuw_vragen", "arguments": {"voorstel_id": said.id()}, "_meta": {"progressToken": "p"}
    }});
    let mut answer = fake.post(Some(&talk.session), call).await;
    let mut text = String::new();
    let put = |text: &str| {
        messages(text)
            .iter()
            .any(|m| m["method"] == "elicitation/create")
    };
    while !put(&text) {
        let chunk = answer.chunk().await.unwrap().expect("a question comes");
        text.push_str(&String::from_utf8_lossy(&chunk));
    }
    slowly.abort();
    let told = messages(&text);
    let told: Vec<f64> = told
        .iter()
        .take_while(|m| m["method"] != "elicitation/create")
        .filter(|m| m["method"] == "notifications/progress")
        .map(|m| m["params"]["progress"].as_f64().unwrap())
        .collect();
    assert!(told.len() >= 2, "{text}");
}

/// From the start of a call that reads much until its question is answered the app hears that it goes on, with a number that only goes up.
#[tokio::test]
async fn a_long_call_says_that_it_goes_on() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk_of(json!({"elicitation": {}})).await;
    let slowly = slow(&fake, "GET import/gridtable", Duration::from_millis(700));
    let call = json!({"jsonrpc": "2.0", "id": 78, "method": "tools/call", "params": {
        "name": "mutatie_toevoegen", "arguments": booking(), "_meta": {"progressToken": "p"}
    }});
    let mut answer = fake.post(Some(&talk.session), call).await;
    let mut text = String::new();
    let told = |text: &str| -> Vec<(f64, String)> {
        let all = messages(text);
        let notes = all
            .iter()
            .filter(|m| m["method"] == "notifications/progress");
        let of = |m: &Value| {
            let said = m["params"]["message"].as_str().unwrap().to_owned();
            (m["params"]["progress"].as_f64().unwrap(), said)
        };
        notes.map(of).collect()
    };
    while !told(&text)
        .iter()
        .any(|(_, said)| said.contains("wacht op het akkoord"))
    {
        let chunk = answer.chunk().await.unwrap().expect("it goes on");
        text.push_str(&String::from_utf8_lossy(&chunk));
    }
    slowly.abort();
    let told = told(&text);
    assert!(told[0].1.starts_with("EB MCP leest"), "{told:?}");
    assert!(told.is_sorted_by(|(a, _), (b, _)| a < b), "{told:?}");
}
