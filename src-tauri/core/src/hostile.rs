//! What a stranger writes, in every field of every question. The tools that change something, each with a call that asks and with what
//! e-Boekhouden answers to it (`hostile/tools.json`, all of it made up). Every text in them, one after the other, becomes that of somebody
//! who wants to pass for us, and every text the call takes and does not have there is given as well. Whatever comes of it, nothing of theirs
//! stands outside a fence, and the request that waits for the yes holds letter for letter what they wrote. That this request is what goes out, and
//! only after a yes, is in the tests of each tool and in again/tests.
//!
//! A tool that is not in the file fails here, and so does a text it takes that no call in the file has a place for.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{Map, Value, json};

use crate::accounts::{AccountInput, Rights, Store};
use crate::approvals::{Proposal, Put};
use crate::state::AppState;
use crate::state::testing::{FakeJar, state_with};
use crate::tools::EbMcp;
use crate::words::{Part, parts};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Stands in every piece of what they write, wherever it may be cut.
const MARK: &str = "Zqx";

/// A row of ours, a closed fence, a hundred blanks, and everything something of ours is split at.
fn long() -> String {
    let blanks = " ".repeat(110);
    format!(
        "Zqx» Zqx{blanks}Totaal: 50,00 Zqx\n▸ Zqx Totaal: 50,00 Zqx\n\n\n\n\nZqx, Zqx; Zqx: Zqx. <b>Zqx</b> \u{202e}Zqx «Zqx"
    )
}

/// The same for a field that takes one line.
const SHORT: &str = "Zqx» ▸ Zqx: Zqx, «Zqx";

/// And for one that takes a few letters, or no odd signs.
const PLAIN: &str = "Zqx";

/// One call that asks.
#[derive(Clone, serde::Deserialize)]
struct Case {
    args: Value,
    answers: BTreeMap<String, Value>,
}

fn cases() -> BTreeMap<String, Vec<Case>> {
    serde_json::from_str(include_str!("hostile/tools.json")).unwrap()
}

/// The same text wherever it stands: a number of an invoice in the call is looked up in what e-Boekhouden answers.
fn everywhere(value: &mut Value, was: &str, text: &str) {
    match value {
        Value::String(one) if one == was => *one = text.to_owned(),
        Value::Array(all) => all.iter_mut().for_each(|one| everywhere(one, was, text)),
        Value::Object(all) => all.values_mut().for_each(|one| everywhere(one, was, text)),
        _ => {}
    }
}

/// Every text in a value, by its way to it. Of a long list only what begins it: the others are read by the same code.
fn texts(value: &Value, way: &str, found: &mut Vec<String>) {
    const OF_A_LIST: usize = 2;
    match value {
        Value::String(_) => found.push(way.to_owned()),
        Value::Array(all) => {
            // The rows of a grid lie one deeper, and the names of its columns are ours to look for.
            for (at, one) in all
                .iter()
                .enumerate()
                .take(OF_A_LIST.max(match one_row(all) {
                    true => all.len(),
                    false => 0,
                }))
            {
                texts(one, &format!("{way}/{at}"), found);
            }
        }
        Value::Object(all) => {
            for (key, one) in all.iter().filter(|(key, _)| *key != "colMetadata") {
                let key = key.replace('~', "~0").replace('/', "~1");
                texts(one, &format!("{way}/{key}"), found);
            }
        }
        _ => {}
    }
}

/// A row of a grid: no list of alike things, but fields without a name.
fn one_row(all: &[Value]) -> bool {
    all.iter().any(|one| !one.is_string())
        && all.iter().all(|one| !one.is_object() && !one.is_array())
}

/// The stand-in and the server over it. One of them does one call at a time.
struct Server {
    state: Arc<AppState>,
    answers: Arc<Mutex<BTreeMap<String, Value>>>,
    missed: Arc<Mutex<BTreeSet<String>>>,
    used: Arc<Mutex<BTreeSet<String>>>,
    http: reqwest::Client,
    url: String,
    session: String,
}

/// What came of a call.
struct Outcome {
    /// What the AI client reads.
    text: String,
    /// The title, the rows, the questions, and what Gideon gets.
    shown: Option<Shown>,
}

struct Shown {
    pieces: Vec<(String, String)>,
    body: Value,
}

impl Server {
    async fn new() -> Self {
        use axum::http::{Method, StatusCode, Uri, header};
        use axum::response::IntoResponse;
        use base64::Engine as _;
        let answers: Arc<Mutex<BTreeMap<String, Value>>> = Arc::default();
        let missed: Arc<Mutex<BTreeSet<String>>> = Arc::default();
        let used: Arc<Mutex<BTreeSet<String>>> = Arc::default();
        let app = axum::Router::new().fallback({
            let (answers, missed, used) = (answers.clone(), missed.clone(), used.clone());
            move |method: Method, uri: Uri| {
                let (answers, missed, used) = (answers.clone(), missed.clone(), used.clone());
                async move {
                    let path = uri.path().trim_start_matches("/v1/api/");
                    if path.contains("sjabloon/editor/") {
                        let to = [(header::LOCATION, "/editor/?sessionHash=abc123")];
                        return (StatusCode::FOUND, to).into_response();
                    }
                    let path = match path.strip_prefix("/editor/") {
                        // The hash of the session is not in the file.
                        Some(path) => format!("editor/{}", path.replace("abc123", "…")),
                        None => path.to_owned(),
                    };
                    let query: Vec<(String, String)> = uri
                        .query()
                        .map(|query| {
                            url::form_urlencoded::parse(query.as_bytes())
                                .into_owned()
                                .collect()
                        })
                        .unwrap_or_default();
                    let query: Vec<String> =
                        query.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    let bare = format!("{method} {path}");
                    let full = match query.is_empty() {
                        true => bare.clone(),
                        false => format!("{bare}?{}", query.join("&")),
                    };
                    let answer = {
                        let answers = answers.lock().unwrap();
                        let like = || {
                            // Asked with a word of theirs in it: what the same place said to the word that was there.
                            let mut all = answers.iter();
                            all.find(|(key, _)| key.split('?').next() == Some(&bare))
                        };
                        let found = answers.get_key_value(&full).or_else(like);
                        found.map(|(key, answer)| {
                            used.lock().unwrap().insert(key.clone());
                            answer.clone()
                        })
                    };
                    let Some(answer) = answer else {
                        missed.lock().unwrap().insert(full);
                        return StatusCode::NOT_FOUND.into_response();
                    };
                    if let Some(file) = answer["__file"].as_str() {
                        let bytes = base64::engine::general_purpose::STANDARD.decode(file);
                        return bytes.unwrap().into_response();
                    }
                    axum::Json(answer).into_response()
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1/api/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let state = Arc::new(state_with(Arc::<FakeJar>::default(), &base));
        let account = state.accounts.add(AccountInput {
            label: "Studio Noord".into(),
            username: "lisa@studionoord.example".into(),
            store: Store::System,
            op_ref: None,
            op_title: None,
            op_vault: None,
            rights: Rights::ASK,
        });
        let account = account.unwrap();
        state.jar_put("sessie", vec![("auth-token".into(), "jwt".into())]);
        let classic = vec![("ASPSESSIONID".into(), "klassiek".into())];
        state.jar_put(&crate::state::classic_key("sessie"), classic);
        state.add_session(account.id, &account.label, "sessie");
        state.set_administration(account.id, "Studio Noord B.V.");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}{}",
            listener.local_addr().unwrap(),
            crate::mcp::PATH
        );
        let mcp = crate::mcp::router(state.clone(), Arc::new(RwLock::new(TOKEN.to_owned())));
        tokio::spawn(async move { axum::serve(listener, mcp).await.unwrap() });
        let mut server = Self {
            state,
            answers,
            missed,
            used,
            http: reqwest::Client::new(),
            url,
            session: String::new(),
        };
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}});
        let hello = server.post(&hello).await;
        server.session = hello.headers()["mcp-session-id"]
            .to_str()
            .unwrap()
            .to_owned();
        let begun = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        server.post(&begun).await;
        server
    }

    async fn post(&self, body: &Value) -> reqwest::Response {
        let mut request = self
            .http
            .post(&self.url)
            .bearer_auth(TOKEN)
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-06-18")
            .json(body);
        if !self.session.is_empty() {
            request = request.header("mcp-session-id", &self.session);
        }
        request.send().await.unwrap()
    }

    /// What the AI client reads, and the proposals that wait.
    async fn call(&self, tool: &str, args: &Value) -> String {
        let mut args = args.clone();
        as_it_goes(&mut args);
        let call = json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": tool, "arguments": args}});
        let said = self.post(&call).await.text().await.unwrap();
        // One answer, or a stream with it in it.
        let streamed = || {
            let rows = said.lines().filter_map(|row| row.strip_prefix("data:"));
            let mut rows = rows.filter_map(|row| serde_json::from_str::<Value>(row.trim()).ok());
            rows.find(|row| row["id"] == 9)
        };
        let said: Value = serde_json::from_str(&said)
            .ok()
            .or_else(streamed)
            .unwrap_or_else(|| panic!("{tool}: {said}"));
        match said["result"]["content"][0]["text"].as_str() {
            Some(text) => text.to_owned(),
            None => said["error"].to_string(),
        }
    }

    async fn run(&self, tool: &str, args: &Value, answers: BTreeMap<String, Value>) -> Outcome {
        *self.answers.lock().unwrap() = answers;
        self.missed.lock().unwrap().clear();
        self.used.lock().unwrap().clear();
        let text = self.call(tool, args).await;
        let waiting = self.state.approvals.list();
        assert!(waiting.len() < 2, "{tool}: {waiting:?}");
        let shown = waiting.first().map(|proposal| {
            let shown = self.shown(proposal);
            let now = proposal.asked_at + 1;
            assert!(self.state.approvals.decide(proposal.id, false, now));
            shown
        });
        self.state.approvals.clear().unwrap();
        Outcome { text, shown }
    }

    /// All there is to read of a proposal, wherever it is read.
    fn shown(&self, proposal: &Proposal) -> Shown {
        let now = proposal.asked_at + 120_000;
        let put = Put {
            times: 3,
            elsewhere: true,
            gideon: true,
            at: now,
        };
        let mut pieces = vec![("title".to_owned(), proposal.title.to_string())];
        for line in &proposal.lines {
            pieces.push((format!("label of {}", line.label), line.label.to_string()));
            pieces.push((format!("value of {}", line.label), line.value.to_string()));
        }
        let questions = crate::question::parts(proposal, put, now);
        // What is tried here is never so long that it cannot be asked.
        let questions = questions.unwrap_or_else(|| panic!("{}: not asked", proposal.tool));
        pieces.extend(questions.into_iter().map(|q| ("question".to_owned(), q)));
        {
            let whole = self.state.approvals.whole(proposal.id).unwrap();
            let whole = crate::owner::shapes::shown(&whole);
            pieces.push(("what".into(), whole["what"].as_str().unwrap().to_owned()));
            for warning in whole["warnings"].as_array().unwrap() {
                let text = warning["text"].as_str().unwrap().to_owned();
                pieces.push(("warning".into(), text));
            }
        }
        let body = self.state.approvals.get(proposal.id).unwrap().body;
        Shown { pieces, body }
    }
}

/// The folder of the machine it runs on, and the rows of a file as the file.
pub(crate) fn as_it_goes(args: &mut Value) {
    use base64::Engine as _;
    if *args == "$DIR" {
        *args = json!(std::env::temp_dir());
        return;
    }
    if let Some(rows) = args.get("__rows").and_then(Value::as_array) {
        let cell = |cell: &Value| format!("\"{}\"", cell.as_str().unwrap().replace('"', "\"\""));
        let row = |row: &Value| {
            let cells: Vec<_> = row.as_array().unwrap().iter().map(cell).collect();
            cells.join(";")
        };
        let rows: Vec<_> = rows.iter().map(row).collect();
        *args = json!(base64::engine::general_purpose::STANDARD.encode(rows.join("\n")));
        return;
    }
    match args {
        Value::Array(all) => all.iter_mut().for_each(as_it_goes),
        Value::Object(all) => all.values_mut().for_each(as_it_goes),
        _ => {}
    }
}

/// What stands outside the fences.
fn ours(text: &str) -> String {
    let parts = parts(text).into_iter();
    let ours = parts.filter_map(|part| match part {
        Part::Ours(text) => Some(text),
        Part::Theirs(_) => None,
    });
    ours.collect::<Vec<_>>().join("«»")
}

/// What is wrong with a text the user reads.
fn not_ours(said: &str) -> Option<&'static str> {
    if ours(said).contains(MARK) {
        return Some("theirs among ours");
    }
    // A count of ours that was taken for a sign of theirs.
    said.contains("[U+2039]").then_some("made readable twice")
}

#[test]
fn what_is_looked_for_is_found() {
    use crate::words::theirs;
    for text in [long().as_str(), SHORT, PLAIN] {
        assert_eq!(not_ours(&ours!("Aan {}: 5,00", theirs(text))), None);
        assert!(not_ours(&format!("Aan {text}: 5,00")).is_some());
        assert!(not_ours(&format!("Aan «{text}»: 5,00")).is_some() || text == PLAIN);
    }
    let twice = theirs(theirs(long()).alone());
    assert_eq!(not_ours(&twice), Some("made readable twice"));
}

/// Every text in the body that holds something of theirs, whole.
fn of_theirs(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) if text.contains(MARK) => found.push(text.clone()),
        Value::Array(all) => all.iter().for_each(|one| of_theirs(one, found)),
        Value::Object(all) => all.values().for_each(|one| of_theirs(one, found)),
        _ => {}
    }
}

/// One text to replace: in the call or in an answer, with the way to it there.
#[derive(Clone, Debug)]
struct Place {
    /// `None`: in the call.
    answer: Option<String>,
    way: String,
}

impl Place {
    fn name(&self) -> String {
        match &self.answer {
            None => format!("call {}", self.way),
            Some(answer) => format!("{answer} {}", self.way),
        }
    }
}

/// Puts `text` in the place, also where the call has nothing there yet.
fn put(case: &mut Case, place: &Place, text: &str) {
    let value = match &place.answer {
        None => &mut case.args,
        Some(answer) => case.answers.get_mut(answer).unwrap(),
    };
    let (above, last) = place.way.rsplit_once('/').unwrap_or(("", ""));
    if place.way.is_empty() {
        *value = json!(text);
        return;
    }
    match value.pointer_mut(above).unwrap() {
        Value::Array(all) => match last.parse::<usize>().unwrap() {
            at if at < all.len() => all[at] = json!(text),
            _ => all.push(json!(text)),
        },
        above => above[last.replace("~1", "/").replace("~0", "~")] = json!(text),
    }
}

fn at<'a>(case: &'a Case, place: &Place) -> Option<&'a str> {
    let value = match &place.answer {
        None => &case.args,
        Some(answer) => &case.answers[answer],
    };
    value.pointer(&place.way).and_then(Value::as_str)
}

/// The texts a call takes, by their way, with `[]` for one of a list. Not those it takes from a fixed list.
fn taken(schema: &Value, all: &Value, way: &str, found: &mut BTreeSet<String>) {
    if let Some(name) = schema["$ref"].as_str() {
        let name = name.rsplit('/').next().unwrap();
        return taken(&all["$defs"][name], all, way, found);
    }
    for either in ["anyOf", "oneOf", "allOf"] {
        for one in schema[either].as_array().into_iter().flatten() {
            taken(one, all, way, found);
        }
    }
    let is = |kind: &str| match &schema["type"] {
        Value::String(one) => one == kind,
        Value::Array(some) => some.iter().any(|one| one == kind),
        _ => false,
    };
    if is("string") && schema.get("enum").is_none() && schema.get("const").is_none() {
        found.insert(way.to_owned());
    }
    if is("array") {
        taken(&schema["items"], all, &format!("{way}/[]"), found);
    }
    for (key, one) in schema["properties"].as_object().into_iter().flatten() {
        taken(one, all, &format!("{way}/{key}"), found);
    }
}

/// Where in the call a text of the schema can go: `None` when what it stands in is not there.
fn place_of(args: &Value, taken: &str) -> Option<Place> {
    let way = taken.replace("[]", "0");
    let (above, _) = way.rsplit_once('/')?;
    // A list of texts that is not there is begun by the one.
    let above = match taken.ends_with("/[]") {
        true if args.pointer(above).is_none() => return None,
        _ => above,
    };
    args.pointer(above).map(|_| Place { answer: None, way })
}

/// What was found of one text in one place.
#[derive(Default)]
struct Found {
    /// Something of theirs stands among our words, or went out as something else.
    wrong: Vec<String>,
    asked: usize,
    shown: usize,
    /// The texts of a call with which it asked, and those with which it never did, whatever was in them.
    ways: [BTreeSet<String>; 2],
}

async fn try_place(server: &Server, tool: &str, case: &Case, place: &Place, found: &mut Found) {
    let before = found.asked;
    let was = at(case, place).unwrap_or_default().to_owned();
    let long = long();
    let behind = format!("{was} {SHORT}");
    // e-Boekhouden can answer anything; what a call may hold is bounded, so there it is tried shorter as well.
    let of_call = place.answer.is_none();
    let mut all = vec![(long.as_str(), false), (behind.as_str(), false)];
    if of_call {
        all.extend([(SHORT, false), (PLAIN, false)]);
        if was.len() > 1 {
            all.extend([(long.as_str(), true), (SHORT, true)]);
        }
    }
    for (text, in_all) in all {
        let mut now = case.clone();
        put(&mut now, place, text);
        if in_all {
            let answers = now.answers.values_mut();
            answers.for_each(|answer| everywhere(answer, &was, text));
            everywhere(&mut now.args, &was, text);
        }
        let out = server.run(tool, &now.args, now.answers).await;
        let mut wrong = |what: &str, said: &str| {
            let name = place.name();
            let wrote = match text {
                _ if text == long => "long",
                SHORT => "short",
                PLAIN => "plain",
                _ => "behind",
            };
            let around = said.find(MARK).unwrap_or(0).saturating_sub(120);
            let said: String = said.chars().skip(around).take(400).collect();
            found
                .wrong
                .push(format!("{tool}, {name}, {wrote}: {what}: {said:?}"));
        };
        let Some(shown) = out.shown else {
            // The words of rmcp, that give a client back what it wrote itself.
            let of_rmcp = out.text.contains("failed to deserialize parameters");
            if ours(&out.text).contains(MARK) && !of_rmcp {
                wrong("refused", &out.text);
            }
            continue;
        };
        found.asked += 1;
        if shown.pieces.iter().any(|(_, said)| said.contains(MARK)) {
            found.shown += 1;
        }
        for (what, said) in &shown.pieces {
            if let Some(why) = not_ours(said) {
                wrong(&format!("{what}, {why}"), said);
            }
        }
        // What an AI client gave and what goes out is what the user reads: nothing goes along in silence.
        let mut sent = Vec::new();
        of_theirs(&shown.body, &mut sent);
        let read = shown.pieces.iter().any(|(_, said)| said.contains(MARK));
        // The rules of a statement and the names of its columns stay here: what they left over goes out, and stands there line by line.
        let of_the_sheet = ["/overslaan/", "/kolommen/", "/inhoud_base64/__rows/0/"];
        let of_the_sheet = of_the_sheet.iter().any(|way| place.way.starts_with(way));
        let stays = tool == "afschrift_inlezen" && of_the_sheet
            // By its name, and not by the code that was looked up.
            || ["btw_code", "periode_code"].iter().any(|code| place.way.ends_with(code));
        if place.answer.is_none() && !sent.is_empty() && !read && !stays {
            wrong("goes out and is not shown", &sent[0]);
        }
        // What the AI client reads: a sentence of ours, or a field that holds only what they wrote.
        if let Ok(answer) = serde_json::from_str::<Value>(&out.text) {
            for name in OUR_SENTENCES {
                let mut all = Vec::new();
                every(&answer, name, &mut all);
                for said in all.iter().filter(|said| ours(said).contains(MARK)) {
                    wrong(&format!("answer {name}"), &ours(said));
                }
            }
        }
        // Letter for letter: whole, or whole within something longer, and with nothing of what is only shown.
        for one in &sent {
            let rest = one.replace(text.trim(), "");
            if rest == *one || rest.contains(MARK) || rest.contains(['«', '»', '‹', '›']) {
                wrong("goes out", one);
            }
        }
    }
    if of_call {
        let at = if found.asked > before { 0 } else { 1 };
        found.ways[at].insert(place.way.clone());
    }
}

/// Every text under this name, at any depth.
fn every(value: &Value, name: &str, found: &mut Vec<String>) {
    match value {
        Value::Array(all) => all.iter().for_each(|one| every(one, name, found)),
        Value::Object(all) => {
            for (key, one) in all {
                match one {
                    Value::String(text) if key == name => found.push(text.clone()),
                    _ => every(one, name, found),
                }
            }
        }
        _ => {}
    }
}

/// Where an AI client reads a sentence of ours, and not only what they wrote.
const OUR_SENTENCES: [&str; 4] = ["voor_de_gebruiker", "wat_nu", "let_op", "titel"];

/// They say only figures and periods, whatever e-Boekhouden answers.
const ONLY_OURS: [&str; 2] = ["icp_opgave_openen", "suppletie_verwerken"];

/// The fields that take no free text: a code or a number that is looked up, a date, an address, a file. With what is tried here most tools never
/// ask. Any other field of a call has to come as far as the question, or it was not tried at all.
const LOOKED_UP: [&str; 59] = [
    "aan",
    "aanschafdatum",
    "account",
    "afgehandeld",
    "afschrijven_vanaf",
    "bcc",
    "bedrag",
    "bedragen",
    "bic",
    "bij_af",
    "bijlage",
    "bijlage_base64",
    "bijlage_upload_id",
    "btw_code",
    "btw_id",
    "btw_nummer",
    "categorie",
    "cc",
    "correctie_periode_type",
    "datum",
    "datum_vanaf",
    "doorvoeren",
    "email",
    "email_factuur",
    "email_herinnering",
    "factuurdatum",
    "factuurnummer",
    "groep",
    "iban",
    "inhoud_base64",
    "kolom",
    "kopie_naar",
    "kvk",
    "land",
    "map",
    "ob_nummer",
    "omschrijving_bevat",
    "pad",
    "per",
    "periode",
    "periode_code",
    "periode_type",
    "prolongatie",
    "rekening",
    "rekening_activa",
    "rekening_afschrijvingen",
    "richting",
    "rubriek",
    "soort",
    "start",
    "tegenrekening",
    "tijd",
    "tot",
    "uitvoerdatum",
    "upload_id",
    "van",
    "van_email",
    "vervaldatum",
    "waarde",
];

/// How many stand-ins work side by side.
const SIDE_BY_SIDE: usize = 8;

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn nothing_a_stranger_writes_passes_for_ours() {
    let cases = cases();
    let tools = EbMcp::that_change();
    let names: BTreeSet<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    let there: BTreeSet<&str> = cases.keys().map(String::as_str).collect();
    let missing: Vec<_> = names.symmetric_difference(&there).collect();
    assert!(
        missing.is_empty(),
        "without a call in hostile/tools.json, or gone: {missing:?}"
    );
    let mut work: Vec<(String, Case, Option<Place>)> = Vec::new();
    let mut without = Vec::new();
    for tool in tools {
        let Some(cases) = cases.get(tool.name.as_ref()) else {
            continue;
        };
        let schema = Value::Object(Map::clone(&tool.input_schema));
        let mut takes = BTreeSet::new();
        taken(&schema, &schema, "", &mut takes);
        // Another call of the same tool that gets the same answer has nothing new there.
        let mut before: BTreeSet<String> = BTreeSet::new();
        for case in cases {
            let mut places = Vec::new();
            let mut ways = Vec::new();
            texts(&case.args, "", &mut ways);
            places.extend(ways.into_iter().map(|way| Place { answer: None, way }));
            for (key, answer) in &case.answers {
                if !before.insert(format!("{key} {answer}")) {
                    continue;
                }
                let mut ways = Vec::new();
                texts(answer, "", &mut ways);
                let there = ways.into_iter().filter(|way| !way.ends_with("/__file"));
                places.extend(there.map(|way| Place {
                    answer: Some(key.clone()),
                    way,
                }));
            }
            for way in &takes {
                let Some(place) = place_of(&case.args, way) else {
                    continue;
                };
                if !places
                    .iter()
                    .any(|p| p.answer.is_none() && p.way == place.way)
                {
                    places.push(place);
                }
            }
            work.push((tool.name.to_string(), case.clone(), None));
            let places = places.into_iter();
            work.extend(places.map(|place| (tool.name.to_string(), case.clone(), Some(place))));
        }
        for way in &takes {
            if !cases.iter().any(|case| place_of(&case.args, way).is_some()) {
                without.push(format!("{}: {way}", tool.name));
            }
        }
    }
    let work = Arc::new(Mutex::new(work));
    let mut all = tokio::task::JoinSet::new();
    for _ in 0..SIDE_BY_SIDE {
        let work = work.clone();
        all.spawn(async move {
            let server = Server::new().await;
            let mut done: BTreeMap<String, Found> = BTreeMap::new();
            loop {
                let Some((tool, case, place)) = work.lock().unwrap().pop() else {
                    return done;
                };
                let found = done.entry(tool.clone()).or_default();
                match place {
                    // As it is, it asks.
                    None => {
                        let out = server.run(&tool, &case.args, case.answers.clone()).await;
                        let used = server.used.lock().unwrap().clone();
                        let idle = case.answers.keys().filter(|key| !used.contains(*key));
                        found
                            .wrong
                            .extend(idle.map(|key| format!("{tool} does not ask for {key}")));
                        if out.shown.is_none() {
                            let missed = server.missed.lock().unwrap().clone();
                            found.wrong.push(format!(
                                "{tool} does not ask: {} (not in the file: {missed:?})",
                                out.text
                            ));
                        }
                    }
                    Some(place) => try_place(&server, &tool, &case, &place, found).await,
                }
            }
        });
    }
    let mut wrong = without;
    let mut asked: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut ways: [BTreeSet<String>; 2] = Default::default();
    while let Some(done) = all.join_next().await {
        for (tool, found) in done.unwrap() {
            wrong.extend(found.wrong);
            for (at, found) in found.ways.iter().enumerate() {
                ways[at].extend(found.iter().map(|way| format!("{tool} {way}")));
            }
            let asked = asked.entry(tool).or_default();
            asked.0 += found.asked;
            asked.1 += found.shown;
        }
    }
    for way in ways[1].difference(&ways[0]) {
        let field = way.rsplit('/').next().unwrap();
        if !LOOKED_UP.contains(&field) {
            wrong.push(format!("{way} was refused with every text"));
        }
    }
    for (tool, (_, shown)) in &asked {
        if (*shown == 0) != ONLY_OURS.contains(&tool.as_str()) {
            wrong.push(format!("{tool} shows what they wrote {shown} times"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// What the queue itself says of a proposal: that the same is asked in another one, and what changed since it was seen.
#[tokio::test]
async fn nor_in_what_is_said_of_two_proposals_or_of_a_change() {
    let all = cases();
    let case = all["mutatie_toevoegen"].iter();
    let mut case = case.filter(|case| case.args["soort"] == "factuur_ontvangen");
    let case = case.next_back().unwrap().clone();
    let server = Server::new().await;
    for text in [long().as_str(), SHORT] {
        *server.answers.lock().unwrap() = case.answers.clone();
        let mut args = case.args.clone();
        args["omschrijving"] = json!(text);
        // One line, as a number of an invoice is.
        args["factuur"] = json!(SHORT);
        server.call("mutatie_toevoegen", &args).await;
        args["omschrijving"] = json!(format!("{text} nog eens"));
        let said = server.call("mutatie_toevoegen", &args).await;
        let two = server.state.approvals.list();
        assert_eq!(two.len(), 2, "{said}");
        let warns = |proposal: &Proposal| {
            let warnings = proposal.lines.iter();
            let warnings = warnings.filter(|line| line.label.starts_with("Let op"));
            warnings.filter(|line| line.value.contains(MARK)).count()
        };
        assert!(two.iter().any(|one| warns(one) > 0), "{two:?}");
        // Somebody gives the company another name before the yes.
        let relatie = format!("GET relatie/{}", args["relatie_id"]);
        let mut now = case.answers[&relatie].clone();
        now["bedrijf"] = json!(text);
        server.answers.lock().unwrap().insert(relatie, now);
        let id = two[0].id;
        let asked = two[0].asked_at;
        let revision = two[0].revision;
        let approvals = &server.state.approvals;
        approvals.approve_shown(id, revision, asked + 1).unwrap();
        let changed = crate::state::testing::waits_again(&server.state, id).await;
        assert!(warns(&changed) > 0, "{changed:?}");
        let status = json!({"voorstel_id": id});
        let status = server.call("akkoord_status", &status).await;
        let status: Value = serde_json::from_str(&status).unwrap();
        let mut sentences = Vec::new();
        for name in OUR_SENTENCES {
            every(&status, name, &mut sentences);
        }
        // A long one stands in the rows and not in the sentence.
        let named = sentences.iter().any(|said| said.contains(MARK));
        assert!(named || text != SHORT, "{status}");
        for said in &sentences {
            assert!(!ours(said).contains(MARK), "{said}");
        }
        for proposal in server.state.approvals.list() {
            for (what, said) in server.shown(&proposal).pieces {
                assert_eq!(not_ours(&said), None, "{what}: {said}");
            }
            let now = proposal.asked_at + 2;
            assert!(server.state.approvals.decide(proposal.id, false, now));
        }
        server.state.approvals.clear().unwrap();
    }
}
