//! With "boeken en wijzigen" without approval most changes go at once. What decides what customers get later, with nobody asked then, asks.

use super::goes_out::example_with;
use super::*;

/// Whether this call waits for a yes, or went out at once.
async fn waits(tool: &str, nth: usize, set: impl Fn(&Fake, &mut Value)) -> bool {
    let (fake, mut call) = example_with(Rights::AUTO, tool, nth).await;
    for key in [
        "PUT abonnement/model",
        "PUT emailsjabloonab",
        "PUT aanmaansjabloon",
        "POST emailsjabloonab",
        "POST aanmaansjabloon",
        "POST factuursjabloon",
    ] {
        fake.answer(key, json!(true));
    }
    set(&fake, &mut call);
    let said = fake.talk().await.call(tool, call).await;
    assert!(!said.error, "{tool}: {}", said.text);
    let put = fake.sent().iter().any(|(key, _)| !key.contains("auth"));
    let waits = said.text.contains("\"status\":\"wacht\"");
    assert_ne!(put, waits, "{tool}: {}", said.text);
    waits
}

#[tokio::test]
async fn a_subscription_that_mails_itself_always_asks() {
    const TOOL: &str = "abonnement_wijzigen";
    assert!(!waits(TOOL, 0, |_, _| {}).await, "one that does not");
    assert!(waits(TOOL, 4, |_, _| {}).await);
    // On hold, and taken off: it is one that mails itself all the same.
    let hold = |fake: &Fake, _: &mut Value| {
        fake.with("GET abonnement/71", "geenFactuur", json!(true));
    };
    assert!(waits(TOOL, 4, hold).await);
    let off = |_: &Fake, call: &mut Value| call["automatisch"] = json!(false);
    assert!(waits(TOOL, 4, off).await);
}

#[tokio::test]
async fn the_text_of_a_mail_always_asks() {
    for (tool, id) in [("emailsjabloon_wijzigen", 0), ("sjabloon_wijzigen", 1)] {
        for (field, asks) in [("naam", false), ("onderwerp", true), ("bericht", true)] {
            let only = |_: &Fake, call: &mut Value| {
                let kept = ["id", "soort"].map(|key| (key, call[key].clone()));
                *call = json!({field: "Iets anders"});
                for (key, value) in kept.into_iter().filter(|(_, value)| !value.is_null()) {
                    call[key] = value;
                }
            };
            assert_eq!(waits(tool, id, only).await, asks, "{tool} {field}");
        }
    }
    // A new one, that a subscription can be given after it.
    assert!(waits("emailsjabloon_toevoegen", 0, |_, _| {}).await);
    assert!(
        waits("sjabloon_toevoegen", 0, |_, _| {}).await,
        "a reminder"
    );
    assert!(!waits("sjabloon_toevoegen", 1, |_, _| {}).await, "a layout");
    let name = |_: &Fake, call: &mut Value| *call = json!({"id": call["id"], "van_naam": "Iemand"});
    assert!(waits("emailsjabloon_wijzigen", 0, name).await);
}

/// It is no matter for the right that reaches far: with that one off it asks, and is not refused.
#[tokio::test]
async fn it_asks_also_where_the_far_reaching_right_is_off() {
    let rights = Rights {
        heavy: Level::Off,
        ..Rights::AUTO
    };
    let (fake, call) = example_with(rights, "abonnement_wijzigen", 4).await;
    let said = fake.talk().await.call("abonnement_wijzigen", call).await;
    assert!(said.text.contains("\"status\":\"wacht\""), "{}", said.text);
    let waiting = fake.state.approvals.list();
    assert!(!waiting[0].danger, "an ordinary change");
}

/// Where nobody can say yes it is refused, and nothing goes.
#[tokio::test]
async fn where_nobody_can_approve_it_is_refused() {
    let (fake, call) = example_with(Rights::AUTO, "abonnement_wijzigen", 4).await;
    fake.state.set_headless();
    let said = fake.talk().await.call("abonnement_wijzigen", call).await;
    assert!(
        said.error && said.text.contains("het akkoord van de gebruiker zelf"),
        "{}",
        said.text
    );
    assert!(fake.sent().is_empty() && fake.state.approvals.list().is_empty());
}

/// And with a yes it goes, once.
#[tokio::test]
async fn after_the_yes_it_goes() {
    let (fake, call) = example_with(Rights::AUTO, "emailsjabloon_wijzigen", 0).await;
    fake.answer("PUT emailsjabloonab", json!(true));
    let id = fake
        .talk()
        .await
        .call("emailsjabloon_wijzigen", call)
        .await
        .id();
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1);
}

/// A subscription that gets another template, or that starts to send itself, says the whole text of it.
#[tokio::test]
async fn the_text_is_there_when_the_template_is_picked() {
    const TEXT: &str = "Bericht volgens het e-mailsjabloon";
    for (set, there) in [
        (json!({}), false),
        (json!({"email_sjabloon_id": 5}), true),
        (json!({"automatisch": true}), true),
    ] {
        let (fake, mut call) = example_with(Rights::ASK, "abonnement_wijzigen", 4).await;
        // Really turned on with this change.
        if set["automatisch"] == true {
            fake.with("GET abonnement/71", "autoVerwerk", json!(false));
        }
        fake.answer(
            "GET emailsjabloonab/forfactuur",
            json!([{"id": 5, "naam": "Factuur per mail"}]),
        );
        call.as_object_mut()
            .unwrap()
            .extend(set.as_object().unwrap().clone());
        let (_, said) = fake.says("abonnement_wijzigen", call).await;
        let text = super::goes_out::of(&said, TEXT);
        assert_eq!(text, there.then_some("«Hierbij uw factuur.»"), "{set}");
    }
}

#[test]
fn a_switch_in_an_unknown_form_is_on() {
    for (value, on) in [
        (json!(true), true),
        (json!(1), true),
        (json!("J"), true),
        (json!([]), true),
        (json!(false), false),
        (json!(0), false),
        (json!("0"), false),
        (json!(null), false),
    ] {
        assert_eq!(crate::write::aan(&value), on, "{value}");
    }
}

/// With only a word in the chat to go by it is refused, also where the client could show a question and may not; with such a question it asks.
#[tokio::test]
async fn a_word_in_the_chat_is_not_enough() {
    let ask = async |client: crate::state::ClientApproval| {
        let (fake, call) = example_with(Rights::AUTO, "abonnement_wijzigen", 4).await;
        fake.state.set_headless();
        fake.state.set_chat_approval(true);
        fake.state.set_client_approval(client);
        let talk = fake.talk_of(json!({"elicitation": {}})).await;
        let said = talk
            .asked("abonnement_wijzigen", call, "cancel", || {})
            .await;
        (said.error, said.questions.len(), said.text)
    };
    let (refused, questions, text) = ask(crate::state::ClientApproval::Off).await;
    assert!(refused && questions == 0, "{text}");
    assert!(
        text.contains("een ja in de chat telt hiervoor niet"),
        "{text}"
    );
    let (refused, questions, text) = ask(crate::state::ClientApproval::All).await;
    assert!(!refused && questions == 1, "{text}");
}

/// One that waited already when this came in can have a yes from the chat: that is none for it.
#[tokio::test]
async fn a_word_in_the_chat_does_not_let_it_go() {
    let (fake, call) = example_with(Rights::ASK, "emailsjabloon_toevoegen", 0).await;
    fake.answer("POST emailsjabloonab", json!(true));
    let said = fake
        .talk()
        .await
        .call("emailsjabloon_toevoegen", call)
        .await;
    let (id, place) = (said.id(), crate::approvals::Place::Chat);
    let yes = fake
        .state
        .approvals
        .approve_in_chat(id, None, place, "ja".into(), now_ms());
    assert_eq!(yes, Ok(()));
    let ended = fake.ended(id).await;
    assert_eq!(ended.status, Status::Refused, "{ended:?}");
    assert!(
        ended
            .error
            .unwrap()
            .contains("een ja in de chat telt hiervoor niet")
    );
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
}

/// To whom it mails later is not to be seen: then there is nothing to say yes to. When it stops mailing by itself there is.
#[tokio::test]
async fn one_that_mails_somebody_unseen_is_refused() {
    let (fake, call) = example_with(Rights::ASK, "abonnement_wijzigen", 4).await;
    let relatie: Vec<String> = fake
        .answers
        .lock()
        .unwrap()
        .keys()
        .filter(|key| key.starts_with("GET relatie/"))
        .cloned()
        .collect();
    for key in &relatie {
        fake.answer(key, json!({"__status": 403}));
    }
    let talk = fake.talk().await;
    let said = talk.call("abonnement_wijzigen", call.clone()).await;
    assert!(
        said.error && said.text.contains("aan wie is niet te laten zien"),
        "{}",
        said.text
    );
    assert!(fake.state.approvals.list().is_empty() && fake.sent().is_empty());
    // Neither does one that is put on hold.
    for less in [
        json!({"automatisch": false}),
        json!({"niet_factureren": true}),
    ] {
        let mut call = json!({"id": call["id"]});
        call.as_object_mut()
            .unwrap()
            .extend(less.as_object().unwrap().clone());
        let said = talk.call("abonnement_wijzigen", call).await;
        assert!(!said.error, "{less}: {}", said.text);
        fake.state.approvals.decide(said.id(), false, now_ms());
    }
}
