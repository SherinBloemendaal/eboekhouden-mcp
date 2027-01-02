//! The calls for Gideon, over a socket as the server opens it.

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use super::*;
use crate::owner::{api, door};

/// EB MCP with its socket open, for our own user since the tests have no other one.
pub(super) struct Open {
    pub(super) fake: Fake,
    at: std::path::PathBuf,
    door: door::Door,
    stop: tokio::sync::watch::Sender<bool>,
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
        let _ = std::fs::remove_dir_all(&self.at);
    }
}

pub(super) struct Answer {
    pub(super) status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    pub(super) fn json(&self) -> Value {
        let body: Value = serde_json::from_slice(&self.body).unwrap();
        // Every answer says these three.
        assert_eq!(body["ok"], self.status == 200, "{body}");
        assert_eq!(body["api"], 1);
        assert_eq!(body["server"], env!("CARGO_PKG_VERSION"));
        body
    }

    pub(super) fn refused(&self) -> (u16, String) {
        let body = self.json();
        assert!(!body["message"].as_str().unwrap().is_empty());
        (self.status, body["code"].as_str().unwrap().to_owned())
    }
}

pub(super) fn is(status: u16, code: &str) -> (u16, String) {
    (status, code.to_owned())
}

impl Open {
    pub(super) async fn new(fake: Fake) -> Self {
        let (at, door) = door::tests::a_door();
        door::on(&fake.dir, &door).unwrap();
        let (stop, stops) = tokio::sync::watch::channel(false);
        let state = fake.state.clone();
        let calls: door::Calls = Arc::new(move |secret| api::calls(state.clone(), secret));
        tokio::spawn(door::keep(fake.dir.clone(), calls, stops));
        for _ in 0..500 {
            if door.listens().await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        Self {
            fake,
            at,
            door,
            stop,
        }
    }

    pub(super) fn socket(&self) -> std::path::PathBuf {
        self.door.socket()
    }

    pub(super) fn secret_file(&self) -> std::path::PathBuf {
        self.door.secret_file()
    }

    fn secret(&self) -> String {
        std::fs::read_to_string(self.door.secret_file()).unwrap()
    }

    async fn raw(&self, request: String) -> Answer {
        let mut stream = UnixStream::connect(self.door.socket()).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).await.unwrap();
        let ends = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8(answer[..ends].to_vec()).unwrap();
        Answer {
            status: head.split(' ').nth(1).unwrap().parse().unwrap(),
            head: head.to_lowercase(),
            body: answer[ends + 4..].to_vec(),
        }
    }

    pub(super) async fn call(&self, method: &str, path: &str) -> Answer {
        let secret = self.secret();
        self.raw(format!("{method} /api/v1{path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {secret}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")).await
    }

    pub(super) async fn get(&self, path: &str) -> Value {
        let answer = self.call("GET", path).await;
        let body = answer.json();
        assert_eq!(answer.status, 200, "{path}: {body}");
        body
    }

    pub(super) async fn proposal(&self, id: u64) -> Value {
        self.get(&format!("/proposals/{id}")).await["proposal"].clone()
    }
}

/// An example of the contract, that Gideon is held to as well (`contract/books` there).
pub(super) fn example(name: &str) -> Value {
    let file = format!(
        "{}/src/owner/contract/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// Ours has the very names of theirs, each of the same sort. What is null on one side says nothing of its sort.
pub(super) fn same_shape(ours: &Value, theirs: &Value, at: &str) {
    match (ours, theirs) {
        (Value::Null, _) | (_, Value::Null) => {}
        (Value::Object(a), Value::Object(b)) => {
            let names =
                |map: &serde_json::Map<String, Value>| map.keys().cloned().collect::<Vec<_>>();
            let mut a = a.clone();
            // Agreed with Gideon, whose examples of a proposal do not have it yet.
            if at.ends_with(".company") && !b.contains_key("administration") {
                a.remove("administration");
            }
            assert_eq!(names(&a), names(b), "{at}");
            for (name, value) in &a {
                same_shape(value, &b[name], &format!("{at}.{name}"));
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for one in a {
                if let Some(theirs) = b.first() {
                    same_shape(one, theirs, &format!("{at}[]"));
                }
            }
        }
        _ => assert_eq!(
            std::mem::discriminant(ours),
            std::mem::discriminant(theirs),
            "{at}: {ours} {theirs}"
        ),
    }
}

#[tokio::test]
async fn who_has_not_the_secret_hears_nothing() {
    let open = Open::new(Fake::new(Rights::ASK).await).await;
    let with = |head: &str| {
        format!("GET /api/v1/none HTTP/1.1\r\nHost: x\r\n{head}Connection: close\r\n\r\n")
    };
    let secret = open.secret();
    for head in [
        String::new(),
        format!("Authorization: Bearer {TOKEN}\r\n"),
        format!("Authorization: Bearer {}\r\n", &secret[1..]),
        format!("Authorization: {secret}\r\n"),
    ] {
        let said = open.raw(with(&head)).await;
        assert_eq!(said.refused(), is(401, "unauthorized"));
    }
    let good = format!("Authorization: Bearer {secret}\r\n");
    assert_eq!(open.raw(with(&good)).await.refused(), is(404, "no_call"));
    let page = format!("{good}Origin: https://example.org\r\n");
    assert_eq!(open.raw(with(&page)).await.refused(), is(403, "forbidden"));
    // A new secret counts at once, and the old one no more.
    open.door.renew().unwrap();
    let old = open.raw(with(&good)).await;
    assert_eq!(old.refused(), is(401, "unauthorized"));
    assert_eq!(open.get("/status").await["waiting"], 0);
    std::fs::remove_file(open.door.secret_file()).unwrap();
    let none = open.raw(with("Authorization: Bearer \r\n")).await;
    assert_eq!(none.refused(), is(401, "unauthorized"));
}

/// Nothing of this is on the port of `/mcp`, whatever token a call carries.
#[tokio::test]
async fn the_port_has_none_of_these_calls() {
    let open = Open::new(Fake::new(Rights::ASK).await.serve(true).await).await;
    let base = open.fake.url.trim_end_matches(crate::mcp::PATH).to_owned();
    for token in [TOKEN.to_owned(), open.secret()] {
        for path in ["/api/v1/status", "/api/v1/proposals"] {
            let asked = open.fake.http.get(format!("{base}{path}"));
            let said = asked.bearer_auth(&token).send().await.unwrap();
            assert_ne!(said.status(), 200, "{path}");
            assert!(!said.text().await.unwrap().contains("\"api\""));
        }
    }
}

#[tokio::test]
async fn the_state_says_how_a_yes_can_be_given() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.talk().await.call("mutatie_toevoegen", booking()).await;
    let open = Open::new(fake).await;
    let status = open.get("/status").await;
    assert_eq!(status["waiting"], 1);
    assert_eq!(status["ways"], json!([]));
    open.fake.state.set_client_approval(ClientApproval::Changes);
    open.fake.state.set_chat_approval(true);
    assert_eq!(open.get("/status").await["ways"], json!(["client", "chat"]));
}

/// Each sort of proposal in the shape of the contract, with what it is about.
#[tokio::test]
async fn proposals_have_the_shapes_of_the_contract() {
    let fake = super::facts::with_btw(Rights::ASK).await;
    fake.answer(
        "GET import/gridtable",
        bank_lines(json!([[
            780,
            "2026-12-21T00:00:00",
            -1784.29,
            "DE EIK 4417 4390",
            11
        ]])),
    );
    let talk = fake.talk().await;
    let invoice = super::facts::wood();
    let payment = json!({
        "soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010", "bankregel_id": 780,
        "betalingen": [{"relatie_id": 812, "factuur": "HE-26-4417", "bedrag": 1284.29}, {"relatie_id": 900, "factuur": "HE-26-4390", "bedrag": 500}]
    });
    let words = json!({"id": 3, "telefoon": "050-1234567"});
    let mut ids = Vec::new();
    for (tool, call) in [
        ("mutatie_toevoegen", invoice),
        ("mutatie_toevoegen", payment),
        ("factuur_mailen", mail()),
        ("relatie_wijzigen", words),
    ] {
        let said = talk.call(tool, call).await;
        assert!(!said.error, "{tool}: {}", said.text);
        ids.push(said.id());
    }
    let open = Open::new(fake).await;
    let all = open.get("/proposals").await["proposals"].clone();
    let all = all.as_array().unwrap();
    let numbers: Vec<&str> = all.iter().map(|one| one["id"].as_str().unwrap()).collect();
    let expected: Vec<String> = ids.iter().map(u64::to_string).collect();
    assert_eq!(numbers, expected, "the oldest first");
    for (one, name) in all.iter().zip([
        "proposal-booking",
        "proposal-payment",
        "proposal-mail",
        "proposal-words",
    ]) {
        same_shape(one, &example(name), name);
        assert_eq!(one["state"], "waiting");
        assert!(!one["words"].as_array().unwrap().is_empty());
        // One by itself is the very same.
        let id = one["id"].as_str().unwrap().parse().unwrap();
        assert_eq!(&open.proposal(id).await, one);
    }
    let (invoice, payment, mail, words) = (&all[0], &all[1], &all[2], &all[3]);
    // What the example says of this very invoice.
    let theirs = example("proposal-booking");
    for name in ["about", "what", "total", "right", "for_good", "booking"] {
        assert_eq!(invoice[name], theirs[name], "{name}");
    }
    assert_eq!(payment["booking"]["bank"]["id"], "780");
    assert_eq!(payment["booking"]["relation"], Value::Null);
    assert_eq!(
        payment["booking"]["payments"][1]["relation"],
        json!({"id": "900", "name": "Bakkerij Jansen"})
    );
    assert_eq!(
        (&mail["right"], &mail["for_good"]),
        (&json!("send"), &json!(true))
    );
    assert_eq!(mail["what"], "Factuur «F00012» mailen");
    assert_eq!(
        mail["warnings"],
        json!([]),
        "that it is sent for good is no warning"
    );
    // Whose it is, and what changes of it.
    assert_eq!(words["about"], "Houthandel De Eik");
    assert_eq!(words["what"], "Nieuw telefoonnummer");
    let theirs = example("proposal-words");
    assert_eq!(theirs["about"], "Steigerverhuur Hoog en Droog");
    assert_eq!(theirs["what"], "Nieuw IBAN", "the same there");
    // And so it is in the history.
    open.call("DELETE", &Open::no(words)).await.json();
    let ended = open.get("/history").await["items"][0].clone();
    assert_eq!(
        (&ended["about"], &ended["what"]),
        (&words["about"], &words["what"])
    );
    assert_eq!(open.fake.sent().len(), 0);
}

/// The example of a payment is one for two relaties with one name. What it says of that is what this program says of the very same.
#[tokio::test]
async fn the_example_of_a_payment_is_what_it_would_say() {
    let theirs = example("proposal-payment");
    let fake = super::facts::with_btw(Rights::ASK).await;
    let paid = theirs["booking"]["payments"].as_array().unwrap();
    let cents = |one: &Value| one["amount"].as_str().unwrap().parse::<f64>().unwrap() / 100.0;
    let number = |one: &Value| {
        one["relation"]["id"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    for one in paid {
        let id = number(one);
        fake.answer(
            &format!("GET relatie/{id}"),
            json!({"id": id, "bedrijf": one["relation"]["name"]}),
        );
    }
    let payments: Vec<Value> = paid
        .iter()
        .map(|one| json!({"relatie_id": number(one), "factuur": one["invoice"], "bedrag": cents(one)}))
        .collect();
    let call = json!({"soort": "factuurbetaling_verstuurd", "datum": "2026-12-22", "rekening": "1010", "betalingen": payments});
    let id = fake.talk().await.call("mutatie_toevoegen", call).await.id();
    let ours = Open::new(fake).await.proposal(id).await;
    for name in ["about", "what", "total"] {
        assert_eq!(ours[name], theirs[name], "{name}");
    }
    assert_eq!(ours["booking"]["payments"], theirs["booking"]["payments"]);
}

/// What the queue and the tool warn of, each by its kind, and in the words as well.
#[tokio::test]
async fn a_warning_says_what_it_warns_of() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    let mut again = booking();
    again["omschrijving"] = json!("Parkeren, nog eens");
    again["regels"][0]["bedrag"] = json!(3);
    let second = talk.call("mutatie_toevoegen", again).await.id();
    let open = Open::new(fake).await;
    let kinds = |one: &Value| -> Vec<String> {
        let warnings = one["warnings"].as_array().unwrap();
        let words = one["words"].as_array().unwrap();
        for warning in warnings {
            let said = |word: &Value| word["value"] == warning["text"];
            assert!(words.iter().any(said), "{warning} is not in the words");
        }
        let kind = |one: &Value| one["kind"].as_str().unwrap().to_owned();
        warnings.iter().map(kind).collect()
    };
    let one = open.proposal(second).await;
    assert_eq!(kinds(&one), ["second", "other"], "{one}");
    same_shape(&one, &example("proposal-bank-line"), "warnings");
    assert!(open.fake.state.approvals.decide(first, true, now_ms()));
    open.fake.ended(first).await;
    assert_eq!(
        kinds(&open.proposal(second).await),
        ["already_done", "other"]
    );
}

/// A look, what it finds, and what it cannot say. It is never a yes.
#[tokio::test]
async fn a_look_gives_it_as_it_is_now() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let mailed = talk.call("factuur_mailen", mail()).await.id();
    let open = Open::new(fake).await;
    let look = async |id: u64| open.call("POST", &format!("/proposals/{id}/look")).await;
    let same = look(id).await.json();
    assert_eq!(same["proposal"], open.proposal(id).await);
    assert_eq!(same["proposal"]["stopped"], Value::Null);

    // The bank line is gone, and one mutation fits it.
    let fake = &open.fake;
    fake.answer("GET import/gridtable", bank_lines(json!([])));
    fake.answer(
        "GET mutatie/gridtable",
        day(json!([[1, 1187, "2026-11-06T00:00:00", 2.0, 4]])),
    );
    let booked = look(id).await.json()["proposal"].clone();
    same_shape(&booked, &example("proposal-already-booked"), "booked");
    let stopped = &booked["stopped"];
    assert_eq!(
        (&stopped["why"], &stopped["shows"], &stopped["after_yes"]),
        (&json!("already_booked"), &json!("before"), &json!(false))
    );
    assert_eq!(stopped["mutation"]["number"], 1187);
    assert_eq!(booked["version"], 2);
    // Nothing fits it.
    fake.answer("GET mutatie/gridtable", day(json!([])));
    let gone = look(id).await.json()["proposal"].clone();
    same_shape(&gone, &example("proposal-gone"), "gone");
    assert_eq!(gone["stopped"]["why"], "gone");

    // An invoice that became another one.
    fake.answer(
        "GET factuur/12",
        json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 1108.9}),
    );
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 90.5}]),
    );
    let changed = look(mailed).await.json()["proposal"].clone();
    same_shape(&changed, &example("proposal-changed"), "changed");
    let stopped = &changed["stopped"];
    assert_eq!(
        (&stopped["why"], &stopped["shows"]),
        (&json!("changed"), &json!("now"))
    );
    let differs = stopped["differs"].as_array().unwrap();
    let total = |one: &&Value| one["field"] == "total" && one["amounts"] == true;
    let total = differs.iter().find(total).unwrap();
    assert_eq!(
        (&total["was"], &total["now"]),
        (&json!("12100"), &json!("110890"))
    );
    assert!(differs.iter().any(|one| one["field"] == "line"));

    // No look, and why.
    fake.answer("GET factuur/12", json!({"__status": 500}));
    let said = look(mailed).await;
    assert_eq!(said.refused(), is(409, "not_looked"));
    assert_eq!(said.json()["reason"], "no_answer");
    assert_eq!(said.json()["proposal"]["warnings"][0]["kind"], "not_looked");
    fake.answer("GET factuur/12", json!({"__status": 401}));
    assert_eq!(look(mailed).await.json()["reason"], "signed_out");
    assert_eq!(look(999).await.refused(), is(404, "no_proposal"));
    assert!(fake.state.approvals.decide(mailed, false, now_ms()));
    let ended = look(mailed).await;
    assert_eq!(ended.refused(), is(409, "ended"));
    assert_eq!(ended.json()["proposal"]["state"], "refused");
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
}

/// The bytes that would go out, to who names what he saw, and as no kind of file.
#[tokio::test]
async fn the_paper_is_the_one_that_would_go_along() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let bytes = b"%PDF-1.4 bon van de parkeergarage";
    let mut call = booking();
    call["bijlage_base64"] = json!(base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        bytes
    ));
    call["bijlage_naam"] = json!("bon.pdf");
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", call).await.id();
    let without = talk.call("factuur_mailen", mail()).await.id();
    let open = Open::new(fake).await;
    let one = open.proposal(id).await;
    same_shape(&one, &example("proposal-booking"), "with paper");
    let paper = &one["paper"];
    assert_eq!(
        (&paper["name"], &paper["bytes"]),
        (&json!("bon.pdf"), &json!(bytes.len()))
    );
    assert_eq!(paper["content_type"], "application/pdf");
    assert_eq!(paper["sha256"], crate::proposals::sha256(bytes));

    let ask = |id: u64, version: &str, shown: &Value| {
        format!(
            "/proposals/{id}/paper?version={version}&shown={}",
            shown.as_str().unwrap()
        )
    };
    let got = open.call("GET", &ask(id, "1", &one["shown"])).await;
    assert_eq!((got.status, &got.body[..]), (200, &bytes[..]));
    assert!(got.head.contains("content-type: application/octet-stream"));
    let none = open.proposal(without).await;
    assert_eq!(none["paper"], Value::Null);
    for (path, says) in [
        (ask(id, "2", &one["shown"]), is(409, "changed")),
        (ask(id, "1", &json!("0")), is(409, "changed")),
        (ask(999, "1", &json!("0")), is(404, "no_proposal")),
        (ask(without, "1", &none["shown"]), is(400, "bad_request")),
        (format!("/proposals/{id}/paper"), is(400, "bad_request")),
        (
            format!("/proposals/{id}/paper?version=1"),
            is(400, "bad_request"),
        ),
        (format!("/proposals/0{id}"), is(404, "no_proposal")),
        (format!("/proposals/{id}?look=1"), is(400, "bad_request")),
        (
            "/proposals?limit=1&limit=2".to_owned(),
            is(400, "bad_request"),
        ),
        ("/proposals/%ff".to_owned(), is(404, "no_proposal")),
    ] {
        assert_eq!(open.call("GET", &path).await.refused(), says, "{path}");
    }
    let wrong = open.call("PUT", "/proposals").await;
    assert_eq!(wrong.refused(), is(405, "bad_request"));
    assert!(open.fake.state.approvals.decide(id, false, now_ms()));
    let ended = open.call("GET", &ask(id, "1", &one["shown"])).await;
    assert_eq!(ended.refused(), is(409, "ended"));
}

/// Gideon asks for what waits every 15 seconds. That is from memory, also with nobody signed in.
#[tokio::test]
async fn what_waits_is_given_without_asking_e_boekhouden() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.talk().await.call("mutatie_toevoegen", booking()).await;
    let open = Open::new(fake).await;
    let before = open.fake.asked.lock().unwrap().len();
    for _ in 0..3 {
        open.get("/proposals").await;
        open.get("/status").await;
    }
    assert_eq!(open.fake.asked.lock().unwrap().len(), before);
}

impl Open {
    /// A call with a body.
    pub(super) async fn give(&self, path: &str, body: &str) -> Answer {
        let (secret, length) = (self.secret(), body.len());
        self.raw(format!("POST /api/v1{path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {secret}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")).await
    }

    pub(super) fn no(one: &Value) -> String {
        let (id, version, shown) = (&one["id"], &one["version"], &one["shown"]);
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        format!(
            "/proposals/{}?version={version}&shown={}",
            text(id),
            text(shown)
        )
    }
}

/// A no and a sending back, each to what was shown, with the proposal as it is after it.
#[tokio::test]
async fn an_answer_from_gideon() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    let second = talk.call("factuur_mailen", mail()).await.id();
    let open = Open::new(fake).await;
    let mut events = open.fake.state.events.subscribe();
    let (one, other) = (open.proposal(first).await, open.proposal(second).await);

    let mut stale = one.clone();
    stale["version"] = json!(2);
    let said = open.call("DELETE", &Open::no(&stale)).await;
    assert_eq!(said.refused(), is(409, "changed"));
    assert_eq!(said.json()["proposal"], one, "as it is now");
    let said = open.call("DELETE", &format!("/proposals/{first}")).await;
    assert_eq!(
        said.refused(),
        is(400, "bad_request"),
        "it has to say what it saw"
    );
    assert_eq!(open.fake.state.approvals.count(), 2);
    let refused = open.call("DELETE", &Open::no(&one)).await.json()["proposal"].clone();
    assert_eq!(refused["state"], "refused");
    assert!(events.try_recv().is_ok(), "who shows the queue hears it");
    let again = open.call("DELETE", &Open::no(&one)).await;
    assert_eq!(again.refused(), is(409, "ended"));

    let path = format!("/proposals/{second}/return");
    let back =
        |remark: &str| json!({"version": 1, "shown": other["shown"], "remark": remark}).to_string();
    let long = "x".repeat(2001);
    let large = "x".repeat(300 * 1024);
    for (body, says) in [
        (back("  "), is(400, "bad_request")),
        (back(&long), is(400, "bad_request")),
        ("{}".to_owned(), is(400, "bad_request")),
        (
            json!([1, other["shown"], "a"]).to_string(),
            is(400, "bad_request"),
        ),
        (
            json!({"version": 1, "shown": other["shown"], "remark": "a", "yes": true}).to_string(),
            is(400, "bad_request"),
        ),
        (back(&large), is(413, "too_large")),
        (
            json!({"version": 1, "shown": one["shown"], "remark": "a"}).to_string(),
            is(409, "changed"),
        ),
    ] {
        assert_eq!(open.give(&path, &body).await.refused(), says);
    }
    let returned = open.give(&path, &back("Dit hoort bij Bouw")).await.json();
    assert_eq!(returned["proposal"]["state"], "returned");
    let heard = open.fake.talk().await;
    let heard = heard
        .call("akkoord_status", json!({"voorstel_id": second}))
        .await;
    assert!(
        heard.text.contains("in Gideon teruggestuurd") && heard.text.contains("Dit hoort bij Bouw"),
        "{}",
        heard.text
    );
    assert!(open.fake.sent().is_empty());
}

/// After a yes a no still counts while EB MCP looks, and not any more once it leaves.
#[tokio::test]
async fn a_no_after_a_yes_over_the_socket() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let line = || {
        bank_lines(json!([[
            7,
            "2026-11-06T00:00:00",
            -2.0,
            "Parkeergarage",
            11
        ]]))
    };
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let open = Open::new(fake).await;
    let fake = &open.fake;
    let one = open.proposal(id).await;
    fake.answer("POST mutatie", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(id, true, now_ms()));
    for _ in 0..500 {
        if !fake.sent().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(open.proposal(id).await["state"], "running");
    let late = open.call("DELETE", &Open::no(&one)).await;
    assert_eq!(late.refused(), is(409, "running"));
    assert_eq!(late.json()["proposal"]["state"], "running");
    fake.go_on.add_permits(1);
    assert_eq!(fake.ended(id).await.status, Status::Done);

    let mut other = booking();
    other["omschrijving"] = json!("Tol");
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", other)
        .await
        .id();
    let one = open.proposal(id).await;
    let reads = || {
        fake.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|a| a.contains("import/"))
            .count()
    };
    let before = reads();
    fake.answer(
        "GET import/gridtable",
        json!({"__wait": true, "then": line()}),
    );
    let version = one["version"].as_u64().unwrap();
    let yes = fake.state.approvals.approve_shown(id, version, now_ms());
    assert_eq!(yes, Ok(()));
    for _ in 0..500 {
        if reads() > before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let refused = open.call("DELETE", &Open::no(&one)).await.json();
    assert_eq!(refused["proposal"]["state"], "refused");
    fake.go_on.add_permits(1);
    fake.answer("GET import/gridtable", line());
    let next = fake.talk().await.call("factuur_mailen", mail()).await.id();
    fake.state.approvals.look(next).unwrap().await.unwrap();
    assert_eq!(fake.sent().len(), 1, "only the first: {:?}", fake.sent());
}

/// One nobody knows the outcome of stays that, and says when the owner looked.
#[tokio::test]
async fn the_owner_looked_what_became_of_it() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    let waits = talk.call("factuur_mailen", mail()).await.id();
    let open = Open::new(fake).await;
    open.fake.answer("POST mutatie", json!({"__cut": true}));
    assert!(open.fake.state.approvals.decide(id, true, now_ms()));
    assert_eq!(open.fake.ended(id).await.status, Status::Unknown);
    let settle = async |id: u64| open.call("POST", &format!("/proposals/{id}/settle")).await;
    assert_eq!(settle(waits).await.refused(), is(409, "running"));
    assert_eq!(settle(999).await.refused(), is(404, "no_proposal"));
    let line = open.get("/history").await["items"][0].clone();
    assert_eq!(
        (&line["outcome"], &line["settled_at"]),
        (&json!("unknown"), &Value::Null)
    );
    assert!(line["said"].as_str().unwrap().contains("e-Boekhouden"));
    // It stands beside what waits, whole, and says as much as that line.
    let all = open.get("/proposals").await;
    let ids = |all: &Value, list: &str| -> Vec<Value> {
        let all = all[list].as_array().unwrap().iter();
        all.map(|one| one["id"].clone()).collect()
    };
    assert_eq!(ids(&all, "proposals"), [json!(waits.to_string())]);
    assert_eq!(ids(&all, "unsettled"), [json!(id.to_string())]);
    let one = open.proposal(id).await;
    assert_eq!(all["unsettled"][0], one);
    same_shape(&one, &example("proposal-unknown"), "unknown");
    assert_eq!(one["said"], example("proposal-unknown")["said"]);
    // In words for the owner: which tool an agent has to call says nothing to him.
    let said = one["said"].as_str().unwrap();
    assert!(
        said.contains("onbekend (Geen verbinding met e-Boekhouden)."),
        "{said}"
    );
    assert!(
        said.contains("Kijk eerst in e-Boekhouden bij de mutaties"),
        "{said}"
    );
    assert!(
        !said.contains("aanroep") && !said.contains("met mutaties"),
        "{said}"
    );
    for field in ["said", "ended_at", "settled_at", "mutation", "by", "place"] {
        assert_eq!(one[field], line[field], "{field}");
        assert_eq!(all["proposals"][0][field], Value::Null, "{field}");
    }
    assert!(one["ended_at"].is_string() && !one["words"].as_array().unwrap().is_empty());
    for _ in 0..2 {
        assert_eq!(settle(id).await.json()["proposal"]["state"], "unknown");
    }
    let line = open.get("/history").await["items"][0].clone();
    assert_eq!(line["outcome"], "unknown");
    assert!(line["settled_at"].is_string());
    // He looked, so it asks for nothing more. What it is did not change by that.
    let all = open.get("/proposals").await;
    assert_eq!(all["unsettled"], json!([]));
    assert_eq!(ids(&all, "proposals"), [json!(waits.to_string())]);
    let settled = open.proposal(id).await;
    assert_eq!(settled["settled_at"], line["settled_at"]);
    assert_eq!(settled["shown"], one["shown"]);
}

/// Who answered, how that came in, when, what was written with it, and what it was booked as: whoever opens one that ended reads it there.
#[tokio::test]
async fn one_that_ended_says_who_answered_and_what_came_of_it() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let mut ids = Vec::new();
    for nr in 0..4 {
        // Each another payment in cash, and none of them is the one of the bank line below.
        let mut one = booking();
        one.as_object_mut().unwrap().remove("bankregel_id");
        one["regels"][0]["bedrag"] = json!(10 + nr);
        ids.push(talk.call("mutatie_toevoegen", one).await.id());
    }
    let booked = talk.call("mutatie_toevoegen", booking()).await.id();
    let open = Open::new(fake).await;
    let how = |one: &Value| {
        let answered = one["answered_at"].is_string();
        let of = ["mutation", "by", "place", "remark"].map(|name| one[name].clone());
        (of, answered)
    };
    let none = [Value::Null, Value::Null, Value::Null, Value::Null];
    let waits = open.proposal(booked).await;
    assert_eq!(how(&waits), (none.clone(), false));

    let [refused, returned, withdrawn, lapsed] = ids[..] else {
        panic!("{ids:?}")
    };
    open.call("DELETE", &Open::no(&open.proposal(refused).await))
        .await;
    let one = open.proposal(refused).await;
    let no = [Value::Null, json!("owner"), json!("gideon"), Value::Null];
    assert_eq!(how(&one), (no, true));
    same_shape(&one, &example("proposal-refused"), "refused");

    let seen = open.proposal(returned).await;
    let wrote = "De vrachtkosten horen op 4600 Transport.\nDe rest klopt.";
    let back = json!({"version": seen["version"], "shown": seen["shown"], "remark": wrote});
    let path = format!("/proposals/{returned}/return");
    assert_eq!(open.give(&path, &back.to_string()).await.status, 200);
    let one = open.proposal(returned).await;
    let went = [Value::Null, json!("owner"), json!("gideon"), json!(wrote)];
    assert_eq!(how(&one), (went, true));
    same_shape(&one, &example("proposal-returned"), "returned");

    // Nobody answered these two, so there is no moment of an answer, however they ended.
    let state = &open.fake.state.approvals;
    assert_eq!(
        state.withdraw(withdrawn, "Niet nodig".into(), now_ms()),
        Ok(())
    );
    let one = open.proposal(withdrawn).await;
    assert_eq!(how(&one).0[1], "agent");
    assert!(!how(&one).1 && one["ended_at"].is_string());
    let over = crate::approvals::Answer::Lapsed("Te lang gewacht.".into());
    assert!(state.end(lapsed, over, now_ms()));
    assert_eq!(how(&open.proposal(lapsed).await), (none, false));

    assert!(state.decide(booked, true, now_ms()));
    assert_eq!(open.fake.ended(booked).await.status, Status::Done);
    let one = open.proposal(booked).await;
    let done = [json!(3908), json!("owner"), json!("window"), Value::Null];
    assert_eq!(how(&one), (done, true));
    same_shape(&one, &example("proposal-done"), "done");
    let history = open.get("/history").await;
    let lines = history["items"].as_array().unwrap();
    assert_eq!(lines.len(), 5);
    for line in lines {
        let id: u64 = line["id"].as_str().unwrap().parse().unwrap();
        let one = open.proposal(id).await;
        for name in ["mutation", "by", "place", "ended_at"] {
            assert_eq!(one[name], line[name], "{id}: {name}");
        }
    }
}

/// However long ago it was, whatever came after it and was cleared, and also when only its number is left.
#[tokio::test]
async fn what_nobody_looked_at_never_drops_out() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let id = super::folder::cut_off(&fake).await;
    let dir = super::disk::copied(&fake.dir);
    let open = Open::new(fake.killed_and_started().await).await;
    let there = async |open: &Open| open.get("/proposals").await["unsettled"].clone();
    let state = &open.fake.state;
    super::kept::days_pass(state, now_ms(), 400);
    state.approvals.clear().unwrap();
    let all = there(&open).await;
    assert_eq!(all[0]["id"], id.to_string());
    assert_eq!(all[0]["about"], "Parkeergarage");
    // The history is damaged after all that time: the folder of proposals still has it.
    state.approvals.save().unwrap();
    state.approvals.tidy(now_ms() + 400 * 24 * 60 * 60 * 1000);
    let later = super::disk::copied(&open.fake.dir);
    std::fs::write(crate::approvals::history_file(&later), "{").unwrap();
    let later = Open::new(open.fake.started_from(later).await).await;
    let all = there(&later).await;
    assert_eq!(all.as_array().unwrap().len(), 1);
    assert_eq!(all[0]["about"], "Parkeergarage");

    for part in ["json", "sent"] {
        let file = crate::proposals::Folder::path(&dir).join(format!("proposal-{id}.{part}"));
        std::fs::write(file, "{").unwrap();
    }
    let again = Open::new(open.fake.started_from(dir).await).await;
    let one = there(&again).await[0].clone();
    assert_eq!(one["id"], id.to_string());
    // Word for word what Gideon draws, but for the number and the moments.
    let mut theirs = example("proposal-unreadable");
    for field in ["id", "shown", "made_at", "ended_at"] {
        theirs[field] = one[field].clone();
    }
    // Not in the examples of Gideon yet (`same_shape`).
    theirs["company"]["administration"] = Value::Null;
    assert_eq!(one, theirs);
    let settle = format!("/proposals/{id}/settle");
    assert_eq!(again.call("POST", &settle).await.status, 200);
    assert_eq!(there(&again).await, json!([]));
}

/// Page after page gives each change once, the latest first, also when many ended in one second.
#[tokio::test]
async fn the_history_page_by_page() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let mut ids = Vec::new();
    for nth in 0..11u64 {
        let mut call = booking();
        call.as_object_mut().unwrap().remove("bankregel_id");
        call["omschrijving"] = json!(format!("Rit stad{nth}x"));
        call["regels"][0]["bedrag"] = json!(nth + 1);
        ids.push(talk.call("mutatie_toevoegen", call).await.id());
    }
    let second = now_ms() / 1000 * 1000;
    // Nine at one moment, one a minute before that, and one that goes on waiting.
    let approvals = &fake.state.approvals;
    assert_eq!(
        approvals.decide_all(&ids[..9], false, second).decided.len(),
        9
    );
    assert!(approvals.decide(ids[9], false, second - 60_000));
    let open = Open::new(fake).await;
    let mut seen = Vec::new();
    let mut path = "/history?limit=4".to_owned();
    loop {
        let page = open.get(&path).await;
        let items = page["items"].as_array().unwrap();
        assert!(items.len() <= 4);
        for one in items {
            same_shape(one, &example("history")["items"][0], "history");
            seen.push(one["id"].as_str().unwrap().parse::<u64>().unwrap());
        }
        let Some(next) = page["next"].as_str() else {
            break;
        };
        path = format!("/history?limit=4&before={next}");
    }
    let mut expected: Vec<u64> = ids[..9].iter().rev().copied().collect();
    expected.push(ids[9]);
    assert_eq!(seen, expected);

    // A place no line has: all that ended in that second or before it. And one before everything: no page after it either.
    let at = crate::owner::shapes::moment(second);
    let of = async |place: String| open.get(&format!("/history?before={place}")).await;
    let all = of(format!("{at}_9007199254740991")).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 10);
    let older = of(format!("{at}_0")).await;
    assert_eq!(older["items"].as_array().unwrap().len(), 1);
    let none = of("2020-01-01T00:00:00Z_9007199254740991".to_owned()).await;
    assert_eq!((&none["items"], &none["next"]), (&json!([]), &Value::Null));

    let found = async |search: &str| {
        let page = open.get(&format!("/history?search={search}")).await;
        page["items"].as_array().unwrap().len()
    };
    assert_eq!(found("rit%20stad3x").await, 1);
    assert_eq!(
        found("RIT%20uitgegeven").await,
        10,
        "each word, wherever it stands"
    );
    assert_eq!(found("rit%20nergens").await, 0);
    for wrong in [
        "limit=0",
        "limit=201",
        "before=gisteren",
        "before=_4",
        "page=2",
    ] {
        let said = open.call("GET", &format!("/history?{wrong}")).await;
        assert_eq!(said.refused(), is(400, "bad_request"), "{wrong}");
    }
}

/// Who decided and where, what came of it, and what is left once its contents are gone.
#[tokio::test]
async fn a_line_of_the_history_says_who_decided() {
    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let talk = fake.talk().await;
    assert!(!talk.call("mutatie_toevoegen", booking()).await.error);
    fake.rights(Rights::ASK);
    let id = talk.call("factuur_mailen", mail()).await.id();
    let open = Open::new(fake).await;
    let fake = &open.fake;
    let one = open.proposal(id).await;
    open.call("DELETE", &Open::no(&one)).await.json();
    let talk = fake.talk().await;
    let id = talk.call("factuur_mailen", mail()).await.id();
    talk.call("akkoord_intrekken", json!({"voorstel_id": id}))
        .await;
    let id = talk.call("factuur_mailen", mail()).await.id();
    let gone = crate::approvals::Answer::Refused(crate::approvals::REFUSED_ACCOUNT_GONE.into());
    assert!(fake.state.approvals.end(id, gone, now_ms()));
    let mut items = open.get("/history").await["items"]
        .as_array()
        .unwrap()
        .clone();
    items.sort_by_key(|one| one["id"].as_str().unwrap().parse::<u64>().unwrap());
    let who = |one: &Value| {
        (
            one["outcome"].clone(),
            one["by"].clone(),
            one["place"].clone(),
        )
    };
    let all: Vec<_> = items.iter().map(who).collect();
    assert_eq!(
        all,
        [
            (json!("done"), json!("nobody"), Value::Null),
            (json!("refused"), json!("owner"), json!("gideon")),
            (json!("withdrawn"), json!("agent"), Value::Null),
            (json!("refused"), Value::Null, Value::Null),
        ]
    );
    assert_eq!(items[0]["mutation"], 3908);
    assert_eq!(
        (&items[1]["mutation"], &items[1]["said"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(items[1]["about"], "Houthandel De Eik");
    assert!(items[3]["said"].is_string(), "nobody said this no, so why");

    let day = 24 * 60 * 60 * 1000;
    fake.state
        .approvals
        .forget_contents(now_ms() + 91 * day, 90);
    let line = open.get("/history?search=mailen").await["items"][0].clone();
    assert_eq!(line["forgotten"], true);
    assert_eq!(
        (
            &line["about"],
            &line["client"],
            &line["what"],
            &line["total"]
        ),
        (
            &json!(""),
            &json!(""),
            &json!("Factuur mailen"),
            &Value::Null
        )
    );
}

/// Calls that only read and got no answer, together by why. What a client did wrong itself is none of these.
#[tokio::test]
async fn calls_that_got_no_answer() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    fake.answer("GET relatie/gridtable", json!({"__status": 500}));
    for _ in 0..2 {
        assert!(talk.call("relaties", json!({})).await.error);
    }
    // Its own mistake, one e-Boekhouden answered, and one that wanted to change something.
    assert!(talk.call("relaties", json!({"limit": 0})).await.error);
    assert!(talk.call("relatie", json!({"id": 555})).await.error);
    fake.answer("GET import/gridtable", json!({"__status": 500}));
    assert!(talk.call("mutatie_toevoegen", booking()).await.error);
    let open = Open::new(fake).await;
    let page = open.get("/history").await;
    let failed = page["failed_calls"].as_array().unwrap();
    assert_eq!(failed.len(), 1, "{failed:?}");
    same_shape(&failed[0], &example("history")["failed_calls"][0], "failed");
    assert_eq!(
        (&failed[0]["count"], &failed[0]["sign_in"]),
        (&json!(2), &json!(false))
    );
    assert_eq!(failed[0]["company"]["name"], "Studio Noord");

    // Not signed in is told until e-Boekhouden answers this company again.
    let fake = &open.fake;
    let account = fake.account.id;
    fake.state.sign_out(account, "test");
    let talk = fake.talk().await;
    assert!(talk.call("relaties", json!({})).await.error);
    let failed = open.get("/history").await["failed_calls"].clone();
    assert_eq!(
        (&failed[0]["sign_in"], &failed[0]["count"]),
        (&json!(true), &json!(1))
    );
    let before = "/history?before=2026-12-23T09:31:00Z_4388";
    assert_eq!(open.get(before).await["failed_calls"], json!([]));
    tokio::time::sleep(Duration::from_millis(5)).await;
    fake.state
        .jar_put("weer", vec![("auth-token".into(), "jwt".into())]);
    fake.state.add_session(account, "Studio Noord", "weer");
    fake.answer("GET relatie/gridtable", grid(&["id"], json!([])));
    assert!(!talk.call("relaties", json!({})).await.error);
    let failed = open.get("/history").await["failed_calls"].clone();
    let sign_in = |one: &Value| one["sign_in"] == true;
    assert!(!failed.as_array().unwrap().iter().any(sign_in), "{failed}");
}

/// What is searched for is short, and a word said a thousand times is one.
#[tokio::test]
async fn a_long_search_is_refused() {
    let open = Open::new(Fake::new(Rights::ASK).await).await;
    let long = "a".repeat(201);
    let said = open.call("GET", &format!("/history?search={long}")).await;
    assert_eq!(said.refused(), is(400, "bad_request"));
    let many = vec!["ab"; 60].join("+");
    assert_eq!(
        open.get(&format!("/history?search={many}")).await["items"],
        json!([])
    );
}

/// A call that began before the secret became another one does nothing after that, and one whose body never comes ends.
#[tokio::test]
async fn a_call_counts_only_while_its_secret_does() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let open = Open::new(fake).await;
    let one = open.proposal(id).await;
    let body = json!({"version": 1, "shown": one["shown"], "remark": "Nee"}).to_string();
    let (secret, length) = (open.secret(), body.len());
    let mut stream = UnixStream::connect(open.door.socket()).await.unwrap();
    let head = format!(
        "POST /api/v1/proposals/{id}/return HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {secret}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    open.door.renew().unwrap();
    stream.write_all(body.as_bytes()).await.unwrap();
    let mut heard = String::new();
    stream.read_to_string(&mut heard).await.unwrap();
    assert!(heard.starts_with("HTTP/1.1 401"), "{heard}");
    assert_eq!(open.proposal(id).await["state"], "waiting");
}

/// A quantity is no money, and an amount without cents is.
#[tokio::test]
async fn only_an_amount_is_given_as_one() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let regel = |aantal: f64, prijs: Value| json!([{"id": 1, "omschrijving": "Advies", "aantal": aantal, "korting": 2.5, "prijs": prijs}]);
    fake.answer("GET factuuritem/griditems", regel(1.5, json!(100)));
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let open = Open::new(fake).await;
    open.fake
        .answer("GET factuuritem/griditems", regel(2.5, json!(1210)));
    let path = format!("/proposals/{id}/look");
    let now = open.call("POST", &path).await.json()["proposal"].clone();
    let differs = now["stopped"]["differs"].as_array().unwrap().clone();
    let of = |name: &str| {
        let one = differs
            .iter()
            .find(|one| one["label"].as_str().unwrap().starts_with(name));
        let one = one.unwrap_or_else(|| panic!("{name}: {differs:?}"));
        (
            one["was"].clone(),
            one["now"].clone(),
            one["amounts"].clone(),
        )
    };
    assert_eq!(of("Aantal"), (json!("1,5"), json!("2,5"), json!(false)));
    assert_eq!(of("Prijs"), (json!("10000"), json!("121000"), json!(true)));

    // What could not be made anew is still said to be of before once it is refused.
    let mut gone = booking();
    gone["omschrijving"] = json!("Tol");
    let id = open
        .fake
        .talk()
        .await
        .call("mutatie_toevoegen", gone)
        .await
        .id();
    open.fake
        .answer("GET import/gridtable", bank_lines(json!([])));
    open.fake.answer("GET mutatie/gridtable", day(json!([])));
    let one = open
        .call("POST", &format!("/proposals/{id}/look"))
        .await
        .json()["proposal"]
        .clone();
    assert_eq!(one["stopped"]["shows"], "before");
    let later = open.fake.killed_and_started().await;
    let refused = open.call("DELETE", &Open::no(&one)).await.json();
    assert_eq!(refused["proposal"]["stopped"]["shows"], "before");
    // And also when EB MCP started again in between.
    let later = Open::new(later).await;
    let one = later.proposal(id).await;
    assert_eq!(one["stopped"]["shows"], "before");
    let refused = later.call("DELETE", &Open::no(&one)).await.json();
    assert_eq!(refused["proposal"]["stopped"]["shows"], "before");
}

/// A look nobody waits for any more does not go before a yes.
#[tokio::test]
async fn a_look_that_was_left_is_not_made() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    let second = talk.call("factuur_mailen", mail()).await.id();
    let approvals = &fake.state.approvals;
    let line = json!([[7, "2026-11-06T00:00:00", -2.0, "Parkeergarage", 11]]);
    let slow = json!({"__wait": true, "then": bank_lines(line)});
    fake.answer("GET import/gridtable", slow);
    let goes_first = approvals.look(first).unwrap();
    let asked = || {
        fake.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|a| *a == "GET factuur/12")
            .count()
    };
    let before = asked();
    drop(approvals.look_only(second).unwrap());
    fake.go_on.add_permits(1);
    goes_first.await.unwrap();
    // The same lane, so after the one that was left.
    approvals.look(first).unwrap();
    fake.go_on.add_permits(1);
    approvals.look(first).unwrap().await.unwrap();
    assert_eq!(asked(), before);
}

impl Open {
    /// A call with a body, by any method.
    pub(super) async fn send(&self, method: &str, path: &str, body: &Value) -> Answer {
        let (secret, body) = (self.secret(), body.to_string());
        let length = body.len();
        self.raw(format!("{method} /api/v1{path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {secret}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")).await
    }

    pub(super) async fn company(&self) -> Value {
        self.get("/companies").await["companies"][0].clone()
    }

    pub(super) fn path(&self) -> String {
        format!("/companies/{}", self.fake.account.id)
    }
}

/// A right goes down at once, for what waits and in the file. Up never, and then nothing of the call is done.
#[tokio::test]
async fn a_right_goes_down_and_never_up() {
    let mut start = Rights::ASK;
    start.change = crate::accounts::Level::Auto;
    let fake = Fake::new(start).await.serve(false).await;
    let mailed = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let open = Open::new(fake).await;
    let one = open.company().await;
    same_shape(&one, &example("companies")["companies"][0], "company");
    let rights = |change, remove, send, heavy| json!({"change": change, "remove": remove, "send": send, "heavy": heavy});
    assert_eq!(one["rights"], rights("self", "asks", "asks", "asks"));
    assert_eq!(open.get("/status").await["companies"], json!([one]));

    let path = open.path();
    let set = async |body: Value| open.send("PATCH", &path, &body).await;
    for up in [
        json!({"remove": "self"}),
        json!({"send": "self"}),
        json!({"change": "off", "heavy": "self"}),
    ] {
        assert_eq!(set(up).await.refused(), is(403, "only_lowered"));
    }
    for wrong in [
        json!({"change": "auto"}),
        json!({"delete": "off"}),
        json!([null, null, null, null]),
        json!("off"),
    ] {
        assert_eq!(set(wrong).await.refused(), is(400, "bad_request"));
    }
    assert_eq!(
        open.company().await,
        one,
        "nothing of any of these was done"
    );
    let said = set(json!({"change": "asks", "remove": null})).await.json();
    assert_eq!(
        said["company"]["rights"],
        rights("asks", "asks", "asks", "asks")
    );
    // Said once more is fine, and so is nothing at all.
    set(json!({"change": "asks"})).await.json();
    set(json!({})).await.json();
    assert_eq!(
        set(json!({"change": "self"})).await.refused(),
        is(403, "only_lowered")
    );
    assert_eq!(open.proposal(mailed).await["state"], "waiting");
    set(json!({"send": "off"})).await.json();
    let refused = open.proposal(mailed).await;
    assert_eq!(refused["state"], "refused");
    let line = open.get("/history").await["items"][0].clone();
    assert_eq!(
        (&line["by"], &line["outcome"]),
        (&Value::Null, &json!("refused"))
    );
    // It is in the file, and an agent hears no.
    let again = crate::accounts::AccountStore::open(&open.fake.dir).unwrap();
    let kept = again.get(open.fake.account.id).unwrap().rights;
    assert_eq!(kept.send, crate::accounts::Level::Off);
    let talk = open.fake.talk().await;
    assert!(talk.call("factuur_mailen", mail()).await.error);

    // By what it is in the file at that moment, whatever this program had in memory.
    let command = crate::accounts::AccountStore::open(&open.fake.dir).unwrap();
    let id = open.fake.account.id;
    command.set_rights(id, |_| Ok(Rights::OFF)).unwrap();
    assert_eq!(
        set(json!({"change": "asks"})).await.refused(),
        is(403, "only_lowered")
    );

    // When the list cannot be read nothing changed, and it says so.
    let file = open.fake.dir.join("accounts.json");
    let good = std::fs::read(&file).unwrap();
    std::fs::write(&file, "[{").unwrap();
    assert_eq!(
        set(json!({"heavy": "off"})).await.refused(),
        is(500, "internal")
    );
    std::fs::write(&file, good).unwrap();
    for none in [Uuid::nil().to_string(), "x".into(), id.simple().to_string()] {
        let said = open
            .send("PATCH", &format!("/companies/{none}"), &json!({}))
            .await;
        assert_eq!(said.refused(), is(404, "no_company"), "{none}");
    }
}

/// Signing in is one try. While it runs, and for a minute after it failed, there is no other.
#[tokio::test]
async fn one_try_to_sign_in() {
    use crate::signin::{SigninEvent, Step};
    use crate::state::Stays;
    let open = Open::new(Fake::new(Rights::ASK).await).await;
    let (path, id) = (format!("{}/sign-in", open.path()), open.fake.account.id);
    let state = open.fake.state.clone();
    let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ends = Arc::new(tokio::sync::Semaphore::new(0));
    let (count, end, weak) = (tries.clone(), ends.clone(), Arc::downgrade(&state));
    state.on_sign_in(move |id| {
        count.fetch_add(1, Ordering::SeqCst);
        let (state, end) = (weak.upgrade().unwrap(), end.clone());
        state.signins.begin_for_test(id);
        tokio::spawn(async move {
            end.acquire().await.unwrap().forget();
            let message = Some("Gebruikersnaam en/of wachtwoord is onjuist.".to_owned());
            state.signins.end_for_test(SigninEvent {
                account_id: id,
                step: Step::Failed,
                message,
            });
        });
    });
    let is_now = async || open.company().await["sign_in"].clone();
    // It is signed in: there is nothing to try.
    let said = open.call("POST", &path).await.json();
    assert_eq!(said["company"]["sign_in"]["state"], "signed_in");
    // How long that holds: it is kept, or until a while after the last use. What e-Boekhouden does with it nobody knows.
    let holds = |one: &Value| {
        (
            one["until"].is_string(),
            one["kept"].clone(),
            one["used_at"].is_string(),
        )
    };
    assert_eq!(
        holds(&is_now().await),
        (false, json!(false), true),
        "not said"
    );
    state.set_stays(Stays::Kept);
    assert_eq!(holds(&is_now().await), (false, json!(true), true));
    state.set_stays(Stays::Idle(Duration::from_secs(30 * 60)));
    let until = is_now().await;
    assert_eq!(holds(&until), (true, json!(false), true));
    assert!(until["until"].as_str() > until["used_at"].as_str());
    state.set_stays(Stays::Kept);
    assert_eq!(tries.load(Ordering::SeqCst), 0);
    let out = open.call("DELETE", &path).await.json();
    same_shape(
        &out["company"],
        &example("companies")["companies"][0],
        "out",
    );
    assert_eq!(out["company"]["sign_in"]["state"], "signed_out");
    assert!(out["company"]["sign_in"]["since"].is_string());
    assert_eq!(
        holds(&out["company"]["sign_in"]),
        (false, json!(false), false)
    );

    let said = open.call("POST", &path).await.json();
    assert_eq!(said["company"]["sign_in"]["state"], "busy");
    let second = open.call("POST", &path).await;
    assert_eq!(second.refused(), is(409, "busy"));
    assert_eq!(second.json()["not_before"], Value::Null);
    ends.add_permits(1);
    for _ in 0..500 {
        if is_now().await["state"] == "failed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let failed = is_now().await;
    assert_eq!(failed["state"], "failed");
    assert_eq!(
        failed["said"],
        "Gebruikersnaam en/of wachtwoord is onjuist."
    );
    let soon = open.call("POST", &path).await;
    assert_eq!(soon.refused(), is(409, "busy"));
    assert!(soon.json()["not_before"].as_str() > failed["since"].as_str());
    assert_eq!(tries.load(Ordering::SeqCst), 1);
    // Signing out shows nothing of it any more, and the minute goes on.
    let out = open.call("DELETE", &path).await.json();
    assert_eq!(out["company"]["sign_in"]["state"], "signed_out");
    assert_eq!(open.call("POST", &path).await.refused(), is(409, "busy"));
    // A minute later he can.
    state.signins.long_ago_for_test(id);
    let said = open.call("POST", &path).await.json();
    assert_eq!(said["company"]["sign_in"]["state"], "busy");
    assert_eq!(tries.load(Ordering::SeqCst), 2);
    // This one works. When e-Boekhouden drops the session, EB MCP does not try by itself: the owner's try counts for that.
    state.add_session(id, "Studio Noord", "sessie");
    let still = is_now().await;
    assert_eq!(still["state"], "busy");
    assert_eq!(holds(&still), (false, json!(false), false));
    state.signins.end_for_test(SigninEvent {
        account_id: id,
        step: Step::Done,
        message: None,
    });
    assert_eq!(is_now().await["state"], "signed_in");
    let since = is_now().await["since"].clone();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    open.fake
        .answer("GET relatie/gridtable", json!({"__status": 401}));
    let read = state
        .api_get(id, "relatie/gridtable", &[], None, "test")
        .await;
    assert_eq!(read.status, 401);
    assert_eq!(is_now().await["state"], "expired");
    assert_eq!(holds(&is_now().await), (false, json!(false), false));
    assert_ne!(is_now().await["since"], since, "since it expired");
    assert_eq!(tries.load(Ordering::SeqCst), 2);
}

/// Another program changed the list. What this one decides with follows, and so does what waits.
#[tokio::test]
async fn what_another_program_wrote_counts() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let mailed = talk.call("factuur_mailen", mail()).await.id();
    let booked = talk.call("mutatie_toevoegen", booking()).await.id();
    let open = Open::new(fake).await;
    let (state, id) = (&open.fake.state, open.fake.account.id);
    let command = crate::accounts::AccountStore::open(&open.fake.dir).unwrap();
    let set = |rights: Rights| command.set_rights(id, |_| Ok(rights)).unwrap();
    let mut no_mail = Rights::ASK;
    no_mail.send = crate::accounts::Level::Off;
    set(no_mail);
    state.every_minute();
    assert_eq!(open.proposal(mailed).await["state"], "refused");
    assert_eq!(open.proposal(booked).await["state"], "waiting");
    // A call that is refused learns it as well.
    set(Rights::OFF);
    let up = json!({"change": "asks"});
    let said = open.send("PATCH", &open.path(), &up).await;
    assert_eq!(said.refused(), is(403, "only_lowered"));
    assert_eq!(open.company().await["rights"]["change"], "off");
    assert_eq!(open.proposal(booked).await["state"], "refused");
    let talk = open.fake.talk().await;
    assert!(talk.call("mutatie_toevoegen", booking()).await.error);
    command.remove(id).unwrap();
    let said = open
        .send("PATCH", &open.path(), &json!({"change": "off"}))
        .await;
    assert_eq!(said.refused(), is(404, "no_company"));
    assert!(state.sessions().is_empty(), "nor is it signed in any more");
}

/// This program took the new list over with a change of its own, one of another company. What waits follows all the same.
#[tokio::test]
async fn what_another_program_wrote_counts_whoever_read_it() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let mailed = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let command = crate::accounts::AccountStore::open(&fake.dir).unwrap();
    command
        .set_rights(fake.account.id, |_| Ok(Rights::OFF))
        .unwrap();
    let mut another = input(Rights::ASK);
    another.label = "Atelier Zuid".into();
    fake.state.accounts.add(another).unwrap();
    let waits = || fake.state.approvals.get(mailed).unwrap().record.status;
    assert_eq!(waits(), crate::approvals::Status::Waiting);
    fake.state.every_minute();
    assert_eq!(waits(), crate::approvals::Status::Refused);
}

/// The list was read again, or changed, while something waits that may be approved in the chat, since this client shows no questions. It
/// still may.
#[tokio::test]
async fn a_change_of_the_list_takes_no_yes_in_the_chat_away() {
    let fake = Fake::new(Rights::ASK).await;
    fake.state.set_headless();
    fake.state.set_client_approval(ClientApproval::Changes);
    fake.state.set_chat_approval(true);
    let fake = fake.serve(false).await;
    let talk = fake.talk_of(json!({})).await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    fake.state
        .change_accounts(|accounts| accounts.set_administration(fake.account.id, "Noord B.V."))
        .unwrap();
    fake.state.every_minute();
    let yes = json!({"voorstel_id": id, "versie": 1, "antwoord_van_de_gebruiker": "ja"});
    let said = talk.call("akkoord_geven", yes).await;
    assert!(!said.error, "{}", said.text);
    assert_eq!(fake.sent().len(), 1);
}

/// Another program holds the list. The call that changes it waits for that, and nobody else does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_that_is_held_holds_up_nobody_else() {
    let open = Open::new(Fake::new(Rights::ASK).await).await;
    let path = open.path();
    let other = crate::accounts::AccountStore::open(&open.fake.dir).unwrap();
    let held = other.alone().unwrap();
    let off = json!({"send": "off"});
    let changes = async {
        let all = (0..4).map(|_| open.send("PATCH", &path, &off));
        futures_util::future::join_all(all).await
    };
    let others = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let begun = std::time::Instant::now();
        for _ in 0..5 {
            open.get("/status").await;
            open.get("/companies").await;
        }
        let took = begun.elapsed();
        drop(held);
        took
    };
    let (changed, took) = tokio::join!(changes, others);
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert!(changed.iter().all(|one| one.status == 200));
}
