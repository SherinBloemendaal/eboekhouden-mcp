//! The demo: invented data in the interface's own types.
//! Nothing here comes from a real administration: the companies, usernames, numbers and addresses are made up.
//! Every time counts back from the moment the demo starts, so "12 min geleden" always reads right.
//!
//! Reads answer with this data, changes do nothing, and what needs 1Password, a file on
//! disk or the token is refused (`EbError::NotInDemo`).

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use eb_mcp_core::menubar;
use eb_mcp_core::statement::{self, By, SkipArg};
use serde_json::{Value, json};

use crate::scenes::DemoScene;
use crate::types::*;

pub const NOT_IN_DEMO: &str = "Dit werkt niet in de demo.";

const MINUTE: u64 = 60_000;
const HOUR_MINUTES: u64 = 60;
const VERSION: &str = "0.7.7";
const CLIENT: &str = "Claude";
/// EB MCP's own time around its e-Boekhouden calls.
const OVERHEAD_MS: u64 = 14;

const KORENBLOEM: &str = "De Korenbloem";
const NOORDLICHT: &str = "Studio Noordlicht";
const VAN_DIJK: &str = "Fietsenmaker Van Dijk";
const GROENRIJK: &str = "Groenrijk";

/// The administration's name at e-Boekhouden; the label is what the user called the account.
fn administration(label: &str) -> &'static str {
    match label {
        KORENBLOEM => "Bakkerij De Korenbloem B.V.",
        NOORDLICHT => NOORDLICHT,
        VAN_DIJK => VAN_DIJK,
        _ => "Hoveniersbedrijf Groenrijk V.O.F.",
    }
}

fn id_of(label: &str) -> &'static str {
    match label {
        KORENBLOEM => "demo-korenbloem",
        NOORDLICHT => "demo-noordlicht",
        VAN_DIJK => "demo-van-dijk",
        _ => "demo-groenrijk",
    }
}

fn rights(change: Level, delete: Level, send: Level, heavy: Level) -> Rights {
    Rights {
        change,
        delete,
        send,
        heavy,
    }
}

const ALL_ASK: Rights = Rights {
    change: Level::Ask,
    delete: Level::Ask,
    send: Level::Ask,
    heavy: Level::Ask,
};

/// The clock the demo counts back from, and the days it writes.
struct Clock {
    now: u64,
}

impl Clock {
    fn minutes_ago(&self, minutes: u64) -> u64 {
        self.now - minutes * MINUTE
    }

    fn date(&self, days_ago: u64) -> chrono::NaiveDate {
        use chrono::TimeZone;
        let at = self.now - days_ago * 24 * 60 * MINUTE;
        chrono::Local
            .timestamp_millis_opt(at as i64)
            .single()
            .map(|t| t.date_naive())
            .unwrap_or_default()
    }

    /// A day as the app's tools write it: "14-12-2026".
    fn dutch_day(&self, days_ago: u64) -> String {
        self.date(days_ago).format("%d-%m-%Y").to_string()
    }

    /// The same day as an AI client sends it: "2026-12-14".
    fn iso_day(&self, days_ago: u64) -> String {
        self.date(days_ago).format("%Y-%m-%d").to_string()
    }

    fn year(&self) -> i32 {
        use chrono::Datelike;
        self.date(0).year()
    }
}

/// One e-Boekhouden call of a demo MCP call.
#[derive(Clone)]
struct EbSpec {
    method: &'static str,
    path: &'static str,
    query: Vec<(&'static str, String)>,
    ms: u64,
    bytes: u64,
    rows: Option<u64>,
    response: Option<Value>,
    /// Made after the approval, not while preparing the proposal.
    exec: bool,
}

fn eb(path: &'static str, ms: u64, bytes: u64) -> EbSpec {
    EbSpec {
        method: "GET",
        path,
        query: Vec::new(),
        ms,
        bytes,
        rows: None,
        response: None,
        exec: false,
    }
}

impl EbSpec {
    fn rows(mut self, rows: u64) -> Self {
        self.rows = Some(rows);
        self
    }

    fn query(mut self, query: &[(&'static str, &str)]) -> Self {
        self.query = query.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
        self
    }

    fn post(mut self, response: Value) -> Self {
        self.method = "POST";
        self.response = Some(response);
        self
    }

    fn exec(mut self) -> Self {
        self.exec = true;
        self
    }
}

/// One MCP call of the demo.
struct CallSpec {
    ago_min: u64,
    tool: &'static str,
    args: Value,
    account: Option<&'static str>,
    bytes: u64,
    outcome: Outcome,
    error: Option<String>,
    result: Option<Value>,
    eb: Vec<EbSpec>,
    proposal: Option<u64>,
    /// The change went up for approval: how long the user took, or none while it still waits.
    wait_ms: Option<Option<u64>>,
}

fn call(
    ago_min: u64,
    tool: &'static str,
    account: Option<&'static str>,
    bytes: u64,
    args: Value,
) -> CallSpec {
    CallSpec {
        ago_min,
        tool,
        args,
        account,
        bytes,
        outcome: Outcome::Ok,
        error: None,
        result: None,
        eb: Vec::new(),
        proposal: None,
        wait_ms: None,
    }
}

impl CallSpec {
    fn eb(mut self, eb: Vec<EbSpec>) -> Self {
        self.eb = eb;
        self
    }

    fn result(mut self, result: Value) -> Self {
        self.result = Some(result);
        self
    }

    fn proposal(mut self, id: u64, wait_ms: Option<Option<u64>>) -> Self {
        self.proposal = Some(id);
        self.wait_ms = wait_ms;
        self
    }

    fn waiting(mut self) -> Self {
        self.outcome = Outcome::Waiting;
        self
    }

    fn failed(mut self, error: String) -> Self {
        self.outcome = Outcome::Error;
        self.error = Some(error);
        self
    }
}

/// How many rows of a list answer the demo's log keeps; a longer list is marked as cut short.
const LIST_KEPT: u64 = 50;

/// The answer of a list call in the demo: invented rows by number only, and the total.
fn list_answer(rows: u64) -> Value {
    let items: Vec<Value> = (1..=rows.min(3))
        .map(|n| json!({ "id": 1000 + n, "omschrijving": format!("Demo-rij {n}") }))
        .collect();
    json!({ "items": items, "totalCount": rows })
}

/// The request log as it grows: numbered and timed the way the app's log does it.
struct Log {
    entries: Vec<LogEntry>,
    next_id: u64,
}

impl Log {
    fn add(&mut self, clock: &Clock, spec: CallSpec) -> McpCall {
        let id = self.next_id;
        self.next_id += 1;
        // Off the whole minute by a fixed amount per call, so the times do not all end on the same second.
        let at = clock.minutes_ago(spec.ago_min) - ((id * 7919) % 53_000);
        let (exec, prep): (Vec<EbSpec>, Vec<EbSpec>) =
            spec.eb.iter().cloned().partition(|c| c.exec);
        let sum = |list: &[EbSpec]| list.iter().map(|c| c.ms).sum::<u64>();
        let prep_ms = sum(&prep) + OVERHEAD_MS;
        let wait_started_at = spec.wait_ms.map(|_| at + prep_ms);
        let wait_ended_at = match (wait_started_at, spec.wait_ms) {
            (Some(start), Some(Some(ms))) => Some(start + ms),
            _ => None,
        };
        let exec_ms = if exec.is_empty() {
            0
        } else {
            sum(&exec) + OVERHEAD_MS
        };
        let mut children = Vec::new();
        let mut add = |list: &[EbSpec], from: u64, next_id: &mut u64| {
            let mut start = from;
            for c in list {
                children.push(EbCall {
                    id: *next_id,
                    at: start,
                    version: VERSION.into(),
                    parent: Some(id),
                    client: CLIENT.into(),
                    account: spec.account.map(str::to_owned),
                    method: c.method.into(),
                    path: c.path.into(),
                    query: c
                        .query
                        .iter()
                        .map(|(key, value)| KeyValue {
                            key: (*key).to_owned(),
                            value: value.clone(),
                        })
                        .collect(),
                    status: 200,
                    duration_ms: c.ms,
                    bytes: c.bytes,
                    rows: c.rows,
                    error: None,
                    headers: [
                        ("Host", "secure20.e-boekhouden.nl".to_owned()),
                        ("Accept", "application/json".to_owned()),
                        ("Cookie", "••••••••".to_owned()),
                        ("Authorization", "••••••••".to_owned()),
                        ("User-Agent", format!("EB MCP/{VERSION}")),
                    ]
                    .into_iter()
                    .map(|(key, value)| KeyValue {
                        key: key.to_owned(),
                        value,
                    })
                    .collect(),
                    response_json: c
                        .response
                        .as_ref()
                        .map(json_text)
                        .or_else(|| c.rows.map(|rows| json_text(&list_answer(rows)))),
                    // The log keeps a long list in part, as the live log does with a large answer.
                    truncated: c.response.is_none() && c.rows.is_some_and(|rows| rows > LIST_KEPT),
                    signin: false,
                });
                *next_id += 1;
                start += c.ms;
            }
        };
        add(&prep, at + 6, &mut self.next_id);
        if let Some(end) = wait_ended_at {
            add(&exec, end + 6, &mut self.next_id);
        }
        let waited_ms = match (wait_started_at, wait_ended_at) {
            (Some(start), Some(end)) => end - start,
            _ => 0,
        };
        let entry = McpCall {
            id,
            at,
            version: VERSION.into(),
            client: CLIENT.into(),
            tool: spec.tool.into(),
            args_json: json_text(&spec.args),
            account: spec.account.map(str::to_owned),
            outcome: spec.outcome,
            duration_ms: prep_ms + waited_ms + exec_ms,
            bytes: spec.bytes,
            error: spec.error,
            calls: children.iter().map(|c| c.id).collect(),
            result_json: spec.result.as_ref().map(json_text),
            proposal: spec.proposal,
            wait_started_at,
            wait_ended_at,
            waited_ms,
        };
        self.entries.push(LogEntry::Mcp {
            call: entry.clone(),
        });
        self.entries
            .extend(children.into_iter().map(|call| LogEntry::Eb { call }));
        entry
    }
}

fn json_text(value: &Value) -> String {
    json(value)
}

/// One proposal of the demo.
struct RecordSpec {
    id: u64,
    account: &'static str,
    tool: &'static str,
    title: String,
    lines: Vec<(&'static str, String)>,
    danger: bool,
    entry: Option<McpCall>,
    asked_at: Option<u64>,
    decision: Option<Decision>,
    status: ApprovalStatus,
    decided_after_ms: Option<u64>,
    error: Option<&'static str>,
    remark: Option<&'static str>,
    bulk: bool,
    body: Option<Value>,
    note: Option<&'static str>,
    revision: u64,
    /// Its contents were cleaned up.
    forgotten: bool,
}

fn spec(
    id: u64,
    account: &'static str,
    tool: &'static str,
    title: impl Into<String>,
    lines: Vec<(&'static str, String)>,
    decision: Option<Decision>,
    status: ApprovalStatus,
) -> RecordSpec {
    RecordSpec {
        id,
        account,
        tool,
        title: title.into(),
        lines,
        danger: false,
        entry: None,
        asked_at: None,
        decision,
        status,
        decided_after_ms: None,
        error: None,
        remark: None,
        bulk: false,
        body: None,
        note: None,
        revision: 1,
        forgotten: false,
    }
}

fn record(clock: &Clock, spec: RecordSpec) -> ApprovalDetail {
    let entry = spec.entry.as_ref();
    let asked_at = entry
        .and_then(|e| e.wait_started_at)
        .or(entry.map(|e| e.at))
        .or(spec.asked_at)
        .unwrap_or(clock.now);
    let decided_at = spec.decision.map(|_| {
        asked_at
            + spec
                .decided_after_ms
                .or(entry.map(|e| e.waited_ms))
                .unwrap_or(0)
    });
    ApprovalDetail {
        record: ApprovalRecord {
            proposal: Proposal {
                id: spec.id,
                account_id: id_of(spec.account).into(),
                account: spec.account.into(),
                client: if spec.forgotten { "" } else { CLIENT }.into(),
                tool: spec.tool.into(),
                title: spec.title,
                lines: spec
                    .lines
                    .into_iter()
                    .map(|(label, value)| ProposalLine {
                        label: label.into(),
                        value,
                    })
                    .collect(),
                danger: spec.danger,
                asked_at,
                file: None,
                statement: None,
                revision: spec.revision,
                expires_at: matches!(spec.status, ApprovalStatus::Waiting)
                    .then(|| asked_at + 7 * 24 * 60 * 60 * 1000),
            },
            decided_at,
            decision: spec.decision,
            status: spec.status,
            error: spec.error.map(str::to_owned),
            note: spec.note.map(str::to_owned),
            remark: spec.remark.map(str::to_owned),
            version: VERSION.into(),
            bulk: spec.bulk,
            approved_in_chat: None,
            settled_at: None,
            forgotten: spec.forgotten,
        },
        args_json: entry.map_or_else(|| json_text(&json!({})), |e| e.args_json.clone()),
        body_json: json_text(&spec.body.unwrap_or(Value::Null)),
        result_json: entry.and_then(|e| e.result_json.clone()),
        log_id: None,
        finished_at: None,
    }
}

/// Proposal 45: the statement waits on Akkoord, asked a minute ago.
fn statement_record(clock: &Clock, sheet: &statement::Statement) -> ApprovalDetail {
    let mut detail = record(
        clock,
        RecordSpec {
            asked_at: Some(clock.minutes_ago(1)),
            ..spec(
                STATEMENT_ID,
                KORENBLOEM,
                "afschrift_inlezen",
                sheet.title().to_string(),
                Vec::new(),
                None,
                ApprovalStatus::Waiting,
            )
        },
    );
    let proposal = &mut detail.record.proposal;
    proposal.lines = sheet
        .lines()
        .into_iter()
        .map(|line| ProposalLine {
            label: line.label.to_string(),
            value: line.value.to_string(),
        })
        .collect();
    proposal.statement = Some(sheet.info().into());
    detail.args_json = json_text(&sheet.as_args());
    detail
}

fn lines(list: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    list.iter().map(|(l, v)| (*l, (*v).to_owned())).collect()
}

/// The proposal of the demo that reads in a bank statement, so the sheet "Afschrift controleren" has lines.
pub const STATEMENT_ID: u64 = 45;

/// An invented export of a business account for November, in the shape a Dutch bank writes it.
const STATEMENT_CSV: &str = "\
Datum;Naam / Omschrijving;Rekening;Tegenrekening;Bedrag (EUR);Mededelingen
03-11-2026;Molen De Hoop;NL00DEMO0000000001;NL00DEMO0000000101;-1.840,00;Meel week 45
03-11-2026;Pinbetalingen winkel;NL00DEMO0000000001;;612,35;Kassa 2 november
04-11-2026;Energie Direct;NL00DEMO0000000001;NL00DEMO0000000102;-286,40;Termijn november
05-11-2026;Zorgcentrum De Linde;NL00DEMO0000000001;NL00DEMO0000000103;1.245,00;Factuur 2026-0311
06-11-2026;Naar spaarrekening;NL00DEMO0000000001;NL00DEMO0000000002;-2.000,00;Reservering btw
06-11-2026;Pinbetalingen winkel;NL00DEMO0000000001;;534,80;Kassa 5 november
07-11-2026;Transportbedrijf Snel;NL00DEMO0000000001;NL00DEMO0000000104;-65,00;Rit 4 november
10-11-2026;Cafe Het Stadsplein;NL00DEMO0000000001;NL00DEMO0000000105;418,50;Factuur 2026-0314
10-11-2026;Pinbetalingen winkel;NL00DEMO0000000001;;701,15;Kassa 8 november
11-11-2026;Verpakkingen Noord;NL00DEMO0000000001;NL00DEMO0000000106;-312,62;Dozen en zakken
12-11-2026;Kosten zakelijk betalen;NL00DEMO0000000001;;-14,95;Pakket oktober
13-11-2026;Zorgcentrum De Linde;NL00DEMO0000000001;NL00DEMO0000000103;980,00;Factuur 2026-0318
13-11-2026;Retour Verpakkingen Noord;NL00DEMO0000000001;NL00DEMO0000000106;312,62;Dubbel betaald
13-11-2026;Verpakkingen Noord;NL00DEMO0000000001;NL00DEMO0000000106;-312,62;Dozen en zakken
";

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn trace_lines(lines: &[(u64, String)]) -> Vec<TraceLine> {
    lines
        .iter()
        .map(|(ms, text)| TraceLine {
            ms: *ms,
            text: text.clone(),
        })
        .collect()
}

/// The demo's statement: the file above, the two accounts e-Boekhouden offers for it, and the rule the AI client
/// proposed. It goes through the core's own statement code, so the sheet behaves as it does live.
fn demo_statement() -> statement::Statement {
    let mut sheet =
        statement::Statement::new("rabobank-november-2026.csv", STATEMENT_CSV.as_bytes())
            .expect("the demo statement is a valid csv");
    sheet.ledgers = vec![
        statement::Ledger {
            id: 1101,
            code: "1100".into(),
            name: "Bank zakelijk".into(),
        },
        statement::Ledger {
            id: 1102,
            code: "1110".into(),
            name: "Spaarrekening".into(),
        },
    ];
    let skip = SkipArg {
        omschrijving_bevat: Some("spaarrekening".into()),
        reden: Some("een overboeking naar je eigen spaarrekening".into()),
        ..SkipArg::default()
    };
    let rule = sheet
        .rule_of(&skip, By::Client)
        .expect("the demo rule is valid");
    sheet.rules.push(rule);
    sheet
}

/// The calls of an AI client the demo says are still running, for the question before quitting only: one. The menu
/// bar icon keeps its own picture, so the demo looks the same every time.
pub const RUNNING_CALLS: u64 = 1;

pub struct Demo {
    /// Another state of the same data (`scenes.rs`); none for the demo as it always was.
    pub scene: Option<DemoScene>,
    /// The statement of proposal 45, changed by the sheet as the live one is.
    statement: Mutex<statement::Statement>,
    /// Which version of the proposal the sheet shows.
    sheet_revision: AtomicU64,
    /// The accounts, changed by the demo's sign-in.
    accounts: Mutex<Vec<AccountView>>,
    /// The sign-ins since the demo started, newest first, as Instellingen › Diagnose lists them.
    traces: Mutex<Vec<SigninTrace>>,
    pub settings: Settings,
    pub server_info: ServerInfo,
    pub clients: Vec<ClientStatus>,
    /// Newest first, with their bodies.
    pub log: Vec<LogEntry>,
    /// Emptied in a scene where that goes wrong: gone here, as in the app.
    pub log_cleared: std::sync::atomic::AtomicBool,
    /// Every proposal, oldest first.
    pub records: Vec<ApprovalDetail>,
    /// The waiting ones, oldest first.
    pub queue: Vec<Proposal>,
    pub stats: Stats,
}

impl Demo {
    pub fn new() -> Self {
        Self::at(now_ms())
    }

    /// The demo in one of its scenes.
    pub fn scene(scene: DemoScene) -> Self {
        Self::scene_at(scene, now_ms())
    }

    pub fn scene_at(scene: DemoScene, now: u64) -> Self {
        let mut demo = Self::at(now);
        scene.set(&mut demo, now);
        demo.scene = Some(scene);
        demo
    }

    /// The statistics again, after a scene changed the log.
    pub fn recount(&mut self, now: u64) {
        self.stats = stats(&Clock { now }, &self.log);
    }

    pub fn accounts_mut(&mut self) -> &mut Vec<AccountView> {
        self.accounts
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn traces_mut(&mut self) -> &mut Vec<SigninTrace> {
        self.traces
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The demo as it stands at `now`, milliseconds since the epoch.
    pub fn at(now: u64) -> Self {
        let clock = Clock { now };
        let accounts = accounts(&clock);
        let (log, mut records) = log_and_records(&clock);
        let sheet = demo_statement();
        records.push(statement_record(&clock, &sheet));
        let queue = records
            .iter()
            .filter(|r| r.record.status == ApprovalStatus::Waiting)
            .map(|r| r.record.proposal.clone())
            .collect();
        let stats = stats(&clock, &log);
        Self {
            scene: None,
            statement: Mutex::new(sheet),
            sheet_revision: 1.into(),
            accounts: Mutex::new(accounts),
            traces: Mutex::new(Vec::new()),
            settings: Settings {
                idle_minutes: 60,
                keep_signed_in: false,
                appearance: Appearance::System,
                show_in_dock: true,
                notify_approvals: true,
                wait_for_approval: false,
                wait_minutes: 5,
                history_days: 90,
                request_days: 14,
            },
            // 187: the number of tools the README gives for the real server.
            server_info: ServerInfo {
                url: "http://127.0.0.1:47821/mcp".into(),
                token_tail: "d3m0".into(),
                running: true,
                error: None,
                sessions: 1,
                log_count: log.len() as u64,
                tool_count: 187,
            },
            clients: vec![
                client(
                    McpClient::Claude,
                    "~/Library/Application Support/Claude/claude_desktop_config.json",
                    LinkState::Linked,
                ),
                client(
                    McpClient::ClaudeCode,
                    "~/.claude.json",
                    LinkState::NotLinked,
                ),
                client(
                    McpClient::Cursor,
                    "~/.cursor/mcp.json",
                    LinkState::NotLinked,
                ),
                client(
                    McpClient::Codex,
                    "~/.codex/config.toml",
                    LinkState::NotLinked,
                ),
            ],
            log,
            log_cleared: false.into(),
            records,
            queue,
            stats,
        }
    }

    /// The waiting proposals, the statement's with what its sheet says now.
    pub fn queue(&self) -> Vec<Proposal> {
        let info = self.sheet().info();
        self.queue
            .iter()
            .cloned()
            .map(|mut proposal| {
                if proposal.id == STATEMENT_ID {
                    proposal.statement = Some(info.clone().into());
                    proposal.revision = self.sheet_revision.load(Ordering::Relaxed);
                }
                proposal
            })
            .collect()
    }

    fn sheet(&self) -> std::sync::MutexGuard<'_, statement::Statement> {
        self.statement
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The sheet "Afschrift controleren" of proposal 45.
    pub fn statement(&self, id: u64) -> Result<StatementView, crate::EbError> {
        if id != STATEMENT_ID {
            return Err(crate::EbError::Failed {
                message: format!("Voorstel {id} leest geen afschrift in."),
            });
        }
        let mut view = self.sheet().view();
        view.revision = self.sheet_revision.load(Ordering::Relaxed);
        Ok(view.into())
    }

    /// One change on that sheet, applied by the core's statement code. Each makes another version, as it does live.
    pub fn statement_edit(
        &self,
        id: u64,
        revision: u64,
        edit: statement::Edit,
    ) -> Result<StatementView, crate::EbError> {
        if self.statement(id)?.revision != revision {
            return Err(crate::EbError::Failed {
                message: "Dit voorstel is intussen veranderd; je wijziging is niet gedaan.".into(),
            });
        }
        self.sheet()
            .apply(edit)
            .map_err(|message| crate::EbError::Failed { message })?;
        self.sheet_revision.fetch_add(1, Ordering::Relaxed);
        self.statement(id)
    }

    pub fn accounts(&self) -> Vec<AccountView> {
        lock(&self.accounts).clone()
    }

    /// The account with this id, or the first one, as the answer of a save. Without any account, the first one of the
    /// ordinary demo.
    pub fn account(&self, id: &str) -> AccountView {
        let accounts = lock(&self.accounts);
        let found = accounts.iter().find(|a| a.account.id == id);
        match found.or_else(|| accounts.first()) {
            Some(view) => view.clone(),
            None => Self::new().accounts().remove(0),
        }
    }

    pub fn traces(&self) -> Vec<SigninTrace> {
        lock(&self.traces).clone()
    }

    /// The demo's sign-in: e-Boekhouden asks for a code at once, so the code entry can be shown; any code of six
    /// characters finishes it. An account that is signed in already stays as it is.
    pub fn sign_in(&self, id: &str) {
        let mut accounts = lock(&self.accounts);
        let Some(view) = accounts.iter_mut().find(|a| a.account.id == id) else {
            return;
        };
        if view.session.is_some() || view.signing_in {
            return;
        }
        view.signing_in = true;
        view.signin = Some(SigninEvent {
            account_id: id.to_owned(),
            step: SigninStep::Code,
            message: None,
        });
        let store = match view.account.store {
            CredentialStore::OnePassword => "1Password",
            CredentialStore::System => "de sleutelhanger",
        };
        lock(&self.traces).insert(
            0,
            SigninTrace {
                account_id: id.to_owned(),
                label: view.account.label.clone(),
                started_at: now_ms(),
                outcome: None,
                lines: trace_lines(&[
                    (0, format!("Inloggegevens gelezen uit {store}")),
                    (412, "Inlogpagina van e-Boekhouden geladen".to_owned()),
                    (980, "Gebruikersnaam en wachtwoord verstuurd".to_owned()),
                    (
                        1_310,
                        "e-Boekhouden vraagt een code uit de authenticator-app".to_owned(),
                    ),
                ]),
            },
        );
    }

    pub fn signin_code(&self, id: &str, code: &str) -> Result<(), crate::EbError> {
        if code.chars().count() < 6 {
            return Err(crate::EbError::Failed {
                message: "Een code heeft minstens 6 tekens.".into(),
            });
        }
        let mut accounts = lock(&self.accounts);
        let Some(view) = accounts
            .iter_mut()
            .find(|a| a.account.id == id && a.signing_in)
        else {
            return Err(crate::EbError::Failed {
                message: "Dit account wacht niet op een code.".into(),
            });
        };
        let now = now_ms();
        view.signing_in = false;
        view.session = Some(SessionView {
            account_id: id.to_owned(),
            label: view.account.label.clone(),
            administration: view.account.administration.clone(),
            started_at: now,
            last_used_at: now,
            expired: false,
        });
        view.signin = Some(SigninEvent {
            account_id: id.to_owned(),
            step: SigninStep::Done,
            message: view.account.administration.clone(),
        });
        self.end_trace(
            id,
            "Done",
            &[
                (2_640, "Code verstuurd; e-Boekhouden nam hem aan".to_owned()),
                (3_020, "Administratie gekozen; ingelogd".to_owned()),
            ],
        );
        Ok(())
    }

    pub fn signin_cancel(&self, id: &str) {
        let mut accounts = lock(&self.accounts);
        let Some(view) = accounts
            .iter_mut()
            .find(|a| a.account.id == id && a.signing_in)
        else {
            return;
        };
        view.signing_in = false;
        view.signin = Some(SigninEvent {
            account_id: id.to_owned(),
            step: SigninStep::Cancelled,
            message: None,
        });
        self.end_trace(id, "Cancelled", &[(2_000, "Geannuleerd".to_owned())]);
    }

    fn end_trace(&self, id: &str, outcome: &str, more: &[(u64, String)]) {
        let mut traces = lock(&self.traces);
        if let Some(trace) = traces
            .iter_mut()
            .find(|t| t.account_id == id && t.outcome.is_none())
        {
            trace.lines.extend(trace_lines(more));
            trace.outcome = Some(outcome.to_owned());
        }
    }

    pub fn menubar_facts(&self, update_waiting: bool) -> menubar::Facts {
        let accounts = lock(&self.accounts);
        let stands = |a: &&AccountView| a.session.as_ref().is_some_and(|s| !s.expired);
        menubar::Facts {
            server_stopped: !self.server_info.running,
            session_expired: accounts
                .iter()
                .any(|a| a.session.as_ref().is_some_and(|s| s.expired)),
            signing_in: accounts.iter().any(|a| a.signing_in),
            running_calls: 0,
            update_waiting,
            signed_in: accounts.iter().filter(stands).count(),
        }
    }

    /// What the app says in the first week, before old contents go for the first time.
    pub fn forgetting_notice(&self) -> String {
        eb_mcp_core::service::forgetting_words(
            eb_mcp_core::state::now_ms() + 5 * 24 * 60 * MINUTE,
            eb_mcp_core::settings::Keep {
                history_days: self.settings.history_days,
                request_days: self.settings.request_days,
            },
        )
    }

    pub fn history(&self, limit: Option<usize>) -> Vec<ApprovalRecord> {
        self.records
            .iter()
            .rev()
            .take(limit.unwrap_or(usize::MAX))
            .map(|d| d.record.clone())
            .collect()
    }

    pub fn detail(&self, id: u64) -> Result<ApprovalDetail, crate::EbError> {
        self.records
            .iter()
            .find(|r| r.record.proposal.id == id)
            .cloned()
            .ok_or_else(|| crate::EbError::Failed {
                message: format!("Voorstel {id} staat niet in de demo."),
            })
    }

    /// Newest first and without bodies, as the live log lists it.
    pub fn log_list(&self) -> Vec<LogEntry> {
        if self.log_cleared.load(Ordering::Relaxed) {
            return Vec::new();
        }
        self.log
            .iter()
            .cloned()
            .map(|entry| match entry {
                LogEntry::Mcp { mut call } => {
                    call.result_json = None;
                    LogEntry::Mcp { call }
                }
                LogEntry::Eb { mut call } => {
                    call.response_json = None;
                    LogEntry::Eb { call }
                }
            })
            .collect()
    }

    pub fn log_get(&self, id: u64) -> Option<LogEntry> {
        self.log
            .iter()
            .find(|entry| match entry {
                LogEntry::Mcp { call } => call.id == id,
                LogEntry::Eb { call } => call.id == id,
            })
            .cloned()
    }
}

fn client(client: McpClient, path: &str, state: LinkState) -> ClientStatus {
    ClientStatus {
        client,
        path: path.into(),
        state,
        error: None,
    }
}

fn accounts(clock: &Clock) -> Vec<AccountView> {
    let session = |label: &str, started: u64, used: u64| SessionView {
        account_id: id_of(label).into(),
        label: label.into(),
        administration: Some(administration(label).into()),
        started_at: clock.minutes_ago(started),
        last_used_at: clock.minutes_ago(used),
        expired: false,
    };
    let view = |label: &'static str,
                username: &str,
                store: CredentialStore,
                op: Option<(&str, &str, &str)>,
                rights: Rights,
                session: Option<SessionView>| AccountView {
        account: Account {
            id: id_of(label).into(),
            label: label.into(),
            username: username.into(),
            store,
            op_ref: op.map(|(r, _, _)| r.to_owned()),
            op_title: op.map(|(_, t, _)| t.to_owned()),
            op_vault: op.map(|(_, _, v)| v.to_owned()),
            administration: Some(administration(label).into()),
            rights,
        },
        session,
        signing_in: false,
        signin: None,
    };
    vec![
        view(
            KORENBLOEM,
            "korenbloem",
            CredentialStore::OnePassword,
            Some((
                "op://demo/korenbloem",
                "e-Boekhouden Korenbloem",
                "Administratie",
            )),
            ALL_ASK,
            Some(session(KORENBLOEM, 62, 14)),
        ),
        // Vrij boeken: bookings go at once, the rest still asks.
        view(
            NOORDLICHT,
            "studio.noordlicht",
            CredentialStore::System,
            None,
            Rights {
                change: Level::Auto,
                ..ALL_ASK
            },
            Some(session(NOORDLICHT, 47, 3)),
        ),
        view(
            VAN_DIJK,
            "vandijk.fietsen",
            CredentialStore::OnePassword,
            Some(("op://demo/vandijk", "e-Boekhouden Van Dijk", "Klanten")),
            rights(Level::Off, Level::Off, Level::Off, Level::Off),
            Some(session(VAN_DIJK, 41, 37)),
        ),
        view(
            GROENRIJK,
            "groenrijk",
            CredentialStore::System,
            None,
            Rights {
                change: Level::Off,
                ..ALL_ASK
            },
            None,
        ),
    ]
}

/// The request log, newest first, and every proposal, oldest first.
fn log_and_records(clock: &Clock) -> (Vec<LogEntry>, Vec<ApprovalDetail>) {
    let mut log = Log {
        entries: Vec::new(),
        next_id: 2301,
    };
    let ledgers = eb("grootboekrekening/gridtable", 212, 18_412).rows(86);
    let vat_codes = eb("btwcode/selectlist", 96, 2_180).rows(14);

    log.add(
        clock,
        call(58, "status", None, 1_240, json!({})).result(json!({ "accounts": 4, "ingelogd": 3 })),
    );
    log.add(
        clock,
        call(
            57,
            "grootboek",
            Some(KORENBLOEM),
            9_860,
            json!({ "account": KORENBLOEM }),
        )
        .eb(vec![ledgers.clone()]),
    );
    log.add(
        clock,
        call(
            55,
            "bankregels",
            Some(KORENBLOEM),
            4_310,
            json!({ "account": KORENBLOEM }),
        )
        .eb(vec![
            eb("bankregel/gridtable", 348, 6_920)
                .query(&[("verwerkt", "false")])
                .rows(12),
        ]),
    );
    let paid = log.add(
        clock,
        call(
            52,
            "mutatie_toevoegen",
            Some(KORENBLOEM),
            612,
            json!({
                "account": KORENBLOEM, "soort": "factuurbetaling_ontvangen", "datum": clock.iso_day(1), "rekening": "1010",
                "bankregel_id": 90_412, "betalingen": [{ "relatie_id": 204, "factuur": "2026-0311", "bedrag": 367.5 }],
            }),
        )
        .proposal(38, Some(Some(47_300)))
        .result(json!({ "status": "uitgevoerd", "voorstel_id": 38, "data": { "mutNr": 2318 } }))
        .eb(vec![
            ledgers.clone(),
            eb("bankregel/90412", 121, 742),
            eb("openpost/gridtable/openpost", 264, 3_104)
                .query(&[("relatieId", "204")])
                .rows(3),
            eb("mutatie", 388, 214)
                .post(json!({ "mutNr": 2318 }))
                .exec(),
            eb("mutatie/nr/2318/model", 142, 1_876).exec(),
        ]),
    );
    let customer = log.add(
        clock,
        call(
            49,
            "relatie_toevoegen",
            Some(KORENBLOEM),
            498,
            json!({ "account": KORENBLOEM, "naam": "Café Het Stadsplein", "code": "STAD01", "plaats": "Amersfoort", "email": "inkoop@example.nl" }),
        )
        .proposal(39, Some(Some(12_400)))
        .result(json!({ "status": "uitgevoerd", "voorstel_id": 39, "data": { "id": 211 } }))
        .eb(vec![
            eb("relatie/search", 174, 96)
                .query(&[("q", "Stadsplein")])
                .rows(0),
            eb("relatie/model", 301, 188)
                .post(json!({ "id": 211 }))
                .exec(),
        ]),
    );
    log.add(
        clock,
        call(
            44,
            "facturen",
            Some(NOORDLICHT),
            11_904,
            json!({ "account": NOORDLICHT, "van": clock.iso_day(30), "tot": clock.iso_day(0) }),
        )
        .eb(vec![
            eb("factuur/normaal/gridtable", 412, 21_660)
                .query(&[("offset", "0"), ("limit", "50")])
                .rows(25),
        ]),
    );
    let expense = log.add(
        clock,
        call(
            43,
            "mutatie_toevoegen",
            Some(NOORDLICHT),
            540,
            json!({
                "account": NOORDLICHT, "soort": "geld_uitgegeven", "datum": clock.iso_day(0), "rekening": "1010",
                "omschrijving": "Lettertypelicentie, jaarabonnement",
                "regels": [{ "tegenrekening": "4810", "bedrag": 228, "btw_code": "HOOG_INK_21" }],
            }),
        )
        .proposal(40, None)
        .result(json!({ "status": "uitgevoerd", "data": { "mutNr": 874 } }))
        .eb(vec![
            ledgers.clone(),
            vat_codes.clone(),
            eb("mutatie", 356, 208).post(json!({ "mutNr": 874 })),
        ]),
    );
    log.add(
        clock,
        call(
            38,
            "mutaties",
            Some(VAN_DIJK),
            48_230,
            json!({ "account": VAN_DIJK, "van": clock.iso_day(90), "tot": clock.iso_day(0) }),
        )
        .eb(vec![
            eb("mutatie/gridtable", 1_420, 96_480)
                .query(&[("offset", "0"), ("limit", "100")])
                .rows(100),
        ]),
    );
    let year = clock.year().to_string();
    log.add(
        clock,
        call(
            37,
            "winst_en_verlies",
            Some(VAN_DIJK),
            6_112,
            json!({ "account": VAN_DIJK, "jaar": clock.year() }),
        )
        .eb(vec![
            eb("rapportage/winstverlies", 684, 12_940)
                .query(&[("jaar", year.as_str())])
                .rows(31),
        ]),
    );
    log.add(
        clock,
        call(31, "btw", Some(GROENRIJK), 164, json!({ "account": GROENRIJK })).failed(format!(
            "{GROENRIJK} is niet ingelogd in EB MCP. Log het account in met inloggen, of in de app bij Accounts."
        )),
    );
    let purchase = log.add(
        clock,
        call(
            26,
            "mutatie_toevoegen",
            Some(KORENBLOEM),
            418,
            json!({
                "account": KORENBLOEM, "soort": "factuur_ontvangen", "datum": clock.iso_day(3), "rekening": "1600", "relatie_id": 187,
                "factuur": "ZH-2026-1187", "termijn": 30, "omschrijving": "Meel en gist, levering week 50", "bedragen": "excl",
                "regels": [
                    { "tegenrekening": "7000", "bedrag": 1840, "btw_code": "LAAG_INK_9" },
                    { "tegenrekening": "4610", "bedrag": 65, "btw_code": "HOOG_INK_21" },
                ],
            }),
        )
        .proposal(41, Some(None))
        .waiting()
        .result(json!({ "status": "wacht", "voorstel_id": 41 }))
        .eb(vec![ledgers, vat_codes, eb("relatie/187", 133, 1_284)]),
    );
    log.add(
        clock,
        call(
            21,
            "open_posten",
            Some(NOORDLICHT),
            3_480,
            json!({ "account": NOORDLICHT, "soort": "debiteuren" }),
        )
        .eb(vec![
            eb("openpost/gridtable/openpost", 296, 5_870)
                .query(&[("soort", "debiteuren")])
                .rows(7),
        ]),
    );
    let invoice = log.add(
        clock,
        call(
            14,
            "factuur_toevoegen",
            Some(KORENBLOEM),
            436,
            json!({
                "account": KORENBLOEM, "relatie_id": 211, "datum": clock.iso_day(0), "termijn": 14, "boeken": true,
                "regels": [
                    { "aantal": 120, "omschrijving": "Desembrood wit", "prijs": 2.35, "btw_code": "LAAG_VERK_9" },
                    { "aantal": 80, "omschrijving": "Krentenbol", "prijs": 0.85, "btw_code": "LAAG_VERK_9" },
                    { "aantal": 1, "omschrijving": "Bezorging week 50", "prijs": 17.5, "btw_code": "HOOG_VERK_21" },
                ],
            }),
        )
        .proposal(42, Some(None))
        .waiting()
        .result(json!({ "status": "wacht", "voorstel_id": 42 }))
        .eb(vec![
            eb("factuur/nextfactuurnummer", 88, 42),
            eb("factuursjabloon/active", 104, 1_920).rows(2),
            eb("relatie/211", 127, 1_310),
        ]),
    );
    log.add(
        clock,
        call(
            9,
            "relaties",
            Some(NOORDLICHT),
            1_062,
            json!({ "account": NOORDLICHT, "zoek": "papierwerk" }),
        )
        .eb(vec![
            eb("relatie/gridtable", 238, 1_844)
                .query(&[("q", "papierwerk")])
                .rows(2),
        ]),
    );
    let mail = log.add(
        clock,
        call(
            6,
            "factuur_mailen",
            Some(NOORDLICHT),
            402,
            json!({ "account": NOORDLICHT, "id": 5141, "aan": "administratie@example.nl" }),
        )
        .proposal(43, Some(None))
        .waiting()
        .result(json!({ "status": "wacht", "voorstel_id": 43 }))
        .eb(vec![
            eb("factuur/5141", 156, 3_420),
            eb("emailsjabloon/gridtable", 118, 2_260).rows(3),
        ]),
    );
    let removal = log.add(
        clock,
        call(
            3,
            "relatie_verwijderen",
            Some(NOORDLICHT),
            388,
            json!({ "account": NOORDLICHT, "id": 96 }),
        )
        .proposal(44, Some(None))
        .waiting()
        .result(json!({ "status": "wacht", "voorstel_id": 44 }))
        .eb(vec![eb("relatie/96", 141, 1_198)]),
    );

    let ago = |hours: u64| Some(clock.minutes_ago(hours * HOUR_MINUTES));
    let d = |days| clock.dutch_day(days);
    let records = vec![
        // Longer ago than the history keeps contents.
        RecordSpec {
            asked_at: ago(120 * 24),
            decided_after_ms: Some(60_000),
            danger: true,
            forgotten: true,
            ..spec(
                12,
                NOORDLICHT,
                "factuur_mailen",
                "Factuur mailen",
                Vec::new(),
                Some(Decision::Approved),
                ApprovalStatus::Done,
            )
        },
        // Nobody knows what came of it, and nobody looked yet.
        RecordSpec {
            asked_at: ago(49),
            decided_after_ms: Some(42_000),
            danger: true,
            note: Some("Er kwam geen duidelijk antwoord van e-Boekhouden. De mail kan dus al verstuurd zijn. Kijk eerst in e-Boekhouden bij wat er is verstuurd."),
            ..spec(
                32,
                NOORDLICHT,
                "factuur_mailen",
                "Factuur «2026-0139» mailen naar «inkoop@example.nl»",
                lines(&[
                    ("Aan", "«inkoop@example.nl»"),
                    ("Onderwerp", "«Factuur 2026-0139 van Studio Noordlicht»"),
                    ("Bijlage", "factuur «2026-0139» als pdf"),
                ]),
                Some(Decision::Approved),
                ApprovalStatus::Unknown,
            )
        },
        RecordSpec {
            asked_at: ago(27),
            decided_after_ms: Some(95_000),
            bulk: true,
            ..spec(
                33,
                KORENBLOEM,
                "relatie_wijzigen",
                "Relatie wijzigen: «Zorgcentrum De Linde»",
                lines(&[
                    ("Relatie", "«Zorgcentrum De Linde»"),
                    ("Betalingstermijn", "14 dagen wordt 30 dagen"),
                    ("E-mail", "«crediteuren@example.nl»"),
                ]),
                Some(Decision::Approved),
                ApprovalStatus::Done,
            )
        },
        RecordSpec {
            asked_at: ago(26),
            ..spec(
                34,
                NOORDLICHT,
                "mutatie_toevoegen",
                "Mutatie toevoegen: Memoriaal",
                vec![
                    ("Soort", "Memoriaal".into()),
                    ("Datum", d(1)),
                    ("Omschrijving", "«Afschrijving camera-uitrusting, december»".into()),
                    ("Regel 1", "185,00 op «4300 Afschrijvingen», btw «Geen btw»".into()),
                    ("Totaal", "185,00".into()),
                ],
                Some(Decision::Auto),
                ApprovalStatus::Done,
            )
        },
        RecordSpec {
            asked_at: ago(25),
            decided_after_ms: Some(38_000),
            error: Some("e-Boekhouden weigerde de factuur: «factuurnummer 2026-0316 bestaat al.»"),
            ..spec(
                35,
                KORENBLOEM,
                "factuur_toevoegen",
                "Factuur «2026-0316» toevoegen",
                vec![
                    ("Relatie", "198 «Hotel De Eik»".into()),
                    ("Factuurnummer", "«2026-0316»".into()),
                    ("Datum", d(1)),
                    ("Betalingstermijn", "14 dagen".into()),
                    ("Boeken", "meteen als mutatie Factuur verstuurd".into()),
                ],
                Some(Decision::Approved),
                ApprovalStatus::Failed,
            )
        },
        RecordSpec {
            asked_at: ago(24),
            decided_after_ms: Some(140_000),
            remark: Some("Dit is onderhoud aan de oven, geen vracht. Boek het op 4500 Onderhoud inventaris."),
            ..spec(
                36,
                KORENBLOEM,
                "mutatie_toevoegen",
                "Mutatie toevoegen: Factuur ontvangen",
                vec![
                    ("Soort", "Factuur ontvangen".into()),
                    ("Datum", d(1)),
                    ("Rekening", "«1600 Crediteuren»".into()),
                    ("Factuur", "«KV-88214»".into()),
                    ("Bedragen", "excl. btw".into()),
                    ("Regel 1", "412,00 op «4610 Vrachtkosten», btw «BTW hoog 21% inkopen»".into()),
                    ("Totaal", "498,52".into()),
                ],
                Some(Decision::Returned),
                ApprovalStatus::Returned,
            )
        },
        RecordSpec {
            danger: true,
            asked_at: ago(22),
            decided_after_ms: Some(21_000),
            ..spec(
                37,
                NOORDLICHT,
                "mutatie_verwijderen",
                "Mutatie 861 verwijderen",
                vec![
                    ("Mutatie", "nr 861".into()),
                    ("Soort", "Geld uitgegeven".into()),
                    ("Datum", d(6)),
                    ("Bedrag", "49,00".into()),
                    ("Rekening", "«1010 Bank» tegen «4810 Software en licenties»".into()),
                    ("Omschrijving", "«Stockfoto-abonnement»".into()),
                ],
                Some(Decision::Refused),
                ApprovalStatus::Refused,
            )
        },
        RecordSpec {
            entry: Some(paid),
            body: Some(json!({ "soort": "FactuurbetalingOntvangen", "rekening": "1010", "bankregelId": 90_412 })),
            ..spec(
                38,
                KORENBLOEM,
                "mutatie_toevoegen",
                "Mutatie toevoegen: Factuurbetaling ontvangen",
                vec![
                    ("Soort", "Factuurbetaling ontvangen".into()),
                    ("Datum", d(1)),
                    ("Rekening", "«1010 Bank»".into()),
                    ("Betaling 1", "367,50 van relatie 204 «Zorgcentrum De Linde», factuur «2026-0311»".into()),
                    ("Totaal", "367,50".into()),
                    (
                        "Bankregel",
                        format!("deze boeking verwerkt hem: 367,50 van {} (id 90412): «Zorgcentrum De Linde, factuur 2026-0311»", d(1)),
                    ),
                ],
                Some(Decision::Approved),
                ApprovalStatus::Done,
            )
        },
        RecordSpec {
            entry: Some(customer),
            ..spec(
                39,
                KORENBLOEM,
                "relatie_toevoegen",
                "Relatie toevoegen: «Café Het Stadsplein»",
                lines(&[
                    ("Naam", "«Café Het Stadsplein»"),
                    ("Code", "«STAD01»"),
                    ("Plaats", "«Amersfoort»"),
                    ("E-mail", "«inkoop@example.nl»"),
                ]),
                Some(Decision::Approved),
                ApprovalStatus::Done,
            )
        },
        RecordSpec {
            entry: Some(expense),
            ..spec(
                40,
                NOORDLICHT,
                "mutatie_toevoegen",
                "Mutatie toevoegen: Geld uitgegeven",
                vec![
                    ("Soort", "Geld uitgegeven".into()),
                    ("Datum", d(0)),
                    ("Rekening", "«1010 Bank»".into()),
                    ("Omschrijving", "«Lettertypelicentie, jaarabonnement»".into()),
                    ("Bedragen", "incl. btw".into()),
                    ("Regel 1", "228,00 op «4810 Software en licenties», btw «BTW hoog 21% inkopen»".into()),
                    ("Totaal", "228,00".into()),
                ],
                Some(Decision::Auto),
                ApprovalStatus::Done,
            )
        },
        RecordSpec {
            entry: Some(purchase),
            ..spec(
                41,
                KORENBLOEM,
                "mutatie_toevoegen",
                "Mutatie toevoegen: Factuur ontvangen",
                vec![
                    ("Soort", "Factuur ontvangen".into()),
                    ("Datum", d(3)),
                    ("Rekening", "«1600 Crediteuren»".into()),
                    ("Relatie", "187 «Molen De Hoop»".into()),
                    ("Factuur", "«ZH-2026-1187»".into()),
                    ("Betalingstermijn", "30 dagen".into()),
                    ("Omschrijving", "«Meel en gist, levering week 50»".into()),
                    ("Bedragen", "excl. btw".into()),
                    ("Regel 1", "1.840,00 op «7000 Inkopen grondstoffen», btw «BTW laag 9% inkopen»".into()),
                    ("Regel 2", "65,00 op «4610 Vrachtkosten», btw «BTW hoog 21% inkopen»".into()),
                    ("Totaal", "2.084,25".into()),
                ],
                None,
                ApprovalStatus::Waiting,
            )
        },
        RecordSpec {
            entry: Some(invoice),
            ..spec(
                42,
                KORENBLOEM,
                "factuur_toevoegen",
                "Factuur «2026-0318» toevoegen",
                vec![
                    ("Relatie", "211 «Café Het Stadsplein»".into()),
                    ("Factuurnummer", "«2026-0318»".into()),
                    ("Datum", d(0)),
                    ("Betalingstermijn", "14 dagen".into()),
                    ("Factuursjabloon", "«Standaard»".into()),
                    ("Regel 1", "120 x voor 2,35 per stuk excl. btw (btw «BTW laag 9% verkopen»), op «8000 Omzet»: «Desembrood wit»".into()),
                    ("Regel 2", "80 x voor 0,85 per stuk excl. btw (btw «BTW laag 9% verkopen»), op «8000 Omzet»: «Krentenbol»".into()),
                    ("Regel 3", "1 x voor 17,50 per stuk excl. btw (btw «BTW hoog 21% verkopen»), op «8000 Omzet»: «Bezorging week 50»".into()),
                    ("Totaal incl. btw", "402,68".into()),
                    ("Totaal excl. btw", "367,50".into()),
                    ("Boeken", "meteen als mutatie Factuur verstuurd".into()),
                ],
                None,
                ApprovalStatus::Waiting,
            )
        },
        RecordSpec {
            danger: true,
            entry: Some(mail),
            revision: 2,
            ..spec(
                43,
                NOORDLICHT,
                "factuur_mailen",
                "Factuur «2026-0141» mailen naar «administratie@example.nl»",
                lines(&[
                    // A look after the first yes found something else: it waits again, as another version.
                    (
                        "Let op, veranderd",
                        "in e-Boekhouden is dit nu anders dan wat je eerder zag. Er is niets verstuurd.\ntotaal van de factuur: was 1.210,00, is nu 1.089,00",
                    ),
                    ("Aan", "«administratie@example.nl»"),
                    ("Van", "«Studio Noordlicht» <«facturen@example.nl»>"),
                    ("Onderwerp", "«Factuur 2026-0141 van Studio Noordlicht»"),
                    (
                        "Bericht",
                        "«Beste administratie, in de bijlage vind je factuur 2026-0141 voor het ontwerp van de jaarkalender. Met vriendelijke groet, Studio Noordlicht»",
                    ),
                    ("Bijlage", "factuur «2026-0141» als pdf"),
                    ("Gevolg", "dit verstuurt echte e-mail en is niet terug te draaien"),
                ]),
                None,
                ApprovalStatus::Waiting,
            )
        },
        RecordSpec {
            danger: true,
            entry: Some(removal),
            ..spec(
                44,
                NOORDLICHT,
                "relatie_verwijderen",
                "Relatie verwijderen: «Drukkerij Papierwerk (dubbel)»",
                lines(&[
                    ("Relatie", "«Drukkerij Papierwerk (dubbel)»"),
                    ("Code", "«DRUK02»"),
                    ("Plaats", "«Zwolle»"),
                    (
                        "Gevolg",
                        "de relatie verdwijnt uit de administratie; dit is niet terug te draaien. e-Boekhouden kan weigeren als er nog boekingen aan hangen.",
                    ),
                ]),
                None,
                ApprovalStatus::Waiting,
            )
        },
    ]
    .into_iter()
    .map(|spec| record(clock, spec))
    .collect();

    let mut entries = log.entries;
    // Newest first, as the app lists them.
    entries.reverse();
    (entries, records)
}

/// The Dashboard's counts, from the same log.
fn stats(clock: &Clock, log: &[LogEntry]) -> Stats {
    let mcp: Vec<&McpCall> = log
        .iter()
        .filter_map(|e| match e {
            LogEntry::Mcp { call } => Some(call),
            LogEntry::Eb { .. } => None,
        })
        .collect();
    let eb: Vec<&EbCall> = log
        .iter()
        .filter_map(|e| match e {
            LogEntry::Eb { call } => Some(call),
            LogEntry::Mcp { .. } => None,
        })
        .collect();
    let named = |of: &dyn Fn(&McpCall) -> Option<String>| -> Vec<NamedCount> {
        // Counted in the order names first appear (the log is newest first), then sorted by count; a stable sort
        // keeps that order among equals.
        let mut order: Vec<String> = Vec::new();
        let mut counts: BTreeMap<String, (u32, u32)> = BTreeMap::new();
        for call in &mcp {
            if let Some(name) = of(call) {
                if !counts.contains_key(&name) {
                    order.push(name.clone());
                }
                let count = counts.entry(name).or_default();
                count.0 += 1;
                count.1 += call.calls.len() as u32;
            }
        }
        let mut list: Vec<NamedCount> = order
            .into_iter()
            .map(|name| {
                let (count, eb) = counts[&name];
                NamedCount { name, count, eb }
            })
            .collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.count));
        list
    };
    let mut durations: Vec<u64> = eb.iter().map(|e| e.duration_ms).collect();
    durations.sort_unstable();
    let errors = mcp.iter().filter(|e| e.outcome == Outcome::Error).count() as u32;
    let this_hour = clock.now / 3_600_000;
    let mut paths: Vec<&str> = Vec::new();
    for call in &eb {
        if !paths.contains(&call.path.as_str()) {
            paths.push(&call.path);
        }
    }
    let mut endpoints: Vec<EndpointStats> = paths
        .into_iter()
        .map(|path| {
            let own: Vec<&&EbCall> = eb.iter().filter(|e| e.path == path).collect();
            let count = own.len() as u64;
            EndpointStats {
                path: path.to_owned(),
                count: count as u32,
                avg_ms: (own.iter().map(|e| e.duration_ms).sum::<u64>() as f64 / count as f64)
                    .round() as u64,
                p95_ms: own.iter().map(|e| e.duration_ms).max().unwrap_or(0),
                errors: 0,
                bytes: own.iter().map(|e| e.bytes).sum(),
            }
        })
        .collect();
    endpoints.sort_by_key(|a| std::cmp::Reverse(a.count));
    Stats {
        started_at: clock.minutes_ago(63),
        mcp: mcp.len() as u32,
        eb: eb.len() as u32,
        errors,
        bytes_in: eb.iter().map(|e| e.bytes).sum(),
        bytes_out: mcp.iter().map(|e| e.bytes).sum(),
        avg_ms: (durations.iter().sum::<u64>() as f64 / durations.len() as f64).round() as u64,
        p95_ms: durations
            .get((durations.len() as f64 * 0.95).floor() as usize)
            .copied()
            .unwrap_or(0),
        minutes: Vec::new(),
        hours: vec![StatsBucket {
            at: this_hour,
            eb: eb.len() as u32,
            mcp: mcp.len() as u32,
            errors,
        }],
        hours_from: Some(this_hour),
        endpoints,
        tools: named(&|e| Some(e.tool.clone())),
        clients: named(&|e| Some(e.client.clone())),
        accounts: named(&|e| e.account.clone()),
        statuses: vec![NamedCount {
            name: "200".into(),
            count: eb.len() as u32,
            eb: eb.len() as u32,
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_holds_what_the_screens_need() {
        let demo = Demo::at(1_800_000_000_000);
        assert_eq!(demo.accounts().len(), 4);
        assert_eq!(
            demo.accounts()
                .iter()
                .filter(|a| a.session.is_some())
                .count(),
            3
        );
        // The five that wait, oldest first: four proposals and the statement.
        assert_eq!(
            demo.queue.iter().map(|p| p.id).collect::<Vec<_>>(),
            vec![41, 42, 43, 44, STATEMENT_ID]
        );
        // Fifteen proposals in the history, newest first.
        let history = demo.history(None);
        assert_eq!(history.len(), 15);
        // One of each new screen: cleaned up, unknown, and one that waits as another version.
        assert!(history[14].forgotten && history[14].proposal.lines.is_empty());
        assert_eq!(history[13].status, ApprovalStatus::Unknown);
        assert_eq!(demo.queue[2].revision, 2);
        assert!(demo.forgetting_notice().contains("90 dagen"));
        assert_eq!(history[0].proposal.id, STATEMENT_ID);
        assert_eq!(demo.history(Some(3)).len(), 3);
        // Sixteen MCP calls, numbered from 2301, newest first.
        let mcp: Vec<u64> = demo
            .log
            .iter()
            .filter_map(|e| match e {
                LogEntry::Mcp { call } => Some(call.id),
                LogEntry::Eb { .. } => None,
            })
            .collect();
        assert_eq!(mcp.len(), 16);
        assert_eq!(*mcp.last().unwrap(), 2301);
        assert_eq!(demo.stats.mcp, 16);
        assert_eq!(demo.stats.errors, 1);
        assert_eq!(demo.stats.eb as usize, demo.log.len() - 16);
    }

    #[test]
    fn the_demo_sign_in_asks_for_a_code_and_then_signs_in() {
        let demo = Demo::at(1_800_000_000_000);
        let id = "demo-groenrijk";
        demo.sign_in(id);
        let view = demo.account(id);
        assert!(view.signing_in);
        assert_eq!(view.signin.unwrap().step, SigninStep::Code);
        assert!(demo.signin_code(id, "12").is_err());
        demo.signin_code(id, "123456").unwrap();
        let view = demo.account(id);
        assert!(!view.signing_in && view.session.is_some());
        assert_eq!(view.signin.unwrap().step, SigninStep::Done);
        let trace = &demo.traces()[0];
        assert_eq!(trace.outcome.as_deref(), Some("Done"));
        assert!(trace.lines.iter().all(|l| !l.text.contains("123456")));
        // An account that is signed in stays as it is.
        demo.sign_in("demo-korenbloem");
        assert!(!demo.account("demo-korenbloem").signing_in);
    }

    #[test]
    fn the_statement_sheet_changes_as_it_does_live() {
        let demo = Demo::at(1_800_000_000_000);
        let view = demo.statement(STATEMENT_ID).unwrap();
        // The header line comes first, before the start line; fourteen lines with a date and an amount.
        assert_eq!(view.rows.len(), 15);
        assert_eq!(view.rows[0].out, Some(LineOut::BeforeStart));
        assert_eq!(view.ledgers.len(), 2);
        // The client's rule leaves out the transfer to the savings account.
        assert_eq!(view.rules.len(), 1);
        assert_eq!(view.rules[0].count, 1);
        assert_eq!(view.totals.included, 13);
        assert!(demo.statement(41).is_err());

        let view = demo
            .statement_edit(
                STATEMENT_ID,
                view.revision,
                statement::Edit::Tick {
                    lines: vec![view.rows[1].line as usize],
                    included: false,
                },
            )
            .unwrap();
        assert_eq!((view.totals.included, view.revision), (12, 2));
        // On the sheet as it was before that, nothing is changed any more.
        let late = demo.statement_edit(STATEMENT_ID, 1, statement::Edit::ClearTicks);
        assert!(late.is_err());
        // The queue says what the sheet says.
        let proposal = demo
            .queue()
            .into_iter()
            .find(|p| p.id == STATEMENT_ID)
            .unwrap();
        assert_eq!(proposal.statement.unwrap().included, 12);
        assert_eq!(proposal.revision, 2);
    }

    #[test]
    fn an_approved_call_shows_its_wait_and_both_phases() {
        let demo = Demo::at(1_800_000_000_000);
        let detail = demo.detail(38).unwrap();
        let entry = demo
            .log
            .iter()
            .find_map(|e| match e {
                LogEntry::Mcp { call } if call.proposal == Some(38) => Some(call.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(entry.waited_ms, 47_300);
        assert_eq!(entry.calls.len(), 5, "three before the wait, two after");
        assert_eq!(
            detail.record.proposal.asked_at,
            entry.wait_started_at.unwrap()
        );
        assert_eq!(
            detail.record.decided_at,
            Some(entry.wait_started_at.unwrap() + 47_300)
        );
        assert!(detail.args_json.contains("factuurbetaling_ontvangen"));
        // The list leaves the bodies out; one entry has them.
        let listed = demo
            .log_list()
            .into_iter()
            .find_map(|e| match e {
                LogEntry::Mcp { call } if call.id == entry.id => Some(call),
                _ => None,
            })
            .unwrap();
        assert_eq!(listed.result_json, None);
        assert!(matches!(
            demo.log_get(entry.id),
            Some(LogEntry::Mcp { call }) if call.result_json.is_some()
        ));
        assert!(demo.detail(1).is_err());
    }
}
