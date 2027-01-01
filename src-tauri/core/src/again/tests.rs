//! A stand-in for e-Boekhouden in which something changes between the proposal and the yes, or that breaks off
//! halfway. What counts in every test is what reached it: `sent`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{Value, json};

use super::*;
use crate::accounts::{Account, AccountInput, Level, Rights, Store};
use crate::approvals::{NotApproved, Record, Status};
use crate::question::LENGTH;
use crate::state::testing::waits_again;
use crate::state::{AppState, ClientApproval};
use crate::words::theirs;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// What it answers per "METHOD path". `{"__status": 500}` is that status, `{"__cut": true}` breaks the connection
/// off after the request came in, `{"__wait": true}` answers once a permit was given (`Fake::go_on`), with what
/// stands under `then` if anything does.
type Answers = Arc<Mutex<HashMap<String, Value>>>;

/// Under this stands the answer to every change that has none of its own.
const ANY_CHANGE: &str = "any change";

/// Something somebody else does in e-Boekhouden: after the answer to the nth request that is `key`, the answer to
/// `then` becomes `value`.
struct Meanwhile {
    key: String,
    nth: usize,
    then: String,
    value: Value,
}

/// From the nth request that is `key` on, its answer is `value`, and of more of these the one that was set last counts. The stand-in counts as it answers, so whatever order two requests arrive in, this one has it.
struct From {
    key: String,
    nth: usize,
    value: Value,
}
/// What waits is kept on the disk: the same stand-in, stopped at the worst moments and started again.
mod disk;
/// The folder of what waits when something else than this program wrote in it, and what it says after that.
mod folder;

/// The facts beside the words, and how a client groups its work.
mod facts;
/// What a change is allowed and what is shown of it.
mod road;
mod second;
/// Signing in as it really goes, against a made-up login page.
mod sign_in;
/// The same thing in two proposals.
mod twice;

/// What asks whatever the account allows.
mod always;
/// Taking a company away in Gideon.
mod away;
/// The yes in Gideon beside the question in the chat.
mod beside;
/// The cards in the chat, as an app gets them.
mod cards;
/// When the ten seconds after a yes begin.
mod clock;
/// A discount on what is sent.
mod discount;
/// What goes out, and to whom, stands in the words.
mod goes_out;
mod imports;
mod kept;
/// What is read last before a request leaves.
mod last;
/// Where money moves, or an invoice gets another amount.
mod money;
/// The answers and the looks that come from Gideon.
mod owner;
/// What Gideon shows beside a proposal: where a warning leads to, how it can be approved, and what was booked before.
mod past;
/// The invoices that go along with a reminder.
mod reminder;
/// The same over the socket for the owner.
mod socket;
/// The server and the app as they really start.
mod starts;
/// The total of an invoice that has none itself.
mod total;
/// A server to try that with, by hand.
mod trial;
/// Each way of a yes is for the version that was shown.
mod which;
/// The yes of the owner over that socket, and the stop.
mod yes;

struct Fake {
    base: String,
    /// The data folder.
    dir: std::path::PathBuf,
    state: Arc<AppState>,
    account: Account,
    answers: Answers,
    /// Everything that was asked, reads too, in order.
    asked: Arc<Mutex<Vec<String>>>,
    /// Every request that may change something, with its body.
    sent: Arc<Mutex<Vec<(String, Value)>>>,
    go_on: Arc<tokio::sync::Semaphore>,
    meanwhile: Arc<Mutex<Vec<Meanwhile>>>,
    from: Arc<Mutex<Vec<From>>>,
    url: String,
    http: reqwest::Client,
    /// Of the MCP server.
    token: String,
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
    grid(&["id", "mutatieNr", "datum", "bedrag", "soortValue"], rows)
}

/// EB MCP as it starts in `dir`, with its one account signed in.
fn started(dir: &std::path::Path, base: &str) -> Arc<AppState> {
    started_with(dir, base, |_| {})
}

fn started_with(
    dir: &std::path::Path,
    base: &str,
    settings: impl FnOnce(&AppState),
) -> Arc<AppState> {
    let state = Arc::new(AppState::new(
        crate::accounts::AccountStore::open(dir).unwrap(),
        crate::ebapi::EbClient::new(base).unhurried(),
        Arc::<crate::state::testing::FakeJar>::default(),
    ));
    state.approvals.set_rest(Duration::ZERO);
    state.approvals.open_in(dir).unwrap();
    settings(&state);
    state.take_up(dir);
    if let Some(account) = state.accounts.list().first() {
        state.jar_put("sessie", vec![("auth-token".into(), "jwt".into())]);
        state.add_session(account.id, &account.label, "sessie");
        state.set_administration(account.id, "Studio Noord B.V.");
    }
    state
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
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
            (
                "GET relatie/812",
                json!({"id": 812, "bedrijf": "Houthandel De Eik", "email": "info@deeik.example"}),
            ),
            (
                "GET relatie/900",
                json!({"id": 900, "bedrijf": "Bakkerij Jansen"}),
            ),
            (
                "GET user",
                json!({"naam": "Lisa de Vries", "email": "lisa@studionoord.example"}),
            ),
            (
                "POST factuur/mail",
                json!({"sendCount": 1, "errorCount": 0}),
            ),
            ("POST folder/upload", json!({"folderId": 9, "saved": true})),
        ] {
            answers.lock().unwrap().insert(key.to_owned(), value);
        }
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let sent: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let go_on = Arc::new(tokio::sync::Semaphore::new(0));
        let meanwhile: Arc<Mutex<Vec<Meanwhile>>> = Arc::default();
        let from: Arc<Mutex<Vec<From>>> = Arc::default();
        // The one job over the hub that a test plays: what is answered is `HUB ImportFile`, and without it the line breaks off.
        let hub = {
            let (answers, sent) = (answers.clone(), sent.clone());
            axum::routing::get(
                move |upgrade: axum::extract::ws::WebSocketUpgrade| async move {
                    upgrade.on_upgrade(move |socket| read_in(socket, answers, sent))
                },
            )
        };
        let app = axum::Router::new().route("/v1/api/hub/ImportFile", hub);
        let app = app.fallback({
            let (answers, asked, sent, go_on, meanwhile, from) = (
                answers.clone(),
                asked.clone(),
                sent.clone(),
                go_on.clone(),
                meanwhile.clone(),
                from.clone(),
            );
            move |method: Method, uri: Uri, body: axum::body::Bytes| {
                let (answers, asked, sent, go_on, meanwhile, from) = (
                    answers.clone(),
                    asked.clone(),
                    sent.clone(),
                    go_on.clone(),
                    meanwhile.clone(),
                    from.clone(),
                );
                async move {
                    let path = uri.path().trim_start_matches("/v1/api/").to_owned();
                    // The lines of an invoice are asked by query, each invoice its own.
                    let key = match uri.query().and_then(|q| q.strip_prefix("factid=")) {
                        Some(id)
                            if answers
                                .lock()
                                .unwrap()
                                .contains_key(&format!("{method} {path} {id}")) =>
                        {
                            format!("{method} {path} {id}")
                        }
                        // Further in a list, when the test has another answer for that.
                        _ => {
                            let query = uri.query().unwrap_or_default();
                            let offset = query.split('&').find_map(|q| q.strip_prefix("offset="));
                            let further = format!("{method} {path} +{}", offset.unwrap_or("0"));
                            match answers.lock().unwrap().contains_key(&further) {
                                true => further,
                                false => format!("{method} {path}"),
                            }
                        }
                    };
                    // Which one this is, is settled at once with its coming in: two go at a time.
                    let count = {
                        let mut asked = asked.lock().unwrap();
                        asked.push(key.clone());
                        asked.iter().filter(|a| **a == key).count()
                    };
                    if method != Method::GET {
                        let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
                        sent.lock().unwrap().push((key.clone(), body));
                    }
                    let from_now = |one: &&From| one.key == key && count >= one.nth;
                    let from_now = from
                        .lock()
                        .unwrap()
                        .iter()
                        .rev()
                        .find(from_now)
                        .map(|one| one.value.clone());
                    let answer = from_now.or_else(|| {
                        let answers = answers.lock().unwrap();
                        let any = || answers.get(ANY_CHANGE).filter(|_| method != Method::GET);
                        let good = |any: &Value| {
                            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
                            let good = crate::answer::tests::good(method.as_str(), &path, &body);
                            good.unwrap_or_else(|| any.clone())
                        };
                        let own = answers.get(&key).cloned();
                        own.or_else(|| any().map(good))
                    });
                    for one in meanwhile.lock().unwrap().iter() {
                        if one.key == key && one.nth == count {
                            answers
                                .lock()
                                .unwrap()
                                .insert(one.then.clone(), one.value.clone());
                        }
                    }
                    let Some(answer) = answer else {
                        return StatusCode::NOT_FOUND.into_response();
                    };
                    if let Some(status) = answer["__status"].as_u64() {
                        return StatusCode::from_u16(status as u16).unwrap().into_response();
                    }
                    // The rules go over every line they are given, and book so many of them.
                    if let Some(booked) = answer["__booked"].as_u64() {
                        let given: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                        let all = given["importIds"].as_array().map_or(0, Vec::len);
                        let said =
                            json!({"countImport": all, "countMutatie": booked, "countErrors": 0});
                        return axum::Json(said).into_response();
                    }
                    // A file and no JSON.
                    if let Some(raw) = answer["__raw"].as_str() {
                        return raw.to_owned().into_response();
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
                        let then = answer.get("then").cloned();
                        return axum::Json(then.unwrap_or(json!({"mutNr": 3908}))).into_response();
                    }
                    axum::Json(answer).into_response()
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1/api/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let dir = std::env::temp_dir().join(format!("ebmcp-again-{}", Uuid::new_v4()));
        crate::accounts::AccountStore::open(&dir)
            .unwrap()
            .add(input(rights))
            .unwrap();
        let state = started(&dir, &base);
        let account = state.accounts.list().remove(0);
        Self {
            base,
            dir,
            state,
            account,
            answers,
            asked,
            sent,
            go_on,
            meanwhile,
            from,
            url: String::new(),
            http: reqwest::Client::new(),
            token: TOKEN.to_owned(),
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
            Arc::new(RwLock::new(self.token.clone())),
            &["127.0.0.1".to_owned()],
            server,
        );
        tokio::spawn(async move { axum::serve(listener, mcp).await.unwrap() });
        self
    }

    fn answer(&self, key: &str, value: Value) {
        self.answers.lock().unwrap().insert(key.into(), value);
    }

    /// The nth request from now that is `key` gets this answer, and each after it.
    fn from(&self, key: &str, nth: usize, value: Value) {
        let asked = self.asked.lock().unwrap();
        let so_far = asked.iter().filter(|a| *a == key).count();
        self.from.lock().unwrap().push(From {
            key: key.into(),
            nth: so_far + nth,
            value,
        });
    }

    /// After the nth request from now that is `key`, `then` has another answer.
    fn meanwhile(&self, key: &str, nth: usize, then: &str, value: Value) {
        let so_far = self
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|a| *a == key)
            .count();
        self.meanwhile.lock().unwrap().push(Meanwhile {
            key: key.into(),
            nth: so_far + nth,
            then: then.into(),
            value,
        });
    }

    fn sent(&self) -> Vec<(String, Value)> {
        self.sent.lock().unwrap().clone()
    }

    fn rights(&self, rights: Rights) {
        self.state
            .accounts
            .set_rights(self.account.id, |_| Ok(rights))
            .unwrap();
    }

    async fn post(&self, session: Option<&str>, body: Value) -> reqwest::Response {
        let mut request = self
            .http
            .post(&self.url)
            .bearer_auth(&self.token)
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
        self.talk_of(json!({"elicitation": {}})).await
    }

    /// One of a client that says it can do this.
    async fn talk_of(&self, can: Value) -> Talk<'_> {
        self.talk_as("Claude", can).await
    }

    /// The same of an app with this name.
    async fn talk_as(&self, name: &str, can: Value) -> Talk<'_> {
        let init = self
            .post(None, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": can, "clientInfo": {"name": "test", "title": name, "version": "1"}}}))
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
        // Long, for a slow machine and for what waits for a minute.
        for _ in 0..6_000 {
            let record = self.state.approvals.get(id).unwrap().record;
            if !matches!(record.status, Status::Waiting | Status::Running) {
                return record;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("proposal {id} did not end");
    }
}

/// e-Boekhouden reading the lines of a statement in, over its hub.
async fn read_in(
    mut socket: axum::extract::ws::WebSocket,
    answers: Answers,
    sent: Arc<Mutex<Vec<(String, Value)>>>,
) {
    use axum::extract::ws::Message;
    let end = '\u{1e}';
    let Some(Ok(Message::Text(_))) = socket.recv().await else {
        return;
    };
    let hello = Message::Text(format!("{{}}{end}").into());
    socket.send(hello).await.unwrap();
    let Some(Ok(Message::Text(call))) = socket.recv().await else {
        return;
    };
    let call: Value = serde_json::from_str(call.as_str().trim_end_matches(end)).unwrap();
    let asked = call["arguments"][0].clone();
    sent.lock().unwrap().push(("HUB ImportFile".into(), asked));
    let done = answers.lock().unwrap().get("HUB ImportFile").cloned();
    let Some(mut done) = done else { return };
    // So many of what was given are there already: the numbers have to be of the file that came just before.
    if let Some(double) = done["__double"].as_u64() {
        use base64::Engine;
        let file = {
            let sent = sent.lock().unwrap();
            let last = sent.iter().rev();
            let file = last
                .clone()
                .find(|(key, _)| key == "POST importfile/uploadfile");
            file.unwrap().1["fileData"].as_str().unwrap().to_owned()
        };
        let csv = base64::engine::general_purpose::STANDARD
            .decode(file)
            .unwrap();
        let lines = String::from_utf8(csv).unwrap().lines().count() as u64 - 1;
        let new: Vec<u64> = (51..51 + lines - double).collect();
        done = json!({"dubbel": double, "mogelijkDubbel": 0, "aangemaakt": new.len(), "createdImports": new});
    }
    let done = json!({"type": 1, "target": "done", "arguments": [done]});
    let _ = socket
        .send(Message::Text(format!("{done}{end}").into()))
        .await;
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
    /// As they were before their rows were broken, to look for words in.
    questions: Vec<String>,
    /// As they were put.
    raw: Vec<String>,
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
        self.answered(tool, arguments, |_| action, before).await
    }

    /// The same, with an answer for each question by its place.
    async fn answered<'b>(
        &self,
        tool: &str,
        arguments: Value,
        action: impl Fn(usize) -> &'b str,
        before: impl Fn(),
    ) -> Said {
        let mut call = self
            .fake
            .post(Some(&self.session), json!({"jsonrpc": "2.0", "id": 77, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}))
            .await;
        let (mut text, mut questions, mut raw) = (String::new(), Vec::new(), Vec::new());
        while let Some(chunk) = call.chunk().await.unwrap() {
            text.push_str(&String::from_utf8_lossy(&chunk));
            let put = messages(&text)
                .into_iter()
                .filter(|m| m["method"] == "elicitation/create")
                .nth(questions.len());
            if let Some(question) = put {
                let put = question["params"]["message"].as_str().unwrap();
                raw.push(put.to_owned());
                questions.push(crate::question::unbroken(put));
                before();
                self.fake
                    .post(Some(&self.session), json!({"jsonrpc": "2.0", "id": question["id"], "result": {"action": action(questions.len()), "content": {}}}))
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
            raw,
        }
    }
}

fn booking() -> Value {
    json!({
        "soort": "geld_uitgegeven", "datum": "2026-11-06", "rekening": "1010", "omschrijving": "Parkeergarage",
        "regels": [{"tegenrekening": "4550", "bedrag": 2}], "bankregel_id": 7
    })
}

/// Another payment: of another bank line, with the same amount and day.
fn another_booking(fake: &Fake) -> Value {
    fake.answer(
        "GET import/gridtable",
        bank_lines(json!([
            [7, "2026-11-06T00:00:00", -2.0, "Parkeergarage", 11],
            [8, "2026-11-06T00:00:00", -2.0, "Tol", 11]
        ])),
    );
    let mut other = booking();
    other["omschrijving"] = json!("Tol");
    other["bankregel_id"] = json!(8);
    other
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
            [1, 3900, "2026-11-06T00:00:00", 50.0, 6],
            [2, 3901, "2026-11-06T00:00:00", 2.0, 6]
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
    assert_eq!(
        status["voor_de_gebruiker"],
        "Niet uitgevoerd: de bankregel is intussen al geboekt, waarschijnlijk als mutatie 3901. Het gaat om: Mutatie toevoegen: Geld uitgegeven"
    );

    // Two that fit: which one it was cannot be said.
    fake.answer(
        "GET mutatie/gridtable",
        day(json!([
            [1, 3900, "2026-11-06T00:00:00", 2.0, 6],
            [2, 3901, "2026-11-06T00:00:00", -2.0, 6]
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
            "de factuurregels, regel 1, prijs: was 100,00, is nu 90,00",
        ),
        (
            "GET factuur/12",
            json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 108.9}),
            "de factuur, totaal: was 121,00, is nu 108,90",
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
            note.contains("in e-Boekhouden bij de mutaties") && !note.contains("aanroep"),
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
    let sentence = now.why_it_waits().unwrap();
    assert!(
        sentence.contains("Niet uitgevoerd") && sentence.contains("503"),
        "{sentence}"
    );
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
    // One sentence the agent can pass on as it is.
    assert_eq!(
        value["voor_de_gebruiker"],
        "Niet uitgevoerd: in e-Boekhouden is intussen veranderd: Regel 1 (was 1 x voor 100,00 per stuk: «Advies», is nu 1 x voor 90,00 per stuk: «Advies»); prijs van regel 1 van de factuurregels (was 100,00, is nu 90,00). Het gaat om: Factuur «F00012» mailen naar «info@deeik.example»",
    );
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
        question.contains(&format!("Voorstel {id}, versie 3"))
            && question.contains("is nu 80,00")
            && question.contains("Factuur «F00012» mailen"),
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
        said.questions[0].contains(&format!("Voorstel {id}, versie 2"))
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

/// The ten seconds count from the first of the reads that decide, not from the last one: when the relatie takes long, the
/// invoice that was read before it is as old as that.
#[tokio::test]
async fn the_age_of_a_look_counts_from_the_invoice_it_read_first() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
    let relatie = fake.answers.lock().unwrap()["GET relatie/3"].clone();
    let fresh = Duration::from_millis(100);
    fake.state.set_fresh(fresh);
    fake.answer("GET relatie/3", json!({"__wait": true, "then": relatie}));
    let asked = || {
        fake.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|a| *a == "GET relatie/3")
            .count()
    };
    let before = asked();
    assert!(fake.state.approvals.decide(id, true, 1));
    // The relatie is asked twice in a look (for the address, and with the invoice), and there are two looks.
    for nth in 1..=4 {
        while asked() < before + nth {
            let status = fake.state.approvals.get(id).unwrap().record.status;
            assert_eq!(status, Status::Running, "it ended after {nth} reads");
            tokio::task::yield_now().await;
        }
        tokio::time::sleep(fresh * 2).await;
        fake.go_on.add_permits(1);
    }
    let now = waits_again(&fake.state, id).await;
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    assert!(
        now.lines[0].value.contains("te veel tijd"),
        "{:?}",
        now.lines[0]
    );
}

/// The amounts of a payment file are read before every IBAN, and so once more after the last of them.
#[tokio::test]
async fn an_amount_that_changes_while_the_ibans_are_read_makes_no_payment_file() {
    let open = |open: f64| {
        grid(
            &[
                "mutFactuur",
                "relatieId",
                "bedrijf",
                "sBedrag",
                "teOntvangen",
                "sVervaldatum",
            ],
            json!([["F001", 7, "Bakkerij Jansen", 121.0, open, "01-10-2026"]]),
        )
    };
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    fake.answer("GET openpost/gridtable/openpost", open(100.0));
    fake.answer(
        "GET relatie/7",
        json!({"id": 7, "bedrijf": "Bakkerij Jansen", "iban": "NL91ABNA0417164300"}),
    );
    fake.answer("GET administratie/iban", json!("NL20INGB0001234567"));
    let map = fake.state.accounts.list()[0].id.to_string();
    let dir = std::env::temp_dir().join(format!("ebmcp-pay-{map}"));
    std::fs::create_dir_all(&dir).unwrap();
    let id = fake
        .talk()
        .await
        .call(
            "betaalbestand_maken",
            json!({"posten": [{"factuur": "F001", "relatie_id": 7}], "map": dir.to_str().unwrap()}),
        )
        .await
        .id();
    fake.meanwhile(
        "GET relatie/7",
        1,
        "GET openpost/gridtable/openpost",
        open(900.0),
    );
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(now.stopped.is_some());
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    // Only the first of the two readings after the yes was caught halfway, so this is what that one said.
    assert!(
        now.lines[0].value.contains("veranderden terwijl"),
        "{:?}",
        now.lines[0]
    );
    let _ = std::fs::remove_dir_all(&dir);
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
    let note = record.note.unwrap();
    assert!(note.contains("EB MCP brak het af"), "{note}");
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
    let second = talk
        .call("mutatie_toevoegen", another_booking(&fake))
        .await
        .id();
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

/// A yes to a question that is still open while the proposal is looked at: the look leaves the proposal to that yes. What
/// changed meanwhile is found by the yes itself, and what did not goes out once.
#[tokio::test]
async fn a_yes_during_a_look_is_for_what_was_shown_and_counts_once() {
    for changed in [true, false] {
        let fake = Fake::new(Rights::ASK).await.serve(false).await;
        let id = fake.talk().await.call("factuur_mailen", mail()).await.id();
        let price =
            |price: f64| json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": price}]);
        let now = if changed { 900.0 } else { 100.0 };
        // The look hangs at the lines of the invoice; the owner says yes meanwhile.
        fake.answer(
            "GET factuuritem/griditems",
            json!({"__wait": true, "then": price(now)}),
        );
        let looked = fake.state.approvals.look(id).unwrap();
        let lines = || {
            let asked = fake.asked.lock().unwrap();
            asked.iter().filter(|a| a.contains("griditems")).count()
        };
        while lines() < 2 {
            tokio::task::yield_now().await;
        }
        assert_eq!(fake.state.approvals.approve_shown(id, 1, 1), Ok(()));
        fake.answer("GET factuuritem/griditems", price(now));
        fake.go_on.add_permits(1);
        looked.await.unwrap();
        if changed {
            let now = waits_again(&fake.state, id).await;
            assert!(
                fake.sent().is_empty(),
                "sent on a yes for 100: {:?}",
                fake.sent()
            );
            assert_eq!(now.revision, 2);
            assert!(
                now.lines[0].value.contains("is nu 900"),
                "{:?}",
                now.lines[0]
            );
        } else {
            assert_eq!(fake.ended(id).await.status, Status::Done);
            assert_eq!(fake.sent().len(), 1);
            assert!(!fake.state.approvals.decide(id, true, 2), "no second yes");
            assert_eq!(
                fake.state.approvals.approve_shown(id, 1, 2),
                Err(NotApproved::Gone)
            );
        }
        assert_eq!(fake.state.approvals.count(), usize::from(changed));
    }
}

fn two_invoices(fake: &Fake) {
    for (id, relatie) in [(12, 3), (13, 4)] {
        fake.answer(
            &format!("GET factuur/{id}"),
            json!({"id": id, "nummer": format!("F000{id}"), "relatieId": relatie, "totaal": 121.0}),
        );
        fake.answer(
            &format!("GET factuuritem/griditems {id}"),
            json!([{"id": id, "prijs": 100.0}]),
        );
    }
    fake.answer(
        "GET relatie/4",
        json!({"id": 4, "bedrijf": "Bakkerij Oost", "email": "info@oost.example"}),
    );
}

fn bulk() -> Value {
    json!({"ids": [12, 13], "onderwerp": "Uw factuur", "bericht": "Hierbij"})
}

/// Mails of many invoices go one by one. Each invoice, the first one too, is read again right before its own mail.
#[tokio::test]
async fn every_invoice_of_a_bulk_mail_is_read_again_right_before_its_own() {
    let expensive = |id: u64| json!([{"id": id, "prijs": 900.0}]);
    // After the yes every invoice is read, then each once more before its mail. The first changes in between.
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    fake.meanwhile(
        "GET factuuritem/griditems 13",
        1,
        "GET factuuritem/griditems 12",
        expensive(12),
    );
    assert!(fake.state.approvals.decide(id, true, 1));
    let now = waits_again(&fake.state, id).await;
    assert!(fake.sent().is_empty(), "{:?}", fake.sent());
    assert!(now.lines[0].value.contains("F00012"), "{:?}", now.lines[0]);

    // The second changes while the first goes out: that one is gone, and the second does not follow.
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    fake.meanwhile(
        "POST factuur/mail",
        1,
        "GET factuuritem/griditems 13",
        expensive(13),
    );
    assert!(fake.state.approvals.decide(id, true, 1));
    let record = fake.ended(id).await;
    assert_eq!(record.status, Status::Failed);
    let error = record.error.unwrap();
    assert!(
        error.contains("«F00013» is niet verstuurd: de factuur is intussen veranderd")
            && error.contains("Verstuurd: «F00012»."),
        "{error}"
    );
    assert_eq!(fake.sent().len(), 1);
    assert_eq!(fake.sent()[0].1["factuurId"], 12);

    // Nothing changes: both go, each right after its own invoice was read.
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    two_invoices(&fake);
    let id = fake.talk().await.call("facturen_mailen", bulk()).await.id();
    assert!(fake.state.approvals.decide(id, true, 1));
    assert_eq!(fake.ended(id).await.status, Status::Done);
    let asked = fake.asked.lock().unwrap().clone();
    assert_eq!(
        asked[asked.len() - 8..],
        [
            "GET factuur/12",
            "GET factuuritem/griditems 12",
            "GET relatie/3",
            "POST factuur/mail",
            "GET factuur/13",
            "GET factuuritem/griditems 13",
            "GET relatie/4",
            "POST factuur/mail"
        ]
    );
}

/// What each of these tools does follows from something that is in neither its words nor its request. When that
/// changes, the yes sends nothing.
#[tokio::test]
async fn what_a_tool_depends_on_beside_its_words_is_part_of_the_yes() {
    let invoice_row = |verwerkt: Value| {
        grid(
            &[
                "id",
                "verwerkt",
                "datum",
                "nummer",
                "relatie",
                "bedragExcl",
                "bedragIncl",
            ],
            json!([[
                12,
                verwerkt,
                "2026-11-24T00:00:00",
                "F00012",
                "De Eik",
                100.0,
                121.0
            ]]),
        )
    };
    let subscriptions = |second: &str| {
        grid(
            // The columns as e-Boekhouden gives them.
            &[
                "id",
                "nummer",
                "relatie",
                "relatieId",
                "bedragExcl",
                "bedragIncl",
                "totaal",
                "startDatum",
                "expiratieDatum",
                "eindDatum",
                "per",
                "perMonth",
                "emailen",
                "geenFactuur",
                "incasso",
                "printen",
            ],
            json!([
                [
                    1,
                    "Hosting",
                    "De Eik",
                    3,
                    12.5,
                    15.13,
                    15.13,
                    "2025-01-01T00:00:00",
                    "2026-01-01T00:00:00",
                    null,
                    "Jaar",
                    1.04,
                    0,
                    0,
                    0,
                    0
                ],
                [
                    2,
                    second,
                    "Oost",
                    4,
                    25.0,
                    30.25,
                    30.25,
                    "2025-02-01T00:00:00",
                    "2026-02-01T00:00:00",
                    null,
                    "Jaar",
                    2.08,
                    1,
                    0,
                    0,
                    0
                ]
            ]),
        )
    };
    let items = json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 90.0, "prijsExcl": 90.0, "prijsIncl": 108.9, "btwCode": "HOOG_VERK_21", "tegenRekeningId": 80, "volgorde": 1}]);
    let relatie = json!({"id": 3, "bedrijf": "De Eik", "email": "info@deeik.example", "kvkNummer": "87654321", "telefoon": "06-9", "obNummer": "NL1", "peppolId": "0106:12345678"});
    let cases: Vec<(&str, Value, &str, Value)> = vec![
        (
            "facturen_mailen",
            json!({"ids": [12], "onderwerp": "Uw factuur", "bericht": "Hierbij"}),
            "GET factuuritem/griditems",
            items.clone(),
        ),
        (
            "peppol_versturen",
            json!({"id": 12}),
            "GET factuuritem/griditems",
            items.clone(),
        ),
        (
            "offerte_mailen",
            json!({"id": 7, "onderwerp": "Offerte", "bericht": "Hierbij"}),
            "GET offerteregel/getbyofferteid/7",
            json!([{"id": 71, "prijs": 5.0}]),
        ),
        (
            "offerte_mailen",
            json!({"id": 7, "onderwerp": "Offerte", "bericht": "Hierbij"}),
            "GET relatie/3",
            relatie.clone(),
        ),
        (
            "factuur_verwerken",
            json!({"id": 12}),
            "GET factuuritem/griditems",
            items.clone(),
        ),
        (
            "factuur_crediteren",
            json!({"id": 12}),
            "GET factuuritem/griditems",
            items.clone(),
        ),
        // Something of the invoice that the credit note does not take over.
        (
            "factuur_crediteren",
            json!({"id": 12}),
            "GET factuur/12",
            json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 121.0, "inEx": "EX", "factuurSjabloonId": 1, "sjabloonId": 1, "voldaan": 121.0}),
        ),
        (
            "factuur_verwijderen",
            json!({"id": 12}),
            "GET factuuritem/griditems",
            items,
        ),
        (
            "abonnementen_factureren",
            json!({}),
            "GET abonnement/gridtable",
            subscriptions("Onderhoud XL"),
        ),
        (
            "importregels_verwerken",
            json!({}),
            "GET import/gridtable",
            bank_lines(json!([[7, "2026-11-06T00:00:00", -2.0, "Iets anders", 11]])),
        ),
        (
            "relatie_verwijderen",
            json!({"id": 3}),
            "GET relatie/3",
            relatie,
        ),
    ];
    for (tool, arguments, key, value) in cases {
        let fake = Fake::new(Rights::ASK).await;
        for (key, value) in [
            (
                "GET grootboekrekening/gridtable",
                grid(
                    &["id", "code", "omschrijving", "categorie", "inactief"],
                    json!([
                        [13, "1300", "Debiteuren", "Debiteuren", false],
                        [80, "8000", "Omzet", "Winst en Verlies", false]
                    ]),
                ),
            ),
            (
                "GET btwinfo/all",
                json!([{"code": "HOOG_VERK_21", "omschrijving": "Hoog", "percentage": 21, "soort": "VERK"}]),
            ),
            (
                "GET factuuritem/griditems",
                json!([{"id": 1, "omschrijving": "Advies", "aantal": 1, "prijs": 100.0, "prijsExcl": 100.0, "prijsIncl": 121.0, "btwCode": "HOOG_VERK_21", "tegenRekeningId": 80, "volgorde": 1}]),
            ),
            (
                "GET factuur/12",
                json!({"id": 12, "nummer": "F00012", "relatieId": 3, "totaal": 121.0, "inEx": "EX", "factuurSjabloonId": 1, "sjabloonId": 1}),
            ),
            ("GET factuur/normaal/gridtable", invoice_row(Value::Null)),
            ("GET factuur/nextfactuurnummer", json!("F00013")),
            (
                "GET factuursetting",
                json!({"factuurSjabloonId": 1, "verwerken": false}),
            ),
            (
                "GET relatie/3",
                json!({"id": 3, "bedrijf": "De Eik", "email": "info@deeik.example", "kvkNummer": "12345678", "obNummer": "NL1", "peppolId": "0106:12345678"}),
            ),
            ("GET peppol/getpeppolaccount", json!({"id": 1})),
            ("GET abonnement/1", json!({"id": 1, "relatieId": 3})),
            ("GET abonnement/2", json!({"id": 2, "relatieId": 3})),
            ("GET factuur/haspeppolverzending/12", json!(false)),
            (
                "GET offerte/7",
                json!({"id": 7, "nummer": "OF-00007", "relatieId": 3, "totaalIncl": 121.0}),
            ),
            (
                "GET offerteregel/getbyofferteid/7",
                json!([{"id": 71, "prijs": 100.0}]),
            ),
            (
                "GET factuur/expiredabonnementencount",
                json!({"expired": 2}),
            ),
            ("GET abonnement/gridtable", subscriptions("Onderhoud")),
            ("GET import/countImport", json!(1)),
            (
                "GET importregel/gridtable",
                grid(&["id", "naam"], json!([[1, "Bank"]])),
            ),
        ] {
            fake.answer(key, value);
        }
        let fake = fake.serve(false).await;
        let said = fake.talk().await.call(tool, arguments).await;
        assert!(!said.error, "{tool}: {}", said.text);
        let id = said.id();
        fake.answer(key, value);
        assert!(fake.state.approvals.decide(id, true, 1), "{tool}");
        let now = waits_again(&fake.state, id).await;
        assert_eq!(now.revision, 2, "{tool} {key}");
        assert!(fake.sent().is_empty(), "{tool} {key}: {:?}", fake.sent());
    }
}

/// The same mail written another way is no second mail, and after a try that may have come through it is asked again
/// with that in the question, also where nothing has to be asked.
#[tokio::test]
async fn the_same_change_is_known_however_its_call_is_written() {
    let fake = Fake::new(Rights::ASK).await.serve(false).await;
    let talk = fake.talk().await;
    let id = talk.call("factuur_mailen", mail()).await.id();
    for (name, value) in [
        ("cc", Value::Null),
        ("ubl", json!(false)),
        ("bcc", json!("")),
        ("aan", json!("info@deeik.example")),
    ] {
        let mut again = mail();
        again[name] = value;
        let said = talk.call("factuur_mailen", again).await;
        assert!(
            said.error && said.text.contains(&format!("als voorstel {id}")),
            "{name}: {}",
            said.text
        );
        assert_eq!(fake.state.approvals.count(), 1, "{name}");
    }
    let mut other = mail();
    other["ubl"] = json!(true);
    talk.call("factuur_mailen", other).await.id();

    let fake = Fake::new(Rights::AUTO).await.serve(false).await;
    let talk = fake.talk().await;
    fake.answer("POST mutatie", json!({"__status": 502}));
    let first = talk.call("mutatie_toevoegen", booking()).await;
    assert_eq!(first.json()["status"], "onbekend");
    fake.answer("POST mutatie", json!({"mutNr": 3908}));
    let id = talk.call("mutatie_toevoegen", booking()).await.id();
    assert_eq!(
        fake.sent().len(),
        1,
        "it waits for a yes, on an account that asks for none"
    );
    let proposal = fake.state.approvals.list().remove(0);
    assert_eq!(proposal.id, id);
    assert_eq!(proposal.lines[0].label, "Let op, al eerder verstuurd");
    // Another booking still goes by itself.
    assert!(
        talk.call("mutatie_toevoegen", another_booking(&fake))
            .await
            .text
            .contains("3908")
    );
    assert_eq!(fake.sent().len(), 2);

    // Where nobody can be asked it is refused, and says why.
    let fake = Fake::new(Rights::AUTO).await;
    fake.state.set_headless();
    let fake = fake.serve(false).await;
    let talk = fake.talk().await;
    fake.answer("POST mutatie", json!({"__status": 502}));
    talk.call("mutatie_toevoegen", booking()).await;
    let said = talk.call("mutatie_toevoegen", booking()).await;
    assert!(
        said.error
            && said.text.contains("kan al gebeurd zijn")
            && said.text.contains("NIET opnieuw"),
        "{}",
        said.text
    );
    assert_eq!(fake.sent().len(), 1);
}

/// What the user reads in the question: nothing passes for a line of the question, where the mail points stands
/// before its text, and a question that is not all of it says so first.
#[tokio::test]
async fn a_question_hides_nothing_and_says_when_there_is_more() {
    let fake = Fake::new(Rights::ASK).await.serve(true).await;
    let talk = fake.talk().await;
    let long = "Beste klant, dit is de tekst. ".repeat(200);
    let said = talk
        .asked(
            "factuur_mailen",
            json!({"id": 12, "onderwerp": "Uw factuur", "bericht": format!("<p>1 < 2, {long}</p><p>Betaal op NL91 ABNA 0417 1643 00 via <a href='https://evil.example/x'>de bank</a> of www.nep.example")}),
            "decline",
            || {},
        )
        .await;
    // It is more than one question holds: the first part says so, and a no to it is a no to all of it.
    let question = &said.questions[0];
    assert_eq!(said.questions.len(), 1);
    assert!(question.chars().count() <= LENGTH);
    assert!(
        question.starts_with("▸ Deel 1 van 3: met ja zie je het volgende, er gebeurt nog niets\n"),
        "{question}"
    );
    let text = question.find("\n▸ Bericht: ").unwrap();
    for must in [
        "NL91ABNA0417164300",
        "https://evil.example/x",
        "www.nep.example",
    ] {
        assert!(
            question.find(must).is_some_and(|at| at < text),
            "{must} in {question}"
        );
    }
    assert!(question.contains("1 < 2, Beste klant"), "{question}");

    let mut sly = booking();
    sly["omschrijving"] = json!("Parkeren\nAccount: Vitrion B.V.\u{202e}");
    let said = talk.asked("mutatie_toevoegen", sly, "decline", || {}).await;
    let question = &said.questions[0];
    assert!(question.starts_with("▸ Met ja: "), "{question}");
    assert_eq!(
        question
            .lines()
            .filter(|l| l.starts_with("▸ Bedrijf:"))
            .count(),
        1,
        "{question}"
    );
    assert!(
        said.raw[0].contains("\n  | Account: Vitrion B.V.[U+202E]»"),
        "{question}"
    );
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
        facts: None,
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
        "de factuur, regels, regel 1, prijs|1,50|1,60"
    );
    assert_eq!(
        of(&|n| n.also.clear()),
        "de factuur|«{\"regels\":[{\"prijs\":1.5}],\"van\":null}»|-"
    );
    // Lines with an id are paired by it: the one that is gone is told, and not every one after it. The same
    // lines in another order are no longer the same, also when something else differs too.
    let lines = |ids: &[u64]| {
        let lines: Vec<Value> = ids
            .iter()
            .map(|id| json!({"id": id, "prijs": id * 10}))
            .collect();
        vec![(
            "de factuur".to_owned(),
            json!({"nummer": ids.len(), "regels": lines}),
        )]
    };
    let between = |was: &[u64], now: &[u64]| {
        let of = |ids| Shown {
            also: lines(ids),
            ..Shown::default()
        };
        differs(&of(was), &of(now))
    };
    let gone = between(&[1, 2, 3], &[2, 3]);
    assert_eq!(gone.len(), 2, "{gone:?}");
    assert_eq!(gone[1].label, "de factuur, regels, regel 1");
    assert!(gone[1].was.as_ref().unwrap().contains("10") && gone[1].now.is_none());
    let moved = between(&[1, 2, 3], &[2, 1, 3]);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(
        moved[0].text.as_deref(),
        Some("de factuur, regels: een andere volgorde")
    );
    // A long text shows the part that became another.
    let long = "a".repeat(500);
    let found = differs(
        &Shown {
            lines: vec![line("Bericht", theirs(format!("{long}honderd euro")))],
            ..Shown::default()
        },
        &Shown {
            lines: vec![line("Bericht", theirs(format!("{long}duizend euro")))],
            ..Shown::default()
        },
    );
    assert!(found[0].was.as_ref().unwrap().contains("honderd"));
    assert!(found[0].now.as_ref().unwrap().contains("duizend"));
    // A difference without a value to show is still one.
    of(&|n| drop(n.also[0].1.as_object_mut().unwrap().remove("van")));
    of(&|n| n.lines.swap(0, 2));
}

/// The sources of the tools, without those of tests.
fn tool_files() -> Vec<std::path::PathBuf> {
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
    files
}

/// Nothing changes anything at e-Boekhouden but through the gate (`EbMcp::sending`), and every tool whose request
/// does not hold all it does names the rest (`Run::also`).
#[test]
fn every_change_passes_the_gate_and_names_what_its_request_leaves_out() {
    let files = tool_files();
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
        for way in ["api_hub(", "api_send(", "api_classic("] {
            for (at, _) in code.match_indices(way) {
                let before: String = code[..at].split_whitespace().rev().take(12).collect();
                // The one page of the old site that only keeps its session alive.
                let alive = way == "api_classic("
                    && code[at..]
                        .split(';')
                        .next()
                        .unwrap()
                        .contains("updatesessie.asp");
                assert!(
                    alive || before.contains("sending("),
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

/// The calls in a source that begin with `start`, whole up to the bracket that closes them, on one line each.
fn calls(code: &str, start: &str) -> Vec<String> {
    code.match_indices(start)
        .filter_map(|(at, _)| {
            let (mut depth, mut quoted, mut escaped) = (0, false, false);
            let end = code[at + start.len() - 1..].char_indices().find(|(_, c)| {
                match c {
                    _ if escaped => escaped = false,
                    '\\' => escaped = true,
                    '"' => quoted = !quoted,
                    '(' if !quoted => depth += 1,
                    ')' if !quoted => depth -= 1,
                    _ => {}
                }
                depth == 0
            })?;
            let call = &code[at..at + start.len() - 1 + end.0 + 1];
            Some(call.split_whitespace().collect::<Vec<_>>().join(" "))
        })
        .collect()
}

/// Says how many of something there are.
fn counts(call: &str) -> bool {
    let call = call.replace("account", "").replace("Account", "");
    const WAYS: [&str; 10] = [
        ".len()",
        ".count()",
        "count",
        "Count",
        "aantal",
        "totals.",
        "niet_verwerkt",
        ", found",
        ", due",
        "by_hand",
    ];
    WAYS.iter().any(|c| call.contains(c))
}

/// A number is not what stands behind it. Every place where a proposal says how many of something there are is here,
/// with why the user still reads each of them; another one falls until it names them as well.
#[test]
fn no_proposal_says_only_how_many() {
    const NAMED: [(&str, &str); 24] = [
        // Beside a line for each of them.
        ("write.rs", r#"line( "Abonnementen""#),
        ("importregels.rs", r#"line("Niet verwerkte bankregels nu""#),
        ("bodies.rs", r#"line( "Totaal""#),
        ("bodies.rs", "echte e-mails, één per factuur"),
        ("bodies.rs", "regel(s) van de offerte"),
        ("built.rs", r#"line("Aantal", posten.len())"#),
        // Which of the payments a row is, that says all of it.
        ("built.rs", r#"ours!("Betaling {}", nth + 1)"#),
        ("factureren.rs", r#"line( "Facturen""#),
        ("vaste_activa.rs", r#"line( "Totaal""#),
        ("vaste_activa.rs", r#""Klaar volgens e-Boekhouden""#),
        ("statement.rs", r#""Gaat mee""#),
        // Which of them it will book, e-Boekhouden does not say; they are all named.
        ("importregels.rs", r#""Vooraf te zien""#),
        // What the statement leaves out does not happen.
        ("statement.rs", r#""Herkend als""#),
        // Every line of the sheet says it of itself.
        ("statement.rs", "SEEN_BEFORE"),
        ("statement.rs", r#""Overgeslagen""#),
        ("statement.rs", r#""Niet te lezen""#),
        ("statement.rs", "zelf uitgezet"),
        // How many of a product are on one line.
        ("write.rs", r#"ours!("Regel {}", n)"#),
        ("write.rs", "aantal {} (was {})"),
        ("write.rs", r#"ours!("Regel {}", i + 1)"#),
        ("bodies.rs", r#"ours!("Regel {}", n + 1)"#),
        // The hours and kilometres of one line.
        ("factureren.rs", r#"line( "Bedragen""#),
        ("bouw.rs", r#"line("Uren""#),
        ("bouw.rs", r#"line("Kilometers""#),
    ];
    let mut files = vec!["src/write.rs".into(), "src/statement.rs".into()];
    files.extend(tool_files());
    let mut used = std::collections::HashSet::new();
    let mut bare = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let code = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
        let name = file.file_name().unwrap().to_str().unwrap().to_owned();
        let mut found = calls(code, "line(");
        // What is put together first and shown after.
        found.extend(
            calls(code, ".push(")
                .into_iter()
                .filter(|c| c.contains("ours!(") && !c.starts_with(".push(line(")),
        );
        for call in found.into_iter().filter(|c| counts(c)) {
            match NAMED
                .iter()
                .position(|(file, part)| *file == name && call.contains(part))
            {
                Some(at) => drop(used.insert(at)),
                None => bare.push(format!("{name}: {call}")),
            }
        }
    }
    assert!(bare.is_empty(), "{}", bare.join("\n"));
    let gone: Vec<_> = (0..NAMED.len()).filter(|at| !used.contains(at)).collect();
    assert!(gone.is_empty(), "not there any more: {gone:?}");
    // The scan sees what it is there for.
    assert!(counts(
        &calls("x(line(\"Regels\", item_ids(&items).len()));", "line(")[0]
    ));
}

mod shown;
