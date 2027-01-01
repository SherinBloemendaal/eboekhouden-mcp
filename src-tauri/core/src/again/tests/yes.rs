//! The yes of the owner in Gideon: with a made-up checker, since the real one belongs to root. And the stop, for everything that leaves.

use std::os::unix::fs::PermissionsExt;

use super::socket::{Answer, Open, example, is, same_shape};
use super::*;
use crate::yes::{Checker, LIFE};

/// A checker that finds the signature "good" good, and gives another one this answer.
pub(super) fn checker(fake: &Fake, otherwise: &str) -> Checker {
    let program = fake.dir.join("gideon-yes");
    let text = format!(
        "#!/bin/sh\n[ \"$1\" = check ] || exit 3\nread -r all\ncase \"$all\" in\n*'\"signature\":\"good\"'*) echo '{{\"good\": true, \"device\": \"iPhone van Sherin\"}}' ;;\n*) {otherwise} ;;\nesac\n"
    );
    std::fs::write(&program, text).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    Checker {
        program,
        wait: Duration::from_secs(5),
    }
}

/// How the yeses stand in the status, with this stop.
pub(super) fn yes_is(on: bool, stopped_at: Value, resumes: &str) -> Value {
    json!({"on": on, "rights": false, "stopped": !stopped_at.is_null(), "stopped_at": stopped_at, "kept": true, "stops": "always", "resumes": resumes})
}

pub(super) const NO: &str = "echo '{\"good\": false, \"why\": \"signature\"}'";

async fn on(fake: Fake) -> Open {
    let checker = checker(&fake, NO);
    fake.state.open_yeses(&fake.dir, Some(checker));
    Open::new(fake).await
}

/// What the app gives back on a statement.
pub(super) fn given(statement: &Value, signature: &str) -> String {
    let ticket = &statement["ticket"];
    json!({"ticket": ticket, "device": "6c65dyz6h5etjc8v9ff1", "signature": signature}).to_string()
}

pub(super) fn outcome(answer: &Answer) -> (Value, Value) {
    let body = answer.json();
    assert_eq!(answer.status, 200, "{body}");
    (body["outcome"].clone(), body["why"].clone())
}

impl Open {
    /// The statement of a `prepare`, read.
    pub(super) async fn prepare(&self, path: &str, body: Value) -> Value {
        let answer = self
            .give(&format!("{path}/prepare"), &body.to_string())
            .await;
        let body = answer.json();
        assert_eq!(answer.status, 200, "{body}");
        serde_json::from_str(body["statement"].as_str().unwrap()).unwrap()
    }

    pub(super) async fn confirm(&self, path: &str, statement: &Value) -> Answer {
        self.give(&format!("{path}/confirm"), &given(statement, "good"))
            .await
    }

    /// A statement for these proposals as they are now.
    pub(super) async fn ask(&self, ids: &[u64]) -> Value {
        let mut proposals = Vec::new();
        for id in ids {
            let one = self.proposal(*id).await;
            proposals
                .push(json!({"id": one["id"], "version": one["version"], "shown": one["shown"]}));
        }
        let body = json!({"draws": ["books/booking/1"], "proposals": proposals});
        self.prepare("/proposals", body).await
    }

    pub(super) async fn tries(&self) -> Vec<Value> {
        let all = self.get("/proposals").await;
        all["last_tries"].as_array().unwrap().clone()
    }
}

pub(super) fn test_draws() -> Value {
    json!({"draws": ["books/test/1", "books/resume/1"]})
}

/// Two bookings that have nothing in common.
async fn two(fake: &Fake) -> (u64, u64) {
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    (first, talk.call("factuur_mailen", mail()).await.id())
}

/// As it is in this version: nothing checks a yes, so none is taken, whatever is given and before that is looked at.
#[tokio::test]
async fn without_a_checker_there_is_no_yes() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (first, _) = two(&fake).await;
    fake.state.open_yeses(&fake.dir, None);
    let open = Open::new(fake).await;
    let yes = open.get("/status").await["yes"].clone();
    assert_eq!(yes, yes_is(false, Value::Null, "server"));
    let statement = open.ask(&[first]).await;
    for path in ["/proposals", "/test", "/resume"] {
        for body in [given(&statement, "good"), "{".into(), String::new()] {
            let said = open.give(&format!("{path}/confirm"), &body).await;
            assert_eq!(said.refused(), is(403, "confirm_off"), "{path}");
        }
    }
    let test = open.prepare("/test", test_draws()).await;
    assert_eq!(
        open.confirm("/test", &test).await.refused(),
        is(403, "confirm_off")
    );
    assert_eq!(open.proposal(first).await["state"], "waiting");
    assert!(open.tries().await.is_empty() && open.fake.sent().is_empty());
}

/// Only what root writes in what starts the server turns it on. No setting does: an agent could write that.
#[test]
fn no_setting_turns_it_on() {
    let dir = std::env::temp_dir().join(format!("ebmcp-setting-{}", Uuid::new_v4()));
    let config = |more: Option<&str>| {
        crate::server::Config::from(|name| match name {
            "EB_MCP_TOKEN" => Some("x".repeat(40)),
            "EB_MCP_DATA" => Some(dir.display().to_string()),
            // Those that have a form of their own are left out: anything else is a setting nobody knows.
            "EB_MCP_LISTEN" | "EB_MCP_HOSTS" | "EB_MCP_FILES" | "EB_MCP_PASSWORDS" => None,
            "EB_MCP_IDLE_MINUTES" | "EB_MCP_HISTORY_DAYS" | "EB_MCP_REQUEST_DAYS" => None,
            "EB_MCP_CLIENT_APPROVAL" => more.map(|_| "alles".to_owned()),
            _ => more.map(str::to_owned),
        })
        .unwrap()
        .0
    };
    assert!(!config(None).owner_approval);
    assert!(!config(Some("ja")).owner_approval);
    // And where it is asked for, it holds only on the ground it needs: this test has none of that.
    let mut asked = config(None);
    assert!(crate::server::approved_by_owner(&mut asked, None).is_err());
    assert!(!asked.owner_approval);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The server as root starts it: what needs a yes waits for the owner, whatever a client can show, and only he can give it.
#[tokio::test]
async fn only_the_owner_approves_on_his_server() {
    let fake = Fake::new(Rights::ASK).await;
    fake.state.set_headless();
    let checker = checker(&fake, NO);
    fake.state.open_yeses(&fake.dir, Some(checker));
    let fake = fake.serve(false).await;
    let talk = fake.talk().await;
    let said = talk.call("factuur_mailen", mail()).await;
    assert!(!said.error, "{}", said.text);
    let answer: Value = serde_json::from_str(&said.text).unwrap();
    assert_eq!(answer["status"], "wacht");
    let words = answer["let_op"].as_str().unwrap();
    assert!(
        words.contains("in Gideon") && !words.contains("akkoord_opnieuw_vragen"),
        "{words}"
    );
    let again = talk.call("factuur_mailen", mail()).await;
    assert!(
        again.error && again.text.contains("in Gideon"),
        "{}",
        again.text
    );
    let how: Value = serde_json::from_str(&talk.call("status", json!({})).await.text).unwrap();
    assert!(how["akkoord"].as_str().unwrap().contains("in Gideon"));
    let id = said.id();
    let tools = crate::tools::EbMcp::new(fake.state.clone()).tool_names();
    assert!(tools.contains(&"akkoord_status".to_owned()));
    for none in ["akkoord_geven", "akkoord_opnieuw_vragen"] {
        assert!(!tools.contains(&none.to_owned()), "{none}");
    }
    assert!(fake.sent().is_empty());
    let open = Open::new(fake).await;
    assert_eq!(open.get("/status").await["ways"], json!(["gideon"]));
    // The program that checks is away for a while. Nobody can say yes then, and what waits goes on waiting for him alone.
    let program = open.fake.dir.join("gideon-yes");
    std::fs::rename(&program, open.fake.dir.join("away")).unwrap();
    assert_eq!(open.get("/status").await["ways"], json!([]));
    let state = &open.fake.state;
    assert!(state.asks_owner() && state.cannot_approve(true, false).is_none());
    std::fs::rename(open.fake.dir.join("away"), &program).unwrap();
    let statement = open.ask(&[id]).await;
    let said = open.confirm("/proposals", &statement).await;
    assert_eq!(outcome(&said), (json!("done"), Value::Null));
    assert_eq!(open.fake.sent().len(), 1);
}

#[tokio::test]
async fn a_ticket_is_good_once_and_only_with_a_good_check() {
    let open = on(Fake::new(Rights::ASK).await).await;
    assert_eq!(open.get("/status").await["yes"]["on"], true);
    let statement = open.prepare("/test", test_draws()).await;
    assert_eq!(
        (
            &statement["server"],
            &statement["action"],
            &statement["form"]
        ),
        (&json!("books"), &json!("test"), &json!(1))
    );
    let bad = open.give("/test/confirm", &given(&statement, "bad")).await;
    assert_eq!(bad.refused(), is(403, "proof_refused"));
    assert_eq!(bad.json()["reason"], "signature");
    // The ticket stayed, and is one of a test and of nothing else.
    let elsewhere = open.confirm("/proposals", &statement).await;
    assert_eq!(elsewhere.refused(), is(409, "no_approval"));
    let (one, other) = tokio::join!(
        open.confirm("/test", &statement),
        open.confirm("/test", &statement)
    );
    let mut said = [one.status, other.status];
    said.sort_unstable();
    assert_eq!(said, [200, 409], "of two at one moment one gets it");
    let good = if one.status == 200 { &one } else { &other };
    assert_eq!(outcome(good), (json!("done"), Value::Null));
    for draws in [json!({}), json!({"draws": ["mail/test/1"]})] {
        let said = open.give("/test/prepare", &draws.to_string()).await;
        assert_eq!(said.refused(), is(409, "app_too_old"));
    }
}

/// Its time is over: by the word of the checker, by our own look before it is asked, and by the one after it, that took too long. Each throws the ticket
/// away and says so, once: of a ticket that is not there any more nobody knows here what became of it.
#[tokio::test]
async fn a_yes_that_is_over_says_so_once() {
    for (otherwise, life, pause, signature) in [
        ("echo '{\"good\": false, \"why\": \"over\"}'", 60, 0, "late"),
        (NO, 1, 1_100, "good"),
        (
            "sleep 2.2; echo '{\"good\": true, \"device\": \"x\"}'",
            // Whole seconds count in a statement, so more than one is left when the checker is asked.
            2,
            0,
            "slow",
        ),
    ] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
        let checker = checker(&fake, otherwise);
        let life = Duration::from_secs(life);
        fake.state
            .open_yeses_for(&fake.dir, Some(checker), Vec::new(), life);
        let open = Open::new(fake).await;
        let statement = open.ask(&[id]).await;
        tokio::time::sleep(Duration::from_millis(pause)).await;
        let given = given(&statement, signature);
        let said = open.give("/proposals/confirm", &given).await;
        assert_eq!(said.refused(), is(409, "no_approval"), "{signature}");
        assert_eq!(said.json()["reason"], "over", "{signature}");
        let again = open.give("/proposals/confirm", &given).await;
        assert_eq!(again.refused(), is(409, "no_approval"), "{signature}");
        assert_eq!(again.json()["reason"], Value::Null, "{signature}");
        // Nothing began: it waits, no try is written down, and nothing went out.
        assert!(open.tries().await.is_empty() && open.fake.sent().is_empty());
        assert_eq!(open.fake.state.approvals.count(), 1);
    }
}

/// Two calls with one yes that the checker finds over at one moment: one of them had the ticket.
#[tokio::test]
async fn of_two_that_are_over_one_says_so() {
    let fake = Fake::new(Rights::ASK).await;
    let checker = checker(
        &fake,
        "sleep 0.3; echo '{\"good\": false, \"why\": \"over\"}'",
    );
    fake.state.open_yeses(&fake.dir, Some(checker));
    let open = Open::new(fake).await;
    let given = given(&open.prepare("/test", test_draws()).await, "late");
    let (one, other) = tokio::join!(
        open.give("/test/confirm", &given),
        open.give("/test/confirm", &given)
    );
    let reasons = [&one, &other].map(|said| {
        assert_eq!(said.refused(), is(409, "no_approval"));
        said.json()["reason"].clone()
    });
    assert!(reasons.contains(&json!("over")) && reasons.contains(&Value::Null));
}

/// Whatever the checker does but its one good line is no, and leaves the ticket.
#[tokio::test]
async fn anything_else_of_the_checker_is_no() {
    for otherwise in [
        "exit 0",
        "echo '{\"good\": true, \"device\": \"x\"}'; exit 1",
        "echo '{\"good\": true, \"device\": \"x\"}'; echo more",
        "echo '{\"good\": true}'",
        "echo true",
    ] {
        let fake = Fake::new(Rights::ASK).await;
        let checker = checker(&fake, otherwise);
        fake.state.open_yeses(&fake.dir, Some(checker));
        let open = Open::new(fake).await;
        let statement = open.prepare("/test", test_draws()).await;
        let said = open.give("/test/confirm", &given(&statement, "bad")).await;
        assert_eq!(said.refused(), is(403, "proof_refused"), "{otherwise}");
        let good = open.confirm("/test", &statement).await;
        assert_eq!(good.status, 200, "{otherwise}");
    }
}

/// A yes to two proposals carries both out, once, and says so for each.
#[tokio::test]
async fn a_yes_to_two_proposals() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (first, second) = two(&fake).await;
    let open = on(fake).await;
    let shown = [open.proposal(first).await, open.proposal(second).await];
    let statement = open.ask(&[second, first]).await;
    assert_eq!(statement["action"], "booking");
    assert_eq!(statement["mark"], Value::Null);
    let about = statement["about"]["proposals"].as_array().unwrap();
    for (one, seen) in about.iter().zip(&shown) {
        for name in [
            "id", "version", "about", "what", "total", "for_good", "warnings", "words",
        ] {
            assert_eq!(one[name], seen[name], "{name}");
        }
        assert_eq!(one["kind"], seen["right"]);
        assert_eq!(one["company"]["administration"], "Studio Noord B.V.");
        assert_eq!(one["mark"].as_str().unwrap().len(), 64);
    }
    // As the app draws it: the first is a booking and the second a mail, there and here.
    let theirs = example("yes-booking");
    for (at, one) in about.iter().enumerate() {
        same_shape(one, &theirs["about"]["proposals"][at], "proposal");
    }
    same_shape(&statement, &theirs, "statement");
    // The lines of the invoice are nowhere in the words of a mail.
    assert_eq!(about[1]["invoice"], shown[1]["mail"]["invoice"]);
    assert_ne!(about[0]["mark"], about[1]["mark"]);
    let again = open.ask(&[first, second]).await;
    assert_eq!(
        again["about"], statement["about"],
        "the same in whatever order it is asked"
    );

    let said = open.confirm("/proposals", &statement).await;
    assert_eq!(outcome(&said), (json!("done"), Value::Null));
    let part = |id: u64| json!({"id": id.to_string(), "outcome": "done", "why": null});
    assert_eq!(said.json()["parts"], json!([part(first), part(second)]));
    assert_eq!(open.fake.sent().len(), 2);
    let line = open.get("/history").await["items"][0].clone();
    assert_eq!(
        (&line["by"], &line["place"]),
        (&json!("owner"), &json!("gideon"))
    );
    // It is there to ask after, by its ticket.
    let tries = open.tries().await;
    assert_eq!(tries.len(), 1);
    assert_eq!(tries[0]["ticket"], statement["ticket"]);
    assert_eq!(
        (&tries[0]["outcome"], &tries[0]["parts"]),
        (&json!("done"), &said.json()["parts"])
    );
    let twice = open.confirm("/proposals", &statement).await;
    assert_eq!(twice.refused(), is(409, "no_approval"));
    // The other statement is of what is done by now: it hears that, and does nothing.
    let late = open.confirm("/proposals", &again).await;
    assert_eq!(outcome(&late), (json!("done"), Value::Null));
    assert_eq!(open.fake.sent().len(), 2);
}

/// What a screen shows beside a proposal is in no yes: the form of that has no place for it, and it can become another meanwhile.
#[tokio::test]
async fn a_statement_says_only_what_the_proposal_is() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    let talk = fake.talk().await;
    let invoice = talk
        .call("mutatie_toevoegen", super::facts::wood())
        .await
        .id();
    let payment = json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010", "omschrijving": "Hout",
        "betalingen": [{"relatie_id": 812, "factuur": "HE-26-4417", "bedrag": 1284.29}]
    });
    let payment = talk.call("mutatie_toevoegen", payment).await.id();
    let open = on(fake).await;
    let statement = open.ask(&[invoice, payment]).await;
    let theirs = &example("yes-booking")["about"]["proposals"][0];
    let names = |one: &Value| one.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    let ours = statement["about"]["proposals"].as_array().unwrap();
    for one in ours {
        assert_eq!(names(one), names(theirs));
    }
    let warning = &ours[1]["warnings"][0];
    assert_eq!(names(warning), names(&theirs["warnings"][0]));
    assert_eq!(warning["kind"], "invoice_waits");
    // One yes to both: the invoice and then its payment.
    let said = open.confirm("/proposals", &statement).await;
    assert_eq!(outcome(&said), (json!("done"), Value::Null));
    assert_eq!(open.fake.sent().len(), 2);
}

/// One that is another by the time of the yes is left out, and the others go. So is one that turns out to be another at e-Boekhouden.
#[tokio::test]
async fn one_that_changed_is_left_out() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (first, second) = two(&fake).await;
    let open = on(fake).await;
    let statement = open.ask(&[first, second]).await;
    // A look finds another invoice before the yes.
    open.fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 900.0}]),
    );
    open.fake
        .state
        .approvals
        .look(second)
        .unwrap()
        .await
        .unwrap();
    let said = open.confirm("/proposals", &statement).await.json();
    assert_eq!(said["outcome"], "partly");
    assert_eq!(said["parts"][0]["outcome"], "done");
    assert_eq!(
        said["parts"][1],
        json!({"id": second.to_string(), "outcome": "not_done", "why": "changed"})
    );
    assert_eq!(open.fake.sent().len(), 1);
    assert_eq!(open.proposal(second).await["state"], "waiting");

    // The same, but found only after the yes.
    let statement = open.ask(&[second]).await;
    open.fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 950.0}]),
    );
    let said = open.confirm("/proposals", &statement).await.json();
    assert_eq!(said["parts"][0]["why"], "changed");
    // And when it could not be looked at.
    let statement = open.ask(&[second]).await;
    open.fake.answer("GET factuur/12", json!({"__status": 500}));
    let said = open.confirm("/proposals", &statement).await.json();
    assert_eq!(said["parts"][0]["why"], "not_looked");
    assert_eq!(open.fake.sent().len(), 1);
}

/// What may have gone is not known, and nothing tries it again.
#[tokio::test]
async fn one_without_an_answer_is_not_known() {
    // Also when it answers, in a form that nobody knows (`answer`).
    for odd in [json!({"__cut": true}), json!({"iets": 1})] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let (first, second) = two(&fake).await;
        let open = on(fake).await;
        open.fake.answer("POST mutatie", odd.clone());
        let statement = open.ask(&[first, second]).await;
        let said = open.confirm("/proposals", &statement).await.json();
        assert_eq!(said["outcome"], "not_known", "{odd}");
        let outcomes: Vec<&Value> = said["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| &p["outcome"])
            .collect();
        assert_eq!(outcomes, [&json!("not_known"), &json!("done")]);
        assert_eq!(open.proposal(first).await["state"], "unknown");
        assert_eq!(open.fake.sent().len(), 2);
    }
}

/// The booking is there, and the file that was said yes to with it is not, or nobody knows. That is not what the owner signed, so it is not `done`, also after a
/// restart. In the history it is a booking that was made, with a word on its file.
#[tokio::test]
async fn a_booking_without_its_file_is_not_done() {
    let (upload, link) = ("POST folder/upload", "POST folderkoppel/koppel/item");
    for (key, answer, outcome) in [
        (upload, json!({}), "not_known"),
        (upload, json!({"saved": false}), "not_known"),
        (link, json!({"__cut": true}), "not_known"),
        (link, json!(false), "not_known"),
        (link, json!(true), "done"),
    ] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        fake.answer(key, answer.clone());
        let mut call = booking();
        call["bijlage_base64"] = json!("JVBERi0xLjQ=");
        call["bijlage_naam"] = json!("bon.pdf");
        let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
        let open = on(fake).await;
        let statement = open.ask(&[id]).await;
        let said = open.confirm("/proposals", &statement).await.json();
        let part = json!({"id": id.to_string(), "outcome": outcome, "why": null});
        assert_eq!(said["parts"][0], part, "{key} {answer}");
        let one = open.proposal(id).await;
        assert_eq!(one["state"], "done", "{key} {answer}");
        let again = open.fake.killed_and_started().await;
        let ended = crate::owner::tries::how_it_stands(&again.state.approvals, id);
        let is_done = ended == crate::yes::Ended::DONE;
        assert_eq!(is_done, outcome == "done", "{key} {answer}");
        assert_eq!(is_done, ended != crate::yes::Ended::NOT_KNOWN);
    }
}

/// e-Boekhouden does a part of what was asked and refuses the rest in words. The owner hears `not_known`, and in the history stands what was refused.
#[tokio::test]
async fn what_was_refused_in_part_is_not_done() {
    let one = json!({"successIds": ["F001"], "errorIds": [{"factuur": "F002", "errorMessage": "Periode is afgesloten"}]});
    let all = json!({"successIds": ["F001", "F002"], "errorIds": []});
    let rules = |booked: u64, failed: u64| json!({"countImport": 2, "countMutatie": booked, "countErrors": failed});
    let (posts, lines) = ("POST openpost/wegboeken", "POST import/verwerk");
    for (key, answer, why) in [
        (posts, one, Some("«F002»: «Periode is afgesloten»")),
        (posts, all, None),
        (lines, rules(1, 1), Some("Niet gelukt: 1")),
        (lines, rules(1, 0), None),
    ] {
        let tool = match key == posts {
            true => "openpost_afboeken",
            false => "importregels_verwerken",
        };
        let (fake, mut call) = super::goes_out::example(tool, 0).await;
        if key == posts {
            let columns = [
                "mutFactuur",
                "relatieId",
                "bedrijf",
                "sBedrag",
                "teOntvangen",
                "sVervaldatum",
            ];
            let row =
                |number: &str| json!([number, 7, "Bakkerij Jansen", 121.0, 121.0, "01-10-2026"]);
            let both = json!([row("F001"), row("F002")]);
            fake.answer("GET openpost/gridtable/openpost", grid(&columns, both));
            let second = json!({"factuur": "F002", "relatie_id": 7});
            call["posten"].as_array_mut().unwrap().push(second);
        }
        fake.answer(key, answer.clone());
        let said = fake.talk().await.call(tool, call).await;
        assert!(!said.error, "{}", said.text);
        let id = said.id();
        let open = on(fake).await;
        let statement = open.ask(&[id]).await;
        let said = open.confirm("/proposals", &statement).await.json();
        let outcome = if why.is_some() { "not_known" } else { "done" };
        assert_eq!(said["parts"][0]["outcome"], outcome, "{answer}: {said}");
        let record = open.fake.state.approvals.get(id).unwrap().record;
        assert_eq!(record.status, Status::Done);
        match why {
            Some(why) => assert!(record.note.unwrap().contains(why), "{answer}"),
            None => assert_eq!(record.note, None, "{answer}"),
        }
    }
}

/// Reminders that went to one and not to the other: that is not what was said yes to.
#[tokio::test]
async fn reminders_that_did_not_reach_all_are_not_done() {
    let columns = [
        "mutFactuur",
        "relatieId",
        "bedrijf",
        "sBedrag",
        "teOntvangen",
        "sVervaldatum",
    ];
    let both = json!([
        ["F001", 7, "Bakkerij Jansen", 121.0, 121.0, "01-10-2026"],
        ["F002", 8, "Molen De Hoop", 121.0, 121.0, "01-10-2026"]
    ]);
    let hoop = json!({"id": 8, "bedrijf": "Molen De Hoop", "email": "info@hoop.example"});
    for (without, outcome) in [(0, "done"), (1, "not_known")] {
        let fake = super::reminder::with_reminders(&["F001"]).await;
        fake.answer(
            "GET openpost/gridtable/openpost",
            grid(&columns, both.clone()),
        );
        fake.answer("GET relatie/8", hoop.clone());
        fake.answer(
            "POST OpenPost/aanmaning",
            json!({"sendEmails": 2 - without, "noEmail": without}),
        );
        let call = json!({"posten": [{"factuur": "F001", "relatie_id": 7}, {"factuur": "F002", "relatie_id": 8}]});
        let id = fake.talk().await.call("aanmaning_versturen", call).await;
        let id = id.id();
        let open = on(fake).await;
        let statement = open.ask(&[id]).await;
        let said = open.confirm("/proposals", &statement).await.json();
        assert_eq!(said["parts"][0]["outcome"], outcome, "{said}");
        assert_eq!(open.proposal(id).await["state"], "done");
        let detail = open.fake.state.approvals.get(id).unwrap();
        let data = &detail.result.as_ref().unwrap()["data"];
        if without > 0 {
            let why = data["voor_de_gebruiker"].as_str().unwrap();
            assert_eq!(detail.record.note.as_deref(), Some(why));
        } else {
            assert_eq!(detail.record.note, None);
        }
        assert_eq!(open.fake.sent().len(), 1);
    }
}

/// One yes to a payment and its invoice, the payment asked first. When the invoice does not become a booking the payment did not go
/// either, and says why.
#[tokio::test]
async fn one_yes_to_an_invoice_and_its_payment() {
    // Also when nobody looked at the payment since the invoice came, so that it does not name that one.
    for (good, looks) in [(true, true), (false, true), (true, false), (false, false)] {
        let fake = super::facts::with_btw(Rights::ASK).await;
        let talk = fake.talk().await;
        let pays = super::past::payment();
        let pays = talk.call("mutatie_toevoegen", pays).await.id();
        let invoice = super::facts::wood();
        let invoice = talk.call("mutatie_toevoegen", invoice).await.id();
        let open = on(fake).await;
        let look = format!("/proposals/{pays}/look");
        if looks {
            assert_eq!(open.call("POST", &look).await.status, 200);
        }
        if !good {
            open.fake.answer("POST mutatie", json!({"__status": 400}));
        }
        let statement = open.ask(&[pays, invoice]).await;
        let said = open.confirm("/proposals", &statement).await.json();
        let kinds = open.fake.sent();
        let kinds = kinds.iter().map(|(_, body)| &body["mutatie"]["soort"]);
        let kinds: Vec<_> = kinds.collect();
        let part = |id: u64| {
            let parts = said["parts"].as_array().unwrap().iter();
            let id = json!(id.to_string());
            parts.clone().find(|part| part["id"] == id).unwrap().clone()
        };
        if good {
            assert_eq!(said["outcome"], "done", "{said}");
            assert_eq!(kinds, [&json!(1), &json!(4)]);
            continue;
        }
        assert_eq!(said["outcome"], "not_done", "{said}");
        assert_eq!(part(invoice)["why"], "failed");
        assert_eq!(part(pays)["why"], "other");
        assert_eq!(kinds, [&json!(1)]);
        let one = open.proposal(pays).await;
        assert_eq!(one["state"], "waiting");
        let why = format!("voorstel {invoice} was mislukt");
        assert!(one["warnings"].to_string().contains(&why), "{one}");
    }
}

/// The program stops while it carries a yes out. After it the try says how it ended, from what became of each.
#[tokio::test]
async fn a_yes_that_broke_off_is_told_after_a_restart() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (first, second) = two(&fake).await;
    let open = on(fake).await;
    open.fake.answer("POST mutatie", json!({"__wait": true}));
    let statement = open.ask(&[first, second]).await;
    let path = "/proposals/confirm";
    let body = given(&statement, "good");
    let asks = open.give(path, &body);
    let stops = async {
        for _ in 0..500 {
            if !open.fake.sent().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // While it goes on neither is there.
        let going = open.tries().await.remove(0);
        assert_eq!(
            (&going["outcome"], &going["parts"]),
            (&Value::Null, &Value::Null)
        );
        let again = open.fake.killed_and_started().await;
        again.state.open_yeses(&again.dir, None);
        let tries = again
            .state
            .tries()
            .unwrap()
            .last(&["booking"], None)
            .unwrap();
        assert_eq!(tries[0]["ticket"], statement["ticket"]);
        assert_eq!(tries[0]["outcome"], "not_known");
        assert_eq!(tries[0]["parts"][0]["outcome"], "not_known");
        assert_eq!(
            tries[0]["parts"][1],
            json!({"id": second.to_string(), "outcome": "not_done", "why": "not_looked"})
        );
        open.fake.go_on.add_permits(1);
    };
    let (said, ()) = tokio::join!(asks, stops);
    assert_eq!(said.json()["outcome"], "done");
}

/// A yes is good for a few minutes. One whose turn comes later does not leave.
#[tokio::test]
async fn a_yes_that_is_over_does_not_leave() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (first, _) = two(&fake).await;
    let checker = checker(&fake, NO);
    let line = json!([[7, "2026-11-06T00:00:00", -2.0, "Parkeergarage", 11]]);
    fake.state
        .open_yeses_for(&fake.dir, Some(checker), Vec::new(), Duration::from_secs(2));
    let open = Open::new(fake).await;
    let statement = open.ask(&[first]).await;
    open.fake.answer(
        "GET import/gridtable",
        json!({"__wait": true, "then": bank_lines(line)}),
    );
    let body = given(&statement, "good");
    let asks = open.give("/proposals/confirm", &body);
    let late = async {
        tokio::time::sleep(Duration::from_millis(3100)).await;
        open.fake.go_on.add_permits(1);
    };
    let (said, ()) = tokio::join!(asks, late);
    assert_eq!(said.json()["parts"][0]["why"], "expired");
    assert!(open.fake.sent().is_empty());
    let waits = open.proposal(first).await;
    assert_eq!(waits["state"], "waiting");
    let words = waits["words"][0]["value"].as_str().unwrap();
    assert!(words.contains("maar een beperkte tijd geldig"), "{words}");
    // One that is over before it is given is no yes at all.
    let statement = open.ask(&[first]).await;
    tokio::time::sleep(Duration::from_millis(3100)).await;
    let said = open.confirm("/proposals", &statement).await;
    assert_eq!(said.refused(), is(409, "no_approval"));
}

/// What a yes is asked for has to wait as it was shown, at most ten at once.
#[tokio::test]
async fn a_statement_is_of_what_waits() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (first, second) = two(&fake).await;
    let open = on(fake).await;
    let one = open.proposal(first).await;
    let of =
        |one: &Value| json!({"id": one["id"], "version": one["version"], "shown": one["shown"]});
    let ask = async |proposals: Value| {
        let body = json!({"draws": ["books/booking/1"], "proposals": proposals});
        open.give("/proposals/prepare", &body.to_string()).await
    };
    let mut other = one.clone();
    other["version"] = json!(9);
    assert_eq!(ask(json!([of(&other)])).await.refused(), is(409, "changed"));
    other["id"] = json!("999");
    assert_eq!(
        ask(json!([of(&other)])).await.refused(),
        is(404, "no_proposal")
    );
    // The number as the server writes it, and no other way.
    let mut zero = of(&one);
    zero["id"] = json!(format!("0{first}"));
    assert_eq!(ask(json!([zero])).await.refused(), is(404, "no_proposal"));
    assert_eq!(ask(json!([])).await.refused(), is(400, "bad_request"));
    assert_eq!(
        ask(json!([of(&one), of(&one)])).await.refused(),
        is(400, "bad_request")
    );
    let eleven: Vec<Value> = (0..11).map(|_| of(&one)).collect();
    assert_eq!(ask(json!(eleven)).await.refused(), is(400, "bad_request"));
    assert!(open.fake.state.approvals.decide(second, false, now_ms()));
    let gone = open.proposal(second).await;
    let said = ask(json!([of(&one), of(&gone)])).await;
    assert_eq!(said.refused(), is(409, "ended"));
    assert_eq!(said.json()["proposal"]["id"], gone["id"]);
}

/// Nothing leaves while there is a stop: on no yes from anywhere, and without one neither. No yes of before it counts after it.
#[tokio::test]
async fn a_stop_holds_for_everything_that_leaves() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (first, second) = two(&fake).await;
    let open = on(fake).await;
    let state = &open.fake.state;
    let statement = open.ask(&[first]).await;
    let stopped = open.call("POST", "/stop").await.json();
    let at = stopped["stopped_at"].clone();
    assert!(at.is_string());
    assert_eq!(
        open.call("POST", "/stop").await.json()["stopped_at"],
        at,
        "of the first"
    );
    assert_eq!(
        open.get("/status").await["yes"],
        yes_is(true, at.clone(), "phone")
    );
    // No yes is prepared or taken, but for the two that go through it.
    let one = open.proposal(first).await;
    let body = json!({"draws": ["books/booking/1"], "proposals": [{"id": one["id"], "version": one["version"], "shown": one["shown"]}]});
    let said = open.give("/proposals/prepare", &body.to_string()).await;
    assert_eq!(said.refused(), is(403, "stopped"));
    assert_eq!(
        open.confirm("/proposals", &statement).await.refused(),
        is(403, "stopped")
    );
    let test = open.prepare("/test", test_draws()).await;
    assert_eq!(outcome(&open.confirm("/test", &test).await).0, "done");
    // One in the window of EB MCP leaves nothing either, and it says why.
    assert!(state.approvals.decide(first, true, now_ms()));
    let waits = waits_again(state, first).await;
    assert!(
        waits.lines[0].value.contains("EB MCP is gestopt"),
        "{:?}",
        waits.lines[0]
    );
    // Nor what needs no yes.
    open.fake.rights(Rights::AUTO);
    let mut other = booking();
    other["omschrijving"] = json!("Tol");
    other["regels"][0]["bedrag"] = json!(3);
    other.as_object_mut().unwrap().remove("bankregel_id");
    let talk = open.fake.talk().await;
    let said = talk.call("mutatie_toevoegen", other.clone()).await;
    assert!(
        said.error && said.text.contains("EB MCP is gestopt"),
        "{}",
        said.text
    );
    assert!(open.fake.sent().is_empty(), "{:?}", open.fake.sent());
    // It outlives the program.
    let again = open.fake.killed_and_started().await;
    again.state.open_yeses(&again.dir, None);
    assert_eq!(again.state.stop_mark(), None);

    // A yes ends it, and what was agreed to before it stays worth nothing.
    let resume = open.prepare("/resume", test_draws()).await;
    assert_eq!(resume["about"], json!({"stopped_at": at}));
    assert_eq!(outcome(&open.confirm("/resume", &resume).await).0, "done");
    assert_eq!(open.get("/status").await["yes"]["stopped"], false);
    assert_eq!(
        open.confirm("/proposals", &statement).await.refused(),
        is(409, "no_approval")
    );
    let none = open
        .give("/resume/prepare", &test_draws().to_string())
        .await;
    assert_eq!(none.refused(), is(409, "not_stopped"));
    let said = talk.call("mutatie_toevoegen", other).await;
    assert!(!said.error, "{}", said.text);
    assert_eq!(
        outcome(&open.confirm("/proposals", &open.ask(&[second]).await).await).0,
        "done"
    );
    assert_eq!(open.fake.sent().len(), 2);
}

/// A stop that comes and goes while a yes is on its way: that yes is over. So is the second mail of two when the first has gone.
#[tokio::test]
async fn a_stop_ends_what_is_on_its_way() {
    for with_gideon in [true, false] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let (first, _) = two(&fake).await;
        let open = on(fake).await;
        let line = json!([[7, "2026-11-06T00:00:00", -2.0, "Parkeergarage", 11]]);
        let statement = open.ask(&[first]).await;
        let slow = json!({"__wait": true, "then": bank_lines(line)});
        open.fake.answer("GET import/gridtable", slow);
        let reads = || {
            let asked = open.fake.asked.lock().unwrap();
            asked.iter().filter(|a| a.contains("import/")).count()
        };
        let before = reads();
        let body = given(&statement, "good");
        let yes = async {
            if with_gideon {
                let said = open.give("/proposals/confirm", &body).await.json();
                assert_eq!(said["parts"][0]["why"], "stopped");
            } else {
                assert!(open.fake.state.approvals.decide(first, true, now_ms()));
            }
        };
        let stop = async {
            for _ in 0..500 {
                if reads() > before {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            open.call("POST", "/stop").await.json();
            crate::admin::resume(&open.fake.dir).unwrap();
            assert_eq!(open.get("/status").await["yes"]["stopped"], false);
            open.fake.go_on.add_permits(1);
        };
        tokio::join!(yes, stop);
        let waits = waits_again(&open.fake.state, first).await;
        assert!(
            waits.lines[0].value.contains("gestopt"),
            "{:?}",
            waits.lines[0]
        );
        assert!(open.fake.sent().is_empty());
    }

    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    let open = on(fake).await;
    let state = Arc::downgrade(&open.fake.state);
    *open.fake.state.after_turn.lock().unwrap() = Some(Box::new(move || {
        let state = state.upgrade().unwrap();
        let _ = state.yeses().unwrap().stop();
    }));
    assert!(open.fake.state.approvals.decide(id, true, now_ms()));
    let ended = open.fake.ended(id).await;
    let mails = open
        .fake
        .sent()
        .iter()
        .filter(|(key, _)| key.contains("mail"))
        .count();
    assert_eq!(mails, 1, "{ended:?}");
}

/// Two invoices are mailed on one yes, and this happens after the first mail went. What came of the yes, and the server.
async fn after_the_first_mail(
    then: impl Fn(&AppState, &Answers, &std::path::Path) + Send + Sync + 'static,
) -> (Value, Open, u64) {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    let open = on(fake).await;
    let statement = open.ask(&[id]).await;
    let state = Arc::downgrade(&open.fake.state);
    let (answers, dir) = (open.fake.answers.clone(), open.fake.dir.clone());
    let once = std::sync::atomic::AtomicBool::new(false);
    *open.fake.state.after_turn.lock().unwrap() = Some(Box::new(move || {
        if !once.swap(true, Ordering::SeqCst) {
            then(&state.upgrade().unwrap(), &answers, &dir);
        }
    }));
    let said = open.confirm("/proposals", &statement).await.json();
    *open.fake.state.after_turn.lock().unwrap() = None;
    let mails = open
        .fake
        .sent()
        .iter()
        .filter(|(key, _)| key.contains("mail"))
        .count();
    assert_eq!(mails, 1, "the first went, and no other");
    (said, open, id)
}

/// A stop ends the whole of a series, also when it was lifted before the next of it. And what went is not said to be nothing.
#[tokio::test]
async fn a_stop_that_was_lifted_ends_a_series_all_the_same() {
    let (said, open, id) = after_the_first_mail(|state, _, dir| {
        state.yeses().unwrap().stop().unwrap();
        crate::admin::resume(dir).unwrap();
    })
    .await;
    assert_eq!(said["outcome"], "not_known");
    let record = open.fake.state.approvals.get(id).unwrap().record;
    let why = record.error.unwrap();
    assert!(
        why.contains("is niet verstuurd: EB MCP is gestopt") && !why.contains("mogelijk verstuurd"),
        "{why}"
    );
}

/// One mail went and the next invoice is another by then. The owner is not told that surely nothing happened, also not after a restart.
#[tokio::test]
async fn a_series_of_which_a_part_went_is_not_nothing() {
    let (said, open, id) = after_the_first_mail(|_, answers, _| {
        for one in ["GET factuur/12", "GET factuur/13"] {
            let mut answers = answers.lock().unwrap();
            answers.insert(one.into(), json!({"__status": 500}));
        }
    })
    .await;
    let part = json!({"id": id.to_string(), "outcome": "not_known", "why": null});
    assert_eq!(
        (&said["outcome"], &said["parts"][0]),
        (&json!("not_known"), &part)
    );
    let again = open.fake.killed_and_started().await;
    let ended = crate::owner::tries::how_it_stands(&again.state.approvals, id);
    assert_eq!(ended, crate::yes::Ended::NOT_KNOWN);
}

/// e-Boekhouden answered in words that it did not send. That is known, and nothing went. Unless it says that it did to somebody.
#[tokio::test]
async fn a_clear_no_of_e_boekhouden_is_not_unknown() {
    for (sent, outcome, why) in [
        (0, "not_done", json!("failed")),
        (1, "not_known", Value::Null),
    ] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let (_, second) = two(&fake).await;
        fake.answer(
            "POST factuur/mail",
            json!({"sendCount": sent, "errorCount": 1, "errorMessage": "Dit adres bestaat niet"}),
        );
        let open = on(fake).await;
        let statement = open.ask(&[second]).await;
        let said = open.confirm("/proposals", &statement).await.json();
        let part = json!({"id": second.to_string(), "outcome": outcome, "why": why});
        assert_eq!(said["parts"][0], part);
        assert_eq!(open.fake.sent().len(), 1);
    }
}

/// The same in a series: the words do not say of a mail that may have gone that it did not.
#[tokio::test]
async fn a_mail_that_went_to_some_is_not_said_not_to_have_gone() {
    for (count, words) in [(0, "is niet verstuurd"), (1, "mogelijk verstuurd")] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        two_invoices(&fake);
        fake.answer(
            "POST factuur/mail",
            json!({"SendCount": count, "errorCount": 1, "errorMessage": "Dit adres bestaat niet"}),
        );
        let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
        let open = on(fake).await;
        let statement = open.ask(&[id]).await;
        let said = open.confirm("/proposals", &statement).await.json();
        let outcome = if count == 0 { "not_done" } else { "not_known" };
        assert_eq!(said["parts"][0]["outcome"], outcome);
        let record = open.fake.state.approvals.get(id).unwrap().record;
        let (status, error) = (record.status, record.error.or(record.note).unwrap());
        // In the history too, so a mail of the same invoice says so before it is asked.
        let unknown = matches!(status, Status::Unknown);
        assert_eq!(unknown, count == 1, "{status:?}");
        assert!(error.contains(words), "{error}");
        assert_eq!(open.fake.sent().len(), 1, "and it goes no further");
    }
}

/// Told to stop, or its time over, at the very moment its turn comes. Nothing leaves, and it says which of the two it was.
#[tokio::test]
async fn at_its_turn_it_is_looked_at_once_more() {
    for (stops, why) in [(true, "stopped"), (false, "expired")] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let (first, _) = two(&fake).await;
        let checker = checker(&fake, NO);
        let life = Duration::from_secs(if stops { 60 } else { 2 });
        fake.state
            .open_yeses_for(&fake.dir, Some(checker), Vec::new(), life);
        let open = Open::new(fake).await;
        let statement = open.ask(&[first]).await;
        let state = Arc::downgrade(&open.fake.state);
        *open.fake.state.at_turn.lock().unwrap() = Some(Box::new(move || match stops {
            true => {
                let state = state.upgrade().unwrap();
                state.yeses().unwrap().stop().unwrap();
            }
            false => std::thread::sleep(Duration::from_millis(3100)),
        }));
        let said = open.confirm("/proposals", &statement).await.json();
        *open.fake.state.at_turn.lock().unwrap() = None;
        assert_eq!(said["parts"][0]["why"], why, "{said}");
        assert_eq!(said["outcome"], "not_done");
        assert!(open.fake.sent().is_empty());
    }
}

/// What came of a yes has to be written down before anything is done on it. When that cannot be, nothing is.
#[tokio::test]
async fn a_yes_that_cannot_be_written_down_does_nothing() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (first, _) = two(&fake).await;
    // A folder in its place: it cannot be opened.
    std::fs::create_dir(fake.dir.join("yeses.json")).unwrap();
    let open = on(fake).await;
    let statement = open.ask(&[first]).await;
    let said = open.confirm("/proposals", &statement).await.json();
    assert_eq!(
        (&said["outcome"], &said["parts"][0]["why"]),
        (&json!("not_done"), &json!("other"))
    );
    assert_eq!(open.proposal(first).await["state"], "waiting");
    let path = open.path();
    let body = json!({"draws": ["books/right/1"], "rights": {"change": "self"}});
    let statement = open.prepare(&path, body).await;
    let said = open.confirm(&path, &statement).await;
    assert_eq!(outcome(&said), (json!("not_done"), json!("other")));
    assert_eq!(open.company().await["rights"]["change"], "asks");
    assert!(open.fake.sent().is_empty());
    // Nor is it said that there were none.
    for list in ["/proposals", "/companies"] {
        assert_eq!(open.get(list).await["last_tries"], Value::Null, "{list}");
    }
}

/// A damaged file is kept beside the new one. As long as a yes in it can be asked after, the list does not say that there was none.
#[tokio::test]
async fn a_damaged_file_of_tries_is_set_aside() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let (first, _) = two(&fake).await;
    std::fs::write(fake.dir.join("yeses.json"), "[{\"ticket\":").unwrap();
    let open = on(fake).await;
    let aside = || {
        let files = std::fs::read_dir(&open.fake.dir).unwrap().flatten();
        let names = files.map(|one| one.file_name().into_string().unwrap());
        names
            .filter(|name| name.contains("damaged"))
            .collect::<Vec<_>>()
    };
    assert_eq!(aside().len(), 1);
    assert_eq!(open.get("/proposals").await["last_tries"], Value::Null);
    let statement = open.ask(&[first]).await;
    let said = open.confirm("/proposals", &statement).await.json();
    assert_eq!(
        said["outcome"], "done",
        "a yes is carried out and written down"
    );
    // The clock did not prove itself yet, so its days do not count.
    assert!(aside()[0].contains("damaged-new-"), "{:?}", aside());
    // Once the clock can be believed its days begin, and it still counts.
    open.fake.state.believe_the_clock();
    assert_eq!(open.get("/proposals").await["last_tries"], Value::Null);
    assert!(!aside()[0].contains("new"), "{:?}", aside());
    // One of more than a week ago says nothing about a yes of now.
    let old = open.fake.dir.join("yeses.json.damaged-1000");
    std::fs::rename(open.fake.dir.join(&aside()[0]), old).unwrap();
    assert_eq!(open.tries().await.len(), 1);
}

/// A stop nobody can read holds, and only the administrator ends it.
#[tokio::test]
async fn a_damaged_stop_is_for_the_administrator() {
    let open = on(Fake::new(Rights::ASK).await).await;
    let file = open.fake.dir.join("stopped.json");
    std::fs::write(&file, "{").unwrap();
    let yes = open.get("/status").await["yes"].clone();
    assert_eq!(
        yes,
        json!({"on": true, "rights": false, "stopped": true, "stopped_at": null, "kept": true, "stops": "always", "resumes": "server"})
    );
    let said = open
        .give("/resume/prepare", &test_draws().to_string())
        .await;
    assert_eq!(said.refused(), is(403, "stopped"));
    assert_eq!(
        open.call("POST", "/stop").await.json()["stopped_at"],
        Value::Null
    );
    assert!(
        crate::admin::resume(&open.fake.dir)
            .unwrap()
            .contains("gaat weer verder")
    );
    assert_eq!(open.get("/status").await["yes"]["stopped"], false);
    assert!(
        crate::admin::resume(&open.fake.dir)
            .unwrap()
            .contains("niet gestopt")
    );
    assert!(LIFE <= Duration::from_secs(300));
}

/// A yes to more in one company: for all of it or for none, by what it says from what to what.
#[tokio::test]
async fn a_yes_to_more_rights() {
    use crate::accounts::Level;
    let open = on(Fake::new(Rights::OFF).await).await;
    let path = open.path();
    let ask = async |rights: Value| {
        let body = json!({"draws": ["books/right/1"], "rights": rights});
        open.give(&format!("{path}/prepare"), &body.to_string())
            .await
    };
    let prepared = async |rights: Value| -> Value {
        let body = ask(rights).await.json();
        serde_json::from_str(
            body["statement"]
                .as_str()
                .unwrap_or_else(|| panic!("{body}")),
        )
        .unwrap()
    };
    // Nothing that goes up, or one that never goes without a yes.
    for none in [
        json!({}),
        json!({"send": "self"}),
        json!({"change": "asks", "heavy": "self"}),
    ] {
        assert_eq!(ask(none).await.refused(), is(400, "bad_request"));
    }
    // By what another program wrote a moment ago, and not by what is in memory here.
    let command = crate::accounts::AccountStore::open(&open.fake.dir).unwrap();
    let id = open.fake.account.id;
    command.set_rights(id, |_| Ok(Rights::ASK)).unwrap();
    let asks = json!({"change": "asks"});
    assert_eq!(ask(asks).await.refused(), is(409, "not_more"));
    let one_is_so = json!({"change": "self", "send": "asks"});
    assert_eq!(ask(one_is_so).await.refused(), is(409, "not_more"));
    let less = json!({"change": "off"});
    assert_eq!(ask(less).await.refused(), is(409, "not_more"));
    command.set_rights(id, |_| Ok(Rights::OFF)).unwrap();
    let statement = prepared(json!({"send": "asks", "change": "self"})).await;
    assert_eq!(statement["action"], "right");
    assert_eq!(statement["about"]["company"]["name"], "Studio Noord");
    assert_eq!(
        statement["about"]["rights"],
        json!([{"kind": "change", "from": "off", "to": "self"}, {"kind": "send", "from": "off", "to": "asks"}])
    );
    same_shape(&statement, &example("yes-right"), "statement");
    let again = prepared(json!({"change": "self", "send": "asks"})).await;
    assert_eq!(
        (&again["about"], &again["mark"]),
        (&statement["about"], &statement["mark"])
    );
    let said = open.confirm(&path, &statement).await;
    assert_eq!(outcome(&said), (json!("done"), Value::Null));
    let rights = json!({"change": "self", "remove": "off", "send": "asks", "heavy": "off"});
    assert_eq!(said.json()["company"]["rights"], rights);
    let kept = crate::accounts::AccountStore::open(&open.fake.dir).unwrap();
    let kept = kept.list().remove(0).rights;
    assert_eq!((kept.change, kept.send), (Level::Auto, Level::Ask));
    // The other statement is of what it was before.
    let late = open.confirm(&path, &again).await;
    assert_eq!(outcome(&late), (json!("not_done"), json!("changed")));
    let tries = open.get("/companies").await["last_tries"].clone();
    assert_eq!(
        (&tries[0]["ticket"], &tries[0]["outcome"]),
        (&statement["ticket"], &json!("done"))
    );
    assert_eq!(tries[1]["why"], "changed");
    assert!(open.tries().await.is_empty(), "those are no bookings");
    // The oldest first, also when they are not of one second.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let later = prepared(json!({"heavy": "asks"})).await;
    open.confirm(&path, &later).await;
    let tries = open.get("/companies").await["last_tries"].clone();
    assert_eq!(tries[0]["ticket"], statement["ticket"]);
    assert_eq!(tries[2]["ticket"], later["ticket"]);
}

/// The owner takes something back, or says once more that they get no more than this: every yes to more that is on its way is over,
/// also when the levels are again what they were.
#[tokio::test]
async fn taking_a_right_back_ends_a_yes_to_more() {
    let open = on(Fake::new(Rights::ASK).await).await;
    let (path, id) = (open.path(), open.fake.account.id);
    let statement = async || {
        let body = json!({"draws": ["books/right/1"], "rights": {"change": "self"}});
        open.prepare(&path, body).await
    };
    // Said once more, over the socket.
    let first = statement().await;
    let same = json!({"change": "asks"}).to_string();
    let said = open
        .send("PATCH", &path, &serde_json::from_str(&same).unwrap())
        .await;
    assert_eq!(said.status, 200);
    assert_eq!(
        outcome(&open.confirm(&path, &first).await),
        (json!("not_done"), json!("changed"))
    );
    // Another right, by the command line, down and up again.
    let second = statement().await;
    let command = crate::accounts::AccountStore::open(&open.fake.dir).unwrap();
    command.set_rights(id, |_| Ok(Rights::OFF)).unwrap();
    command.set_rights(id, |_| Ok(Rights::ASK)).unwrap();
    assert_eq!(
        outcome(&open.confirm(&path, &second).await),
        (json!("not_done"), json!("changed"))
    );
    // By the command line and by a window, the same level said once more.
    let again = statement().await;
    let ask = [(crate::accounts::Kind::Change, crate::accounts::Level::Ask)];
    crate::admin::set_rights(&command, "Studio Noord", &ask).unwrap();
    assert_eq!(
        outcome(&open.confirm(&path, &again).await),
        (json!("not_done"), json!("changed"))
    );
    let again = statement().await;
    let mut before = input(Rights::ASK);
    before.rights.change = crate::accounts::Level::Auto;
    command.update(id, &before, input(Rights::ASK)).unwrap();
    assert_eq!(
        outcome(&open.confirm(&path, &again).await),
        (json!("not_done"), json!("changed"))
    );
    // A stop as well.
    let third = statement().await;
    let state = &open.fake.state;
    state.yeses().unwrap().stop().unwrap();
    crate::admin::resume(&open.fake.dir).unwrap();
    assert_eq!(
        open.confirm(&path, &third).await.refused(),
        is(409, "no_approval")
    );
    assert_eq!(state.accounts.get(id).unwrap().rights, Rights::ASK);
    let good = statement().await;
    assert_eq!(outcome(&open.confirm(&path, &good).await).0, "done");
    // Of one company, and not of another.
    let other = state.accounts.add(input(Rights::ASK)).unwrap().id;
    let of_other = format!("/companies/{other}");
    let body = json!({"draws": ["books/right/1"], "rights": {"change": "self"}});
    let statement = open.prepare(&of_other, body).await;
    assert_eq!(
        open.confirm(&path, &statement).await.refused(),
        is(409, "no_approval")
    );
}

/// What counts as the same as what the owner said yes to is agreed as well: the pairs of the contract come out here as they do there.
#[test]
fn the_same_is_what_the_contract_says() {
    use crate::owner::{booking::BOOKING, right::RIGHT};
    use crate::yes::Says;
    let says = |text: &Value| {
        let mut read: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
        let form = [BOOKING, RIGHT]
            .into_iter()
            .find(|form| read["action"] == form.action && read["form"] == form.form)
            .unwrap();
        Says {
            form,
            about: read["about"].take(),
            mark: read["mark"].as_str().map(str::to_owned),
        }
    };
    let pairs = example("yes-same");
    let pairs = pairs.as_array().unwrap();
    assert!(pairs.len() > 10);
    for pair in pairs {
        let same = says(&pair["one"]) == says(&pair["other"]);
        assert_eq!(json!(same), pair["same"], "{}", pair["what"]);
    }
}
