//! A stand-in for e-Boekhouden in which something changes between the proposal and the yes, or that breaks off
//! halfway. What counts in every test is what reached it: `sent`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{Value, json};

use super::*;
use crate::accounts::{Account, AccountInput, Level, Rights, Store};
use crate::approvals::{NotApproved, Record, Status};
use crate::state::testing::waits_again;
use crate::state::{AppState, ClientApproval};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// What it answers per "METHOD path". `{"__status": 500}` is that status, `{"__cut": true}` breaks the connection
/// off after the request came in, `{"__wait": n}` answers `true` once n permits were given (`Fake::go_on`).
type Answers = Arc<Mutex<HashMap<String, Value>>>;

struct Fake {
    state: Arc<AppState>,
    account: Account,
    answers: Answers,
    /// Everything that was asked, reads too, in order.
    asked: Arc<Mutex<Vec<String>>>,
    /// Every request that may change something, with its body.
    sent: Arc<Mutex<Vec<(String, Value)>>>,
    go_on: Arc<tokio::sync::Semaphore>,
    url: String,
    http: reqwest::Client,
}

fn input(rights: Rights) -> AccountInput {
    AccountInput {
        label: "Studio Noord".into(),
        username: "lisa@studionoord.example".into(),
        store: Store::System,
        op_ref: None,
        op_title: None,
        op_vault: None,
        rights,
    }
}

fn grid(names: &[&str], data: Value) -> Value {
    json!({"colMetadata": names.iter().map(|n| json!({"name": n})).collect::<Vec<_>>(), "rowCount": data.as_array().unwrap().len(), "data": data})
}

fn bank_lines(rows: Value) -> Value {
    grid(
        &[
            "id",
            "mutDatum",
            "mutBedrag",
            "mutOmschrijving",
            "grootboekId",
        ],
        rows,
    )
}

fn day(rows: Value) -> Value {
    grid(&["id", "mutatieNr", "datum", "bedrag"], rows)
}

impl Fake {
    async fn new(rights: Rights) -> Self {
        use axum::http::{Method, StatusCode, Uri};
        use axum::response::IntoResponse;
        let answers: Answers = Arc::default();
        for (key, value) in [
            (
                "GET grootboekrekening/gridtable",
                grid(
                    &["id", "code", "omschrijving", "categorie", "inactief"],
                    json!([
                        [11, "1010", "Bank", "Betalingsmiddelen", false],
                        [45, "4550", "Bankkosten", "Winst en Verlies", false]
                    ]),
                ),
            ),
            (
                "GET btwinfo/all",
                json!([{"code": "GEEN", "omschrijving": "Geen btw", "percentage": 0, "soort": ""}]),
            ),
            (
                "GET import/gridtable",
                bank_lines(json!([[
                    7,
                    "2026-11-06T00:00:00",
                    -2.0,
                    "Parkeergarage",
                    11
                ]])),
            ),
            ("POST mutatie", json!({"mutNr": 3908})),
            (
                "GET factuur/12",
                json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 121.0}),
            ),
            (
                "GET factuuritem/griditems",
                json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 100.0}]),
            ),
            (
                "GET relatie/3",
                json!({"id": 3, "bedrijf": "Houthandel De Eik", "email": "info@deeik.example"}),
            ),
            ("GET user", json!({"email": "lisa@studionoord.example"})),
            ("POST factuur/mail", json!({"errorCount": 0})),
            ("POST folder/upload", json!({"folderId": 9, "saved": true})),
        ] {
            answers.lock().unwrap().insert(key.to_owned(), value);
        }
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let sent: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let go_on = Arc::new(tokio::sync::Semaphore::new(0));
        let app = axum::Router::new().fallback({
            let (answers, asked, sent, go_on) =
                (answers.clone(), asked.clone(), sent.clone(), go_on.clone());
            move |method: Method, uri: Uri, body: axum::body::Bytes| {
                let (answers, asked, sent, go_on) =
                    (answers.clone(), asked.clone(), sent.clone(), go_on.clone());
                async move {
                    let path = uri.path().trim_start_matches("/v1/api/").to_owned();
                    let key = format!("{method} {path}");
                    asked.lock().unwrap().push(key.clone());
                    if method != Method::GET {
                        let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
                        sent.lock().unwrap().push((key.clone(), body));
                    }
                    let answer = answers.lock().unwrap().get(&key).cloned();
                    let Some(answer) = answer else {
                        return StatusCode::NOT_FOUND.into_response();
                    };
                    if let Some(status) = answer["__status"].as_u64() {
                        return StatusCode::from_u16(status as u16).unwrap().into_response();
                    }
                    if answer["__cut"] == true {
                        // The request is in; the answer breaks off before it said anything.
                        let broken = futures_util::stream::iter([Err::<axum::body::Bytes, _>(
                            std::io::Error::other("cut"),
                        )]);
                        return axum::body::Body::from_stream(broken).into_response();
                    }
                    if answer["__wait"] == true {
                        go_on.acquire().await.unwrap().forget();
                        return axum::Json(json!({"mutNr": 3908})).into_response();
                    }
                    axum::Json(answer).into_response()
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1/api/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let state = Arc::new(crate::state::testing::state_with(Arc::default(), &base));
        let account = state.accounts.add(input(rights)).unwrap();
        state.jar_put("sessie", vec![("auth-token".into(), "jwt".into())]);
        state.add_session(account.id, &account.label, "sessie");
        state.set_administration(account.id, "Studio Noord B.V.");
        Self {
            state,
            account,
            answers,
            asked,
            sent,
            go_on,
            url: String::new(),
            http: reqwest::Client::new(),
        }
    }

    /// Starts the MCP server, as the app has it or as `eb-mcp-server` with Akkoord via de client.
    async fn serve(mut self, server: bool) -> Self {
        if server {
            self.state.set_headless();
            self.state.set_client_approval(ClientApproval::All);
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        self.url = format!(
            "http://{}{}",
            listener.local_addr().unwrap(),
            crate::mcp::PATH
        );
        let mcp = crate::mcp::router_with(
            self.state.clone(),
            Arc::new(RwLock::new(TOKEN.to_owned())),
            &["127.0.0.1".to_owned()],
            server,
        );
        tokio::spawn(async move { axum::serve(listener, mcp).await.unwrap() });
        self
    }

    fn answer(&self, key: &str, value: Value) {
        self.answers.lock().unwrap().insert(key.into(), value);
    }

    fn sent(&self) -> Vec<(String, Value)> {
        self.sent.lock().unwrap().clone()
    }

    fn rights(&self, rights: Rights) {
        self.state
            .accounts
            .update(self.account.id, input(rights))
            .unwrap();
    }

    async fn post(&self, session: Option<&str>, body: Value) -> reqwest::Response {
        let mut request = self
            .http
            .post(&self.url)
            .bearer_auth(TOKEN)
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-06-18")
            .json(&body);
        if let Some(session) = session {
            request = request.header("mcp-session-id", session);
        }
        request.send().await.unwrap()
    }

    /// A conversation of an AI client that can show the user a question.
    async fn talk(&self) -> Talk<'_> {
        let init = self
            .post(None, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {"elicitation": {}}, "clientInfo": {"name": "test", "title": "Claude", "version": "1"}}}))
            .await;
        let session = init.headers()["mcp-session-id"]
            .to_str()
            .unwrap()
            .to_owned();
        self.post(
            Some(&session),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        )
        .await;
        Talk {
            fake: self,
            session,
        }
    }

    /// Waits until a change ended, and gives its record.
    async fn ended(&self, id: u64) -> Record {
        for _ in 0..500 {
            let record = self.state.approvals.get(id).unwrap().record;
            if !matches!(record.status, Status::Waiting | Status::Running) {
                return record;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("proposal {id} did not end");
    }
}

struct Talk<'a> {
    fake: &'a Fake,
    session: String,
}

/// The messages in what a stream or a plain answer gave so far.
fn messages(text: &str) -> Vec<Value> {
    if let Ok(one) = serde_json::from_str(text) {
        return vec![one];
    }
    text.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str(d.trim()).ok())
        .collect()
}

/// What a call answered: whether it is an error, its text, and the questions put to the user meanwhile.
struct Said {
    error: bool,
    text: String,
    questions: Vec<String>,
}

impl Said {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|_| panic!("not JSON: {}", self.text))
    }

    fn id(&self) -> u64 {
        let value = self.json();
        assert_eq!(value["status"], "wacht", "{}", self.text);
        value["voorstel_id"].as_u64().unwrap()
    }
}

impl Talk<'_> {
    async fn call(&self, tool: &str, arguments: Value) -> Said {
        self.asked(tool, arguments, "none", || {}).await
    }

    /// Calls a tool, and answers the question it puts with `action`, after `before` ran.
    async fn asked(&self, tool: &str, arguments: Value, action: &str, before: impl Fn()) -> Said {
        let mut call = self
            .fake
            .post(Some(&self.session), json!({"jsonrpc": "2.0", "id": 77, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}))
            .await;
        let (mut text, mut questions) = (String::new(), Vec::new());
        while let Some(chunk) = call.chunk().await.unwrap() {
            text.push_str(&String::from_utf8_lossy(&chunk));
            let put = messages(&text)
                .into_iter()
                .filter(|m| m["method"] == "elicitation/create")
                .nth(questions.len());
            if let Some(question) = put {
                questions.push(question["params"]["message"].as_str().unwrap().to_owned());
                before();
                self.fake
                    .post(Some(&self.session), json!({"jsonrpc": "2.0", "id": question["id"], "result": {"action": action, "content": {}}}))
                    .await;
            }
        }
        let done = messages(&text)
            .into_iter()
            .find(|m| m["id"] == 77 && m.get("method").is_none())
            .unwrap_or_else(|| panic!("no answer in {text}"));
        assert!(done.get("error").is_none(), "{done}");
        Said {
            error: done["result"]["isError"] == true,
            text: done["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            questions,
        }
    }
}

fn booking() -> Value {
    json!({
        "soort": "geld_uitgegeven", "datum": "2026-11-06", "rekening": "1010", "omschrijving": "Parkeergarage",
        "regels": [{"tegenrekening": "4550", "bedrag": 2}], "bankregel_id": 7
    })
}

fn mail() -> Value {
    json!({"id": 12, "onderwerp": "Uw factuur", "bericht": "Hierbij"})
}

/// Somebody else booked the bank line while the proposal waited: nothing is booked, and it says which mutation
/// it seems to be. With two that fit it names none.
#[tokio::test]
async fn a_bank_line_that_was_booked_meanwhile_is_not_booked_again() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    fake.answer("GET import/gridtable", bank_lines(json!([])));
    fake.answer(
        "GET mutatie/gridtable",
        day(json!([
            [1, 3900, "2026-11-06T00:00:00", 50.0],
            [2, 3901, "2026-11-06T00:00:00", 2.0]
        ])),
    );
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    let stopped = now.stopped.clone().unwrap();
    assert_eq!(stopped.why, Why::AlreadyBooked);
    let booked = stopped.mutation.unwrap();
    assert_eq!(
        (booked.number, booked.day.as_str(), booked.total.as_str()),
        (3901, "2026-11-06", "200")
    );
    assert_eq!(now.revision, 2);
    let status = talk
        .call("akkoord_status", json!({"voorstel_id": id}))
        .await
        .json();
    assert_eq!(status["status"], "wacht", "{status}");
    assert_eq!(status["veranderd"]["waarom"], "bankregel al verwerkt");
    assert_eq!(status["veranderd"]["mutatie_nr"], 3901);

    // Two that fit: which one it was cannot be said.
    fake.answer(
        "GET mutatie/gridtable",
        day(json!([
            [1, 3900, "2026-11-06T00:00:00", 2.0],
            [2, 3901, "2026-11-06T00:00:00", -2.0]
        ])),
    );
    assert_eq!(fake.state.approvals.approve_shown(id, 2, 2), Ok(()));
    let now = waits_again(&fake.state, id).await;
    assert_eq!(now.stopped.unwrap().mutation, None);
    assert!(fake.sent().is_empty());

    // The booking was undone and the line is back: it can go through again, as a revision of its own.
    fake.answer(
        "GET import/gridtable",
        bank_lines(json!([[
            7,
            "2026-11-06T00:00:00",
            -2.0,
            "Parkeergarage",
            11
        ]])),
    );
    assert_eq!(
        fake.state.approvals.approve_shown(id, now.revision, 3),
        Ok(())
    );
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1);
}

/// A mail names only the id of the invoice. Its lines, its total and its relatie are part of the yes.
#[tokio::test]
async fn an_invoice_that_changed_is_not_mailed_on_the_yes_for_what_it_was() {
    for (key, value, says) in [
        (
            "GET factuuritem/griditems",
            json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 90.0}]),
            "de factuur, regels, regel 1, prijs: was 100.0, is nu 90.0",
        ),
        (
            "GET factuur/12",
            json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 108.9}),
            "de factuur, factuur, totaal: was 121.0, is nu 108.9",
        ),
        (
            "GET relatie/3",
            json!({"id": 3, "bedrijf": "Houthandel De Eik B.V.", "email": "info@deeik.example"}),
            "Houthandel De Eik B.V.",
        ),
    ] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let talk = fake.talk().await;
        let id = talk.call("factuur_mailen", mail()).await.id();
        fake.answer(key, value);
        assert!(fake.state.approvals.decide(id, true, 1));
        let now = waits_again(&fake.state, id).await;
        assert!(fake.sent().is_empty(), "{key}: {:?}", fake.sent());
        assert!(
            now.lines[0].value.contains(says),
            "{key}: {:?}",
            now.lines[0]
        );
        // The yes of before counts for nothing more; one for what it is now sends it, once.
        assert_eq!(
            fake.state.approvals.approve_shown(id, 1, 2),
            Err(NotApproved::Changed(2))
        );
        assert_eq!(fake.state.approvals.approve_shown(id, 2, 2), Ok(()));
        assert_eq!(fake.ended(id).await.status, Status::Done);
        assert_eq!(fake.sent().len(), 1);
    }
}

/// The last thing read before a mail goes out is the invoice it takes along.
#[tokio::test]
async fn the_invoice_is_read_last_before_the_mail() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    assert!(fake.state.approvals.decide(id, true, 1));
    fake.ended(id).await;
    let asked = fake.asked.lock().unwrap().clone();
    assert_eq!(
        asked[asked.len() - 4..],
        [
            "GET factuur/12",
            "GET factuuritem/griditems",
            "GET relatie/3",
            "POST factuur/mail"
        ]
    );
}

/// Two yeses at one moment, from two places: one of them counts, and one request goes out.
#[tokio::test]
async fn two_yeses_at_one_moment_send_one_request() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let yeses: Vec<_> = (0..8)
        .map(|_| {
            let state = fake.state.clone();
            std::thread::spawn(move || state.approvals.approve_shown(id, 1, 1).is_ok())
        })
        .collect();
    let counted = yeses
        .into_iter()
        .filter_map(|y| y.join().ok())
        .filter(|y| *y);
    assert_eq!(counted.count(), 1);
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1);
    assert!(!fake.state.approvals.decide(id, true, 2));
}

/// The right was taken away while it waited, with nothing that ended the proposal at once: the yes sends nothing.
#[tokio::test]
async fn a_right_that_was_taken_away_refuses_what_waited() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    fake.rights(Rights {
        send: Level::Off,
        ..Rights::ASK
    });
    assert!(fake.state.approvals.decide(id, true, 1));
    let record = fake.ended(id).await;
    assert_eq!(record.status, Status::Refused, "{record:?}");
    assert!(
        record
            .error
            .unwrap()
            .contains("Versturen is voor dit account uitgezet")
    );
    assert!(fake.sent().is_empty());
}

/// It went out and no clear answer came: `onbekend` for every tool, with where to look and that the call may not
/// simply be made again. Also on an account that needs no approval.
#[tokio::test]
async fn a_change_without_a_clear_answer_is_unknown_and_never_sent_again() {
    for (answer, rights) in [
        (json!({"__status": 502}), Rights::ASK),
        (json!({"__cut": true}), Rights::ASK),
        (json!({"__status": 500}), Rights::AUTO),
    ] {
        let fake = Fake::new(rights).await.serve(false).await;
        fake.answer("POST mutatie", answer.clone());
        let talk = fake.talk().await;
        let said = talk.call("mutatie_toevoegen", booking()).await;
        let id = if rights == Rights::AUTO {
            assert!(said.error);
            assert_eq!(said.json()["status"], "onbekend", "{}", said.text);
            assert!(said.text.contains("NIET opnieuw"), "{}", said.text);
            said.json()["voorstel_id"].as_u64().unwrap()
        } else {
            let id = said.id();
            assert!(fake.state.approvals.decide(id, true, 1));
            id
        };
        let record = fake.ended(id).await;
        assert_eq!(record.status, Status::Unknown, "{answer}: {record:?}");
        let note = record.note.unwrap();
        assert!(
            note.contains("NIET opnieuw") && note.contains("bankregels"),
            "{note}"
        );
        assert_eq!(fake.sent().len(), 1, "{answer}: once, whatever came of it");
        let status = talk
            .call("akkoord_status", json!({"voorstel_id": id}))
            .await
            .json();
        assert_eq!(status["status"], "onbekend");
        assert!(
            status["resultaat"]["let_op"]
                .as_str()
                .unwrap()
                .contains("NIET opnieuw"),
            "{status}"
        );
    }
    // e-Boekhouden refused it in words: that is an answer, and it is failed.
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("POST mutatie", json!({"__status": 400}));
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Failed);
}

/// A read that fails at the look, also one the tool would do without, is no look: nothing goes out.
#[tokio::test]
async fn a_look_that_could_not_read_everything_sends_nothing() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let relatie = fake.answers.lock().unwrap()["GET relatie/3"].clone();
    fake.answer("GET relatie/3", json!({"__status": 503}));
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert_eq!((now.revision, now.stopped.clone()), (1, None));
    assert!(now.lines[0].value.contains("503"), "{:?}", now.lines[0]);
    assert!(fake.sent().is_empty());
    // It is what was shown, so a yes for it still counts; it is not sent by itself.
    fake.answer("GET relatie/3", relatie);
    assert!(fake.state.approvals.decide(id, true, 2));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1);
}

/// A tool that shrugs off a read that failed (the name of a relatie it can do without) did not look: what it built
/// from half of it is no change that was found.
#[tokio::test]
async fn a_read_a_tool_can_do_without_still_makes_it_no_look() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer(
        "GET project/5",
        json!({"project": {"id": 5, "naam": "Website", "relatieId": 3}, "users": []}),
    );
    fake.answer("DELETE project/5", json!(true));
    let id = fake
        .talk()
        .await
        .call("project_verwijderen", json!({"id": 5}))
        .await
        .id();
    fake.answer("GET relatie/3", json!({"__status": 503}));
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert_eq!((now.revision, now.stopped.is_some()), (1, false), "{now:?}");
    assert!(fake.sent().is_empty());
}

/// The bytes that were shown go out, also when the file on disk is another one by then, or gone.
#[tokio::test]
async fn the_file_that_was_shown_goes_out_whatever_is_on_the_disk_by_then() {
    use base64::Engine;
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let dir = std::env::temp_dir().join(format!("ebmcp-again-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bon.pdf");
    for gone in [false, true] {
        std::fs::write(&path, b"%PDF-1.4 bon").unwrap();
        let id = talk
            .call("archief_uploaden", json!({"pad": path.to_str().unwrap()}))
            .await
            .id();
        if gone {
            std::fs::remove_file(&path).unwrap();
        } else {
            std::fs::write(&path, b"%PDF-1.4 iets anders").unwrap();
        }
        assert!(fake.state.approvals.decide(id, true, 1));
        assert_eq!(fake.ended(id).await.status, Status::Done);
        let (_, body) = fake.sent().pop().unwrap();
        assert_eq!(
            body["data"],
            base64::engine::general_purpose::STANDARD.encode(b"%PDF-1.4 bon")
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Akkoord via de client: the yes is for the version in the question. What changed goes on waiting, and the
/// question is put again by its number, with everything in it as it is then.
#[tokio::test]
async fn the_question_of_a_waiting_proposal_can_be_put_again() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let cheaper = json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 90.0}]);
    let said = talk
        .asked("factuur_mailen", mail(), "accept", || {
            fake.answer("GET factuuritem/griditems", cheaper.clone())
        })
        .await;
    assert_eq!(said.questions.len(), 1);
    assert!(
        said.questions[0].contains("versie 1"),
        "{}",
        said.questions[0]
    );
    assert!(
        said.questions[0].contains("e-Boekhouden maakt de pdf pas op het moment van versturen"),
        "{}",
        said.questions[0]
    );
    let id = said.id();
    let value = said.json();
    assert_eq!(value["versie"], 2, "{value}");
    assert!(
        value["let_op"]
            .as_str()
            .unwrap()
            .contains("akkoord_opnieuw_vragen")
    );
    assert!(fake.sent().is_empty(), "nothing went out");

    // It changes once more before it is asked again: the question shows what it is now, not what was found then.
    fake.answer(
        "GET factuuritem/griditems",
        json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 80.0}]),
    );
    // A yes in the arguments is nothing: only the answer to the question counts.
    let said = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id": id, "akkoord": true, "antwoord_van_de_gebruiker": "ja"}),
            "accept",
            || assert!(fake.sent().is_empty(), "nothing goes out before the answer"),
        )
        .await;
    assert_eq!(said.questions.len(), 1);
    let question = &said.questions[0];
    assert!(
        question.contains(&format!("Voorstel: {id}, versie 3"))
            && question.contains("is nu 80.0")
            && question.contains("Factuur F00012 mailen"),
        "{question}"
    );
    assert!(!said.error, "{}", said.text);
    assert!(said.text.contains("info@deeik.example"), "{}", said.text);
    assert_eq!(fake.sent().len(), 1);
    // Done: there is nothing to ask any more.
    let said = talk
        .call("akkoord_opnieuw_vragen", json!({"voorstel_id": id}))
        .await;
    assert!(
        said.error
            && said
                .text
                .contains("wacht niet op akkoord (status: uitgevoerd)")
    );
    assert!(said.questions.is_empty());
}

/// The new tool is held by the right the change itself needs, a no is a refusal, and the app does not have it.
#[tokio::test]
async fn putting_a_question_again_needs_the_right_of_the_change() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let change = || {
        fake.answer(
            "GET factuur/12",
            json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 1.0}),
        )
    };
    let id = talk
        .asked("factuur_mailen", mail(), "accept", change)
        .await
        .id();
    fake.rights(Rights {
        send: Level::Off,
        ..Rights::ASK
    });
    let said = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id": id}),
            "accept",
            || {},
        )
        .await;
    assert!(said.error && said.questions.is_empty(), "{}", said.text);
    assert!(
        said.text.contains("staat versturen niet toe"),
        "{}",
        said.text
    );
    assert!(fake.sent().is_empty());

    fake.rights(Rights::ASK);
    let said = talk
        .asked(
            "akkoord_opnieuw_vragen",
            json!({"voorstel_id": id}),
            "decline",
            || {},
        )
        .await;
    assert!(said.error && said.questions.len() == 1, "{}", said.text);
    assert_eq!(fake.ended(id).await.status, Status::Refused);
    assert!(fake.sent().is_empty());

    let app = Fake::new(Rights::ASK).await;
    let names = EbMcp::new(app.state.clone()).tool_names();
    assert!(!names.iter().any(|n| n == "akkoord_opnieuw_vragen"));
}

/// The same call again never makes a second proposal in silence: in the same conversation its question is put again,
/// in another one the client hears the number and the age. A second one is made only when it is meant.
#[tokio::test]
async fn the_same_call_finds_the_proposal_that_waits() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let (one, other) = (fake.talk().await, fake.talk().await);
    let id = one
        .asked("mutatie_toevoegen", booking(), "accept", || {
            // Another comment on the line makes it another version.
            fake.answer(
                "GET import/gridtable",
                bank_lines(json!([[
                    7,
                    "2026-11-06T00:00:00",
                    -2.0,
                    "Parkeergarage Dam",
                    11
                ]])),
            )
        })
        .await
        .id();
    fake.state.approvals.age_for_test(id, 3 * 60 * 60 * 1000);

    let said = other.call("mutatie_toevoegen", booking()).await;
    assert!(said.error && said.questions.is_empty(), "{}", said.text);
    assert!(
        said.text.contains(&format!(
            "als voorstel {id}: 3 uur geleden gevraagd door Claude"
        )) && said.text.contains("akkoord_opnieuw_vragen")
            && said.text.contains(&format!("ook_naast_voorstel: {id}")),
        "{}",
        said.text
    );
    assert_eq!(fake.state.approvals.count(), 1);

    // It means another one: the question says that the first is there too. The number has to be the right one.
    let mut second = booking();
    second["ook_naast_voorstel"] = json!(id + 40);
    let said = other.call("mutatie_toevoegen", second.clone()).await;
    assert!(said.error, "{}", said.text);
    second["ook_naast_voorstel"] = json!(id);
    let said = other
        .asked("mutatie_toevoegen", second, "decline", || {})
        .await;
    assert_eq!(said.questions.len(), 1);
    assert!(
        said.questions[0].contains("Let op, een tweede")
            && said.questions[0].contains(&format!("voorstel {id} (gevraagd op")),
        "{}",
        said.questions[0]
    );

    // The one that asked it first sends its call again: the question of the proposal that waits, and one booking.
    let said = one
        .asked("mutatie_toevoegen", booking(), "accept", || {})
        .await;
    assert_eq!(said.questions.len(), 1);
    assert!(
        said.questions[0].contains(&format!("Voorstel: {id}, versie 2"))
            && said.questions[0].contains("3 uur geleden"),
        "{}",
        said.questions[0]
    );
    assert!(!said.error && said.text.contains("3908"), "{}", said.text);
    assert_eq!(fake.sent().len(), 1);
    assert!(
        fake.sent()[0].1.get("ook_naast_voorstel").is_none(),
        "it never reaches e-Boekhouden"
    );
}

/// When its turn comes too long after the look, the change does not leave: it is looked at once more, and when
/// that is no quicker it waits.
#[tokio::test]
async fn a_change_does_not_leave_long_after_its_look() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let looks = || {
        let asked = fake.asked.lock().unwrap();
        asked
            .iter()
            .filter(|a| *a == "GET import/gridtable")
            .count()
    };
    assert_eq!(looks(), 1);
    fake.state.set_fresh(Duration::ZERO);
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    assert_eq!(looks(), 3, "twice after the yes");
    assert_eq!((now.revision, now.stopped.is_some()), (1, false));
    assert!(
        now.lines[0].value.contains("te veel tijd"),
        "{:?}",
        now.lines[0]
    );
    fake.state.set_fresh(FRESH);
    assert!(fake.state.approvals.decide(id, true, 2));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    assert_eq!(fake.sent().len(), 1);
}

/// A run that breaks off after its request was let go: nobody knows, so `onbekend`, and never a second time.
#[tokio::test]
async fn a_run_that_breaks_off_after_its_request_leaves_it_unknown() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake
        .talk()
        .await
        .call("mutatie_toevoegen", booking())
        .await
        .id();
    let heard = fake.state.approvals.listen(id).unwrap();
    fake.answer("POST mutatie", json!({"__wait": true}));
    assert!(fake.state.approvals.decide(id, true, 1));
    while fake.sent().is_empty() {
        tokio::task::yield_now().await;
    }
    EbMcp::new(fake.state.clone()).cut_off(id, None);
    let record = fake.state.approvals.get(id).unwrap().record;
    assert_eq!(record.status, Status::Unknown);
    assert!(record.note.unwrap().contains("NIET opnieuw"));
    assert!(matches!(
        heard.await,
        Ok(crate::approvals::Told::Ended { error: true, text }) if text.contains("onbekend")
    ));
    // The answer that comes after all does not make it anything else.
    fake.go_on.add_permits(1);
    assert!(!fake.state.approvals.decide(id, true, 2));
    assert_eq!(fake.sent().len(), 1);
}

/// The changes of one company go one after the other: the second is looked at only when the first has ended.
#[tokio::test]
async fn the_changes_of_one_company_wait_for_one_another() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    fake.answer("POST mutatie", json!({"__wait": true}));
    let first = talk.call("mutatie_toevoegen", booking()).await.id();
    let mut other = booking();
    other["omschrijving"] = json!("Tol");
    let second = talk.call("mutatie_toevoegen", other).await.id();
    let done = fake.state.approvals.decide_all(&[first, second], true, 1);
    assert_eq!(done.decided, vec![first, second]);
    while fake.sent().is_empty() {
        tokio::task::yield_now().await;
    }
    let asked = fake.asked.lock().unwrap().len();
    assert_eq!(
        fake.state.approvals.get(first).unwrap().record.status,
        Status::Running
    );
    assert_eq!(
        fake.state.approvals.get(second).unwrap().record.status,
        Status::Running
    );
    fake.go_on.add_permits(1);
    fake.ended(first).await;
    while fake.sent().len() < 2 {
        tokio::task::yield_now().await;
    }
    assert!(
        fake.asked.lock().unwrap()[asked..]
            .iter()
            .filter(|a| a.starts_with("GET"))
            .count()
            >= 3,
        "the second was read after the first ended"
    );
    fake.go_on.add_permits(1);
    assert_eq!(fake.ended(second).await.status, Status::Done);
}

#[test]
fn says_what_differs_and_nothing_when_nothing_does() {
    use crate::approvals::line;
    let shown = Shown {
        title: "Factuur F1".into(),
        lines: vec![line("Regel", "a"), line("Regel", "b"), line("Totaal", "3")],
        danger: false,
        body: json!({"x": 1}),
        also: vec![(
            "de factuur".into(),
            json!({"regels": [{"prijs": 1.5}], "van": null}),
        )],
    };
    assert!(differs(&shown, &shown).is_empty());
    let of = |change: &dyn Fn(&mut Shown)| {
        let mut now = shown.clone();
        change(&mut now);
        let found = differs(&shown, &now);
        assert!(!found.is_empty(), "{now:?} is not what was shown");
        found
            .iter()
            .map(|d| {
                format!(
                    "{}|{}|{}",
                    d.label,
                    d.was.as_deref().unwrap_or("-"),
                    d.now.as_deref().unwrap_or("-")
                )
            })
            .collect::<Vec<_>>()
            .join(";")
    };
    assert_eq!(of(&|n| n.lines[1].value = "c".into()), "Regel|b|c");
    assert_eq!(of(&|n| drop(n.lines.pop())), "Totaal|3|-");
    assert_eq!(of(&|n| n.lines.push(line("Btw", "1"))), "Btw|-|1");
    assert_eq!(
        of(&|n| n.danger = true),
        "Soort|boeken en wijzigen|ingrijpend"
    );
    assert_eq!(of(&|n| n.body["x"] = json!(2)), "Het verzoek, x|1|2");
    assert_eq!(
        of(&|n| n.also[0].1["regels"][0]["prijs"] = json!(1.6)),
        "de factuur, regels, regel 1, prijs|1.5|1.6"
    );
    assert_eq!(
        of(&|n| n.also.clear()),
        "de factuur|{\"regels\":[{\"prijs\":1.5}],\"van\":null}|-"
    );
    // A difference without a value to show is still one.
    of(&|n| drop(n.also[0].1.as_object_mut().unwrap().remove("van")));
    of(&|n| n.lines.swap(0, 2));
}

/// Nothing changes anything at e-Boekhouden but through the gate (`EbMcp::sending`), and every tool whose request
/// does not hold all it does names the rest (`Run::also`).
#[test]
fn every_change_passes_the_gate_and_names_what_its_request_leaves_out() {
    let mut files = vec![std::path::PathBuf::from("src/tools.rs")];
    let mut dirs = vec![std::path::PathBuf::from("src/tools")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if !["tests.rs", "e2e.rs"].contains(&path.file_name().unwrap().to_str().unwrap())
            {
                files.push(path);
            }
        }
    }
    // What needs no more than its words: a request without a body of a tool that shows all there is to it.
    const SAYS_ALL: [&str; 4] = [
        // Shows the file, its folder and where it is linked; its bytes are kept with the proposal.
        "archief_uploaden",
        // Read only after the yes, since opening the period may make an opgave; the words are the arguments.
        "icp_opgave_openen",
        "icp_regel_toevoegen",
        // A kostenplaats is no more than the name it shows.
        "kostenplaats_verwijderen",
    ];
    let mut tools = 0;
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let code = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
        for way in ["api_hub(", "api_send("] {
            for (at, _) in code.match_indices(way) {
                let before: String = code[..at].split_whitespace().rev().take(6).collect();
                assert!(
                    before.contains("sending("),
                    "{}: {way} outside the gate",
                    file.display()
                );
            }
        }
        for part in code.split("const TOOL: &str = \"").skip(1) {
            let tool = part.split('"').next().unwrap();
            if !part.contains(".approve(") {
                continue;
            }
            tools += 1;
            let part = part.split(".await\n    }\n").next().unwrap();
            let bare = part.match_indices("this.change").any(|(at, _)| {
                let call = part[at..].split(".await").next().unwrap();
                call.trim_end()
                    .trim_end_matches(')')
                    .trim_end_matches([',', ' ', '\n'])
                    .ends_with("None")
            });
            let silent = part.contains("body: Value::Null") || bare;
            assert!(
                !silent || part.contains("run.also(") || SAYS_ALL.contains(&tool),
                "{tool} sends a request that says less than it does, and does not name the rest"
            );
        }
    }
    assert!(tools > 90, "the scan finds the tools: {tools}");
}
