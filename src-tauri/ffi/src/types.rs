//! The records and enums Swift sees, each with its conversion from the core's own type. The conversions name every
//! field of the core's type (no `..`), so a field added in the core breaks this build until Swift gets it too.
//!
//! Counts and sizes are `u64` (UniFFI has no `usize`), ids of accounts are strings (a UUID, or a fixed name in the
//! demo), and what an AI client sent or got back as free JSON stays JSON text (`*_json`), pretty-printed.

use eb_mcp_core::{
    accounts, approvals, connect, creds, menubar, reqlog, service, settings, signin, state,
    statement,
};

use crate::EbError;

fn n(value: usize) -> u64 {
    value as u64
}

fn index(value: u64) -> Result<usize, EbError> {
    usize::try_from(value).map_err(|_| EbError::Failed {
        message: format!("{value} is geen geldig nummer"),
    })
}

/// Free JSON as text, the way the app shows it.
pub(crate) fn json(value: &serde_json::Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

fn pairs(list: Vec<(String, String)>) -> Vec<KeyValue> {
    list.into_iter()
        .map(|(key, value)| KeyValue { key, value })
        .collect()
}

// ---------------------------------------------------------------- server and menu bar

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ServerInfo {
    pub url: String,
    /// The last characters of the MCP token; the token itself only through `token_reveal`.
    pub token_tail: String,
    pub running: bool,
    pub error: Option<String>,
    pub sessions: u64,
    pub log_count: u64,
    pub tool_count: u64,
}

impl From<service::ServerInfo> for ServerInfo {
    fn from(info: service::ServerInfo) -> Self {
        let service::ServerInfo {
            url,
            token_tail,
            running,
            error,
            sessions,
            log_count,
            tool_count,
        } = info;
        Self {
            url,
            token_tail,
            running,
            error,
            sessions: n(sessions),
            log_count: n(log_count),
            tool_count: n(tool_count),
        }
    }
}

/// The state the menu-bar icon shows; the first that holds wins (`eb_mcp_core::menubar::State`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MenubarState {
    Stopped,
    Attention,
    SigningIn,
    Busy,
    Update,
    SignedIn,
    SignedOut,
}

impl From<menubar::State> for MenubarState {
    fn from(state: menubar::State) -> Self {
        match state {
            menubar::State::Stopped => Self::Stopped,
            menubar::State::Attention => Self::Attention,
            menubar::State::SigningIn => Self::SigningIn,
            menubar::State::Busy => Self::Busy,
            menubar::State::Update => Self::Update,
            menubar::State::SignedIn => Self::SignedIn,
            menubar::State::SignedOut => Self::SignedOut,
        }
    }
}

/// What the menu-bar item shows now: its state, the count of changes that wait next to it, and the tooltip.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MenubarLook {
    pub state: MenubarState,
    /// The count of changes that wait; none when nothing waits.
    pub title: Option<String>,
    pub tooltip: String,
    /// How long to wait before asking again without an event, in milliseconds: a frame of the dots while busy.
    pub recheck_ms: u64,
}

// ---------------------------------------------------------------- accounts

/// Where the password of an account comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CredentialStore {
    OnePassword,
    /// The Keychain, read after Touch ID.
    System,
}

impl From<accounts::Store> for CredentialStore {
    fn from(store: accounts::Store) -> Self {
        match store {
            accounts::Store::OnePassword => Self::OnePassword,
            accounts::Store::System => Self::System,
        }
    }
}

impl From<CredentialStore> for accounts::Store {
    fn from(store: CredentialStore) -> Self {
        match store {
            CredentialStore::OnePassword => Self::OnePassword,
            CredentialStore::System => Self::System,
        }
    }
}

/// How far AI clients may go with one kind of change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Level {
    Off,
    Ask,
    Auto,
}

impl From<accounts::Level> for Level {
    fn from(level: accounts::Level) -> Self {
        match level {
            accounts::Level::Off => Self::Off,
            accounts::Level::Ask => Self::Ask,
            accounts::Level::Auto => Self::Auto,
        }
    }
}

impl From<Level> for accounts::Level {
    fn from(level: Level) -> Self {
        match level {
            Level::Off => Self::Off,
            Level::Ask => Self::Ask,
            Level::Auto => Self::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Rights {
    pub change: Level,
    pub delete: Level,
    pub send: Level,
    pub heavy: Level,
}

impl From<accounts::Rights> for Rights {
    fn from(rights: accounts::Rights) -> Self {
        let accounts::Rights {
            change,
            delete,
            send,
            heavy,
        } = rights;
        Self {
            change: change.into(),
            delete: delete.into(),
            send: send.into(),
            heavy: heavy.into(),
        }
    }
}

impl From<Rights> for accounts::Rights {
    fn from(rights: Rights) -> Self {
        let Rights {
            change,
            delete,
            send,
            heavy,
        } = rights;
        Self {
            change: change.into(),
            delete: delete.into(),
            send: send.into(),
            heavy: heavy.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Account {
    pub id: String,
    pub label: String,
    pub username: String,
    pub store: CredentialStore,
    pub op_ref: Option<String>,
    pub op_title: Option<String>,
    pub op_vault: Option<String>,
    pub administration: Option<String>,
    pub rights: Rights,
}

impl From<accounts::Account> for Account {
    fn from(account: accounts::Account) -> Self {
        let accounts::Account {
            id,
            label,
            username,
            store,
            op_ref,
            op_title,
            op_vault,
            administration,
            rights,
            less: _,
            // Of the server only: the app asks in its own window.
            card_first: _,
        } = account;
        Self {
            id: id.to_string(),
            label,
            username,
            store: store.into(),
            op_ref,
            op_title,
            op_vault,
            administration,
            rights: rights.into(),
        }
    }
}

/// What the account sheet sends to add or change an account. The password goes alongside, never in here.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AccountInput {
    pub label: String,
    pub username: String,
    pub store: CredentialStore,
    pub op_ref: Option<String>,
    pub op_title: Option<String>,
    pub op_vault: Option<String>,
    pub rights: Rights,
}

impl From<AccountInput> for accounts::AccountInput {
    fn from(input: AccountInput) -> Self {
        let AccountInput {
            label,
            username,
            store,
            op_ref,
            op_title,
            op_vault,
            rights,
        } = input;
        Self {
            label,
            username,
            store: store.into(),
            op_ref,
            op_title,
            op_vault,
            rights: rights.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SessionView {
    pub account_id: String,
    pub label: String,
    pub administration: Option<String>,
    pub started_at: u64,
    /// When an AI client last used the session, or when it was signed in; idle sign-out counts from here.
    pub last_used_at: u64,
    pub expired: bool,
}

impl From<state::SessionView> for SessionView {
    fn from(view: state::SessionView) -> Self {
        let state::SessionView {
            account_id,
            label,
            administration,
            started_at,
            last_used_at,
            expired,
        } = view;
        Self {
            account_id: account_id.to_string(),
            label,
            administration,
            started_at,
            last_used_at,
            expired,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SigninStep {
    Queued,
    Credentials,
    Submit,
    Code,
    Administration,
    Done,
    Failed,
    Unknown,
    Cancelled,
}

impl From<signin::Step> for SigninStep {
    fn from(step: signin::Step) -> Self {
        match step {
            signin::Step::Queued => Self::Queued,
            signin::Step::Credentials => Self::Credentials,
            signin::Step::Submit => Self::Submit,
            signin::Step::Code => Self::Code,
            signin::Step::Administration => Self::Administration,
            signin::Step::Done => Self::Done,
            signin::Step::Failed => Self::Failed,
            signin::Step::Unknown => Self::Unknown,
            signin::Step::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SigninEvent {
    pub account_id: String,
    pub step: SigninStep,
    pub message: Option<String>,
}

impl From<signin::SigninEvent> for SigninEvent {
    fn from(event: signin::SigninEvent) -> Self {
        let signin::SigninEvent {
            account_id,
            step,
            message,
        } = event;
        Self {
            account_id: account_id.to_string(),
            step: step.into(),
            message,
        }
    }
}

/// An account with what is happening to it right now.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AccountView {
    pub account: Account,
    pub session: Option<SessionView>,
    pub signing_in: bool,
    /// The newest step of this account's latest sign-in since EB MCP started, its end state included.
    pub signin: Option<SigninEvent>,
}

impl From<service::AccountView> for AccountView {
    fn from(view: service::AccountView) -> Self {
        let service::AccountView {
            account,
            session,
            signing_in,
            signin,
        } = view;
        Self {
            account: account.into(),
            session: session.map(Into::into),
            signing_in,
            signin: signin.map(Into::into),
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TraceLine {
    pub ms: u64,
    pub text: String,
}

/// A sign-in as Instellingen › Diagnose shows it. Holds no password, code or cookie.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SigninTrace {
    pub account_id: String,
    pub label: String,
    pub started_at: u64,
    pub outcome: Option<String>,
    pub lines: Vec<TraceLine>,
}

impl From<signin::Trace> for SigninTrace {
    fn from(trace: signin::Trace) -> Self {
        let signin::Trace {
            account_id,
            label,
            started_at,
            outcome,
            lines,
        } = trace;
        Self {
            account_id: account_id.to_string(),
            label,
            started_at,
            outcome,
            lines: lines
                .into_iter()
                .map(|signin::TraceLine { ms, text }| TraceLine { ms, text })
                .collect(),
        }
    }
}

/// A login in 1Password, as the picker shows it. Never carries a password.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct OpItem {
    pub reference: String,
    pub title: String,
    pub vault: String,
    pub username: String,
    /// The item is for e-Boekhouden: its website or title says so.
    pub suggested: bool,
}

impl From<creds::OpItem> for OpItem {
    fn from(item: creds::OpItem) -> Self {
        let creds::OpItem {
            reference,
            title,
            vault,
            username,
            suggested,
        } = item;
        Self {
            reference,
            title,
            vault,
            username,
            suggested,
        }
    }
}

/// Why the 1Password list could not be read. The picker shows a fitting notice per kind.
#[derive(Clone, Debug, PartialEq, uniffi::Error)]
pub enum OpListError {
    /// No `op` binary on this machine.
    Missing,
    /// 1Password is locked, or the user declined the prompt.
    Locked,
    Other {
        message: String,
    },
}

impl std::fmt::Display for OpListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("De 1Password-CLI ontbreekt"),
            Self::Locked => f.write_str("1Password is vergrendeld"),
            Self::Other { message } => f.write_str(message),
        }
    }
}

impl From<creds::OpListError> for OpListError {
    fn from(error: creds::OpListError) -> Self {
        match error {
            creds::OpListError::Missing => Self::Missing,
            creds::OpListError::Locked => Self::Locked,
            creds::OpListError::Other(message) => Self::Other { message },
        }
    }
}

// ---------------------------------------------------------------- settings

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

impl From<settings::Appearance> for Appearance {
    fn from(appearance: settings::Appearance) -> Self {
        match appearance {
            settings::Appearance::System => Self::System,
            settings::Appearance::Light => Self::Light,
            settings::Appearance::Dark => Self::Dark,
        }
    }
}

impl From<Appearance> for settings::Appearance {
    fn from(appearance: Appearance) -> Self {
        match appearance {
            Appearance::System => Self::System,
            Appearance::Light => Self::Light,
            Appearance::Dark => Self::Dark,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Settings {
    pub idle_minutes: u32,
    pub keep_signed_in: bool,
    pub appearance: Appearance,
    pub show_in_dock: bool,
    pub notify_approvals: bool,
    pub wait_for_approval: bool,
    pub wait_minutes: u32,
    /// How many days the history of approvals keeps the contents of a change: 30, 90, 180 or 365.
    pub history_days: u32,
    /// How many days a call stays in the request log: 7, 14, 30 or 90.
    pub request_days: u32,
}

impl From<settings::Settings> for Settings {
    fn from(value: settings::Settings) -> Self {
        let settings::Settings {
            idle_minutes,
            keep_signed_in,
            appearance,
            show_in_dock,
            notify_approvals,
            wait_for_approval,
            wait_minutes,
            history_days,
            request_days,
        } = value;
        Self {
            idle_minutes,
            keep_signed_in,
            appearance: appearance.into(),
            show_in_dock,
            notify_approvals,
            wait_for_approval,
            wait_minutes,
            history_days,
            request_days,
        }
    }
}

impl From<Settings> for settings::Settings {
    fn from(value: Settings) -> Self {
        let Settings {
            idle_minutes,
            keep_signed_in,
            appearance,
            show_in_dock,
            notify_approvals,
            wait_for_approval,
            wait_minutes,
            history_days,
            request_days,
        } = value;
        Self {
            idle_minutes,
            keep_signed_in,
            appearance: appearance.into(),
            show_in_dock,
            notify_approvals,
            wait_for_approval,
            wait_minutes,
            history_days,
            request_days,
        }
    }
}

// ---------------------------------------------------------------- approvals

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ProposalLine {
    pub label: String,
    pub value: String,
}

/// A file from this computer that a change sends to e-Boekhouden.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Attachment {
    pub path: String,
    pub name: String,
    pub size: u64,
    /// The media type when the preview can show it, told from the bytes.
    pub kind: Option<String>,
    pub fingerprint: String,
    /// Whether the file may be opened in its own app: only a PDF or an image.
    pub openable: bool,
}

impl From<approvals::Attachment> for Attachment {
    fn from(file: approvals::Attachment) -> Self {
        let approvals::Attachment {
            path,
            name,
            size,
            kind,
            fingerprint,
            openable,
            sent: _,
        } = file;
        Self {
            path,
            name,
            size,
            kind,
            fingerprint,
            openable,
        }
    }
}

/// What a proposal says of its statement without the lines.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StatementInfo {
    pub file_name: String,
    pub lines: u64,
    pub included: u64,
}

impl From<statement::Info> for StatementInfo {
    fn from(info: statement::Info) -> Self {
        let statement::Info {
            file_name,
            lines,
            included,
            // What only Gideon shows.
            skipped: _,
            unreadable: _,
            edition: _,
            giver: _,
        } = info;
        Self {
            file_name,
            lines: n(lines),
            included: n(included),
        }
    }
}

/// What a tool wants to do, as the user sees it before deciding.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Proposal {
    pub id: u64,
    pub account_id: String,
    pub account: String,
    /// The AI client that asked ("Claude", "Cursor").
    pub client: String,
    pub tool: String,
    pub title: String,
    pub lines: Vec<ProposalLine>,
    /// Anything but adding and changing (deleting, sending, what reaches far).
    pub danger: bool,
    pub asked_at: u64,
    pub file: Option<Attachment>,
    pub statement: Option<StatementInfo>,
    /// Which version of the proposal this is: a yes names it, and a remark that sends it back. It goes up when a look
    /// finds something else in e-Boekhouden, and with every change on the sheet of a statement.
    pub revision: u64,
    /// Until when it waits for the user.
    pub expires_at: Option<u64>,
}

/// A proposal the user saw, as it was then.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ShownProposal {
    pub id: u64,
    pub revision: u64,
}

impl From<approvals::Proposal> for Proposal {
    fn from(proposal: approvals::Proposal) -> Self {
        let approvals::Proposal {
            id,
            account_id,
            account,
            client,
            tool,
            title,
            lines,
            danger,
            asked_at,
            file,
            statement,
            revision,
            // Its lines say it too.
            stopped: _,
            // For an app of the owner on a server.
            label: _,
            batch: _,
            expires_at,
        } = proposal;
        Self {
            id,
            account_id: account_id.to_string(),
            account,
            client,
            tool,
            title: title.to_string(),
            lines: lines
                .into_iter()
                .map(|approvals::Line { label, value }| ProposalLine {
                    label: label.to_string(),
                    value: value.to_string(),
                })
                .collect(),
            danger,
            asked_at,
            file: file.map(Into::into),
            statement: statement.map(Into::into),
            revision,
            expires_at,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Decision {
    Approved,
    Refused,
    Auto,
    Lapsed,
    Withdrawn,
    Returned,
}

impl From<approvals::Decision> for Decision {
    fn from(decision: approvals::Decision) -> Self {
        match decision {
            approvals::Decision::Approved => Self::Approved,
            approvals::Decision::Refused => Self::Refused,
            approvals::Decision::Auto => Self::Auto,
            approvals::Decision::Lapsed => Self::Lapsed,
            approvals::Decision::Withdrawn => Self::Withdrawn,
            approvals::Decision::Returned => Self::Returned,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ApprovalStatus {
    Waiting,
    Running,
    Done,
    Failed,
    Unknown,
    Refused,
    Lapsed,
    Withdrawn,
    Returned,
}

impl From<approvals::Status> for ApprovalStatus {
    fn from(status: approvals::Status) -> Self {
        match status {
            approvals::Status::Waiting => Self::Waiting,
            approvals::Status::Running => Self::Running,
            approvals::Status::Done => Self::Done,
            approvals::Status::Failed => Self::Failed,
            approvals::Status::Unknown => Self::Unknown,
            approvals::Status::Refused => Self::Refused,
            approvals::Status::Lapsed => Self::Lapsed,
            approvals::Status::Withdrawn => Self::Withdrawn,
            approvals::Status::Returned => Self::Returned,
        }
    }
}

/// A proposal in the history, without the technical data.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ApprovalRecord {
    pub proposal: Proposal,
    pub decided_at: Option<u64>,
    pub decision: Option<Decision>,
    pub status: ApprovalStatus,
    pub error: Option<String>,
    /// What did not come of a change that is done.
    pub note: Option<String>,
    /// What the user wrote when sending the proposal back.
    pub remark: Option<String>,
    /// The app version that asked.
    pub version: String,
    /// Answered with Alles goedkeuren or Alles weigeren.
    pub bulk: bool,
    /// Approved through the chat: which AI client passed the user's yes on, and the words it quoted.
    pub approved_in_chat: Option<String>,
    /// The user looked what became of a change with an unknown outcome.
    pub settled_at: Option<u64>,
    /// Its contents were removed: only that it happened is left.
    pub forgotten: bool,
}

impl From<approvals::Record> for ApprovalRecord {
    fn from(record: approvals::Record) -> Self {
        let approvals::Record {
            proposal,
            decided_at,
            decision,
            status,
            error,
            note,
            remark,
            version,
            bulk,
            approved_in_chat,
            place: _,
            settled_at,
            forgotten,
        } = record;
        Self {
            proposal: proposal.into(),
            decided_at,
            decision: decision.map(Into::into),
            status: status.into(),
            error,
            note,
            remark,
            version,
            bulk,
            approved_in_chat,
            settled_at,
            forgotten,
        }
    }
}

/// A proposal with its technical data: the tool's arguments, the request body and the result, as JSON text.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ApprovalDetail {
    pub record: ApprovalRecord,
    pub args_json: String,
    pub body_json: String,
    pub result_json: Option<String>,
    pub log_id: Option<u64>,
    pub finished_at: Option<u64>,
}

impl From<approvals::Detail> for ApprovalDetail {
    fn from(detail: approvals::Detail) -> Self {
        let approvals::Detail {
            record,
            args,
            body,
            result,
            log_id,
            finished_at,
            // Only for the core, to know the same change again.
            known: _,
            // For an app of the owner on a server.
            facts: _,
            counts_from: _,
            // For what a yes on a server is said to have come to.
            some_done: _,
            // By which yes from Gideon it was carried out is for the server alone.
            yes: _,
            sheet: _,
        } = detail;
        Self {
            record: record.into(),
            args_json: json(&args),
            body_json: json(&body),
            result_json: result.as_ref().map(json),
            log_id,
            finished_at,
        }
    }
}

/// What one answer for several proposals did with the ids it was given.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DecideAll {
    pub decided: Vec<u64>,
    pub gone: Vec<u64>,
}

impl From<approvals::DecideAll> for DecideAll {
    fn from(done: approvals::DecideAll) -> Self {
        let approvals::DecideAll { decided, gone } = done;
        Self { decided, gone }
    }
}

/// The bytes a waiting proposal sends along, for the preview on Akkoord.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FilePreview {
    pub name: String,
    pub kind: Option<String>,
    pub size: u64,
    /// The file on disk differs from what is shown here, or is gone. What is shown is what will be uploaded.
    pub changed: bool,
    pub data: Vec<u8>,
}

impl TryFrom<approvals::FilePreview> for FilePreview {
    type Error = EbError;

    fn try_from(preview: approvals::FilePreview) -> Result<Self, EbError> {
        use base64::Engine;
        let approvals::FilePreview {
            name,
            kind,
            size,
            changed,
            data,
        } = preview;
        Ok(Self {
            name,
            kind,
            size,
            changed,
            data: base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|e| EbError::Failed {
                    message: format!("De voorvertoning kon niet worden gelezen: {e}"),
                })?,
        })
    }
}

// ---------------------------------------------------------------- the statement sheet

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl From<statement::Date> for Day {
    fn from((year, month, day): statement::Date) -> Self {
        Self { year, month, day }
    }
}

impl From<Day> for statement::Date {
    fn from(Day { year, month, day }: Day) -> Self {
        (year, month, day)
    }
}

/// Which columns of the file mean what, and where the lines begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ColumnMapping {
    pub date: u64,
    pub description: u64,
    pub amount: u64,
    /// The first line that counts ("Starten vanaf regel").
    pub start: u64,
}

impl From<statement::Mapping> for ColumnMapping {
    fn from(mapping: statement::Mapping) -> Self {
        let statement::Mapping {
            date,
            description,
            amount,
            start,
        } = mapping;
        Self {
            date: n(date),
            description: n(description),
            amount: n(amount),
            start: n(start),
        }
    }
}

impl TryFrom<ColumnMapping> for statement::Mapping {
    type Error = EbError;

    fn try_from(mapping: ColumnMapping) -> Result<Self, EbError> {
        let ColumnMapping {
            date,
            description,
            amount,
            start,
        } = mapping;
        Ok(Self {
            date: index(date)?,
            description: index(description)?,
            amount: index(amount)?,
            start: index(start)?,
        })
    }
}

/// What a rule looks at.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RuleTest {
    Contains { text: String },
    Column { column: u64, value: String },
    Until { date: Day },
    From { date: Day },
    Amount { cents: i64 },
    Incoming,
    Outgoing,
    Cancelling,
}

impl From<statement::Test> for RuleTest {
    fn from(test: statement::Test) -> Self {
        match test {
            statement::Test::Contains { text } => Self::Contains { text },
            statement::Test::Column { column, value } => Self::Column {
                column: n(column),
                value,
            },
            statement::Test::Until { date } => Self::Until { date: date.into() },
            statement::Test::From { date } => Self::From { date: date.into() },
            statement::Test::Amount { cents } => Self::Amount { cents },
            statement::Test::Incoming => Self::Incoming,
            statement::Test::Outgoing => Self::Outgoing,
            statement::Test::Cancelling => Self::Cancelling,
        }
    }
}

impl TryFrom<RuleTest> for statement::Test {
    type Error = EbError;

    fn try_from(test: RuleTest) -> Result<Self, EbError> {
        Ok(match test {
            RuleTest::Contains { text } => Self::Contains { text },
            RuleTest::Column { column, value } => Self::Column {
                column: index(column)?,
                value,
            },
            RuleTest::Until { date } => Self::Until { date: date.into() },
            RuleTest::From { date } => Self::From { date: date.into() },
            RuleTest::Amount { cents } => Self::Amount { cents },
            RuleTest::Incoming => Self::Incoming,
            RuleTest::Outgoing => Self::Outgoing,
            RuleTest::Cancelling => Self::Cancelling,
        })
    }
}

/// Who put a rule there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RuleBy {
    Client,
    User,
}

impl From<statement::By> for RuleBy {
    fn from(by: statement::By) -> Self {
        match by {
            statement::By::Client => Self::Client,
            statement::By::User => Self::User,
        }
    }
}

/// A rule as the sheet lists it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StatementRule {
    pub test: RuleTest,
    pub on: bool,
    pub by: RuleBy,
    /// Why, in the proposer's words; shown under the rule.
    pub why: Option<String>,
    /// The rule in the words of the sheet.
    pub label: String,
    /// The lines it leaves out now.
    pub count: u64,
}

impl From<statement::RuleView> for StatementRule {
    fn from(view: statement::RuleView) -> Self {
        let statement::RuleView { rule, label, count } = view;
        let statement::Rule { test, on, by, why } = rule;
        Self {
            test: test.into(),
            on,
            by: by.into(),
            why,
            label,
            count: n(count),
        }
    }
}

/// A grootboekrekening a statement can be read in on.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Ledger {
    pub id: u64,
    pub code: String,
    pub name: String,
}

impl From<statement::Ledger> for Ledger {
    fn from(ledger: statement::Ledger) -> Self {
        let statement::Ledger { id, code, name } = ledger;
        Self { id, code, name }
    }
}

/// Why a line does not go along.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LineOut {
    BeforeStart,
    Unreadable { what: String },
    Rule { rule: u64 },
    User,
}

impl From<statement::Out> for LineOut {
    fn from(out: statement::Out) -> Self {
        match out {
            statement::Out::BeforeStart => Self::BeforeStart,
            statement::Out::Unreadable { what } => Self::Unreadable { what },
            statement::Out::Rule { rule } => Self::Rule { rule: n(rule) },
            statement::Out::User => Self::User,
        }
    }
}

/// One line of the file as the sheet shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StatementRow {
    pub line: u64,
    pub cells: Vec<String>,
    /// ISO.
    pub date: Option<String>,
    pub description: String,
    pub cents: Option<i64>,
    pub included: bool,
    pub out: Option<LineOut>,
    /// The rule that would leave it out, when the user ticked it all the same.
    pub overruled: Option<u64>,
}

impl From<statement::Row> for StatementRow {
    fn from(row: statement::Row) -> Self {
        let statement::Row {
            line,
            cells,
            date,
            description,
            cents,
            included,
            out,
            overruled,
            pair: _,
            before: _,
            nth: _,
        } = row;
        Self {
            line: n(line),
            cells,
            date,
            description,
            cents,
            included,
            out: out.map(Into::into),
            overruled: overruled.map(n),
        }
    }
}

/// What the sheet shows at its foot.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StatementTotals {
    pub lines: u64,
    pub included: u64,
    pub skipped: u64,
    pub unreadable: u64,
    pub cents: i64,
    pub first: Option<String>,
    pub last: Option<String>,
    pub per_rule: Vec<u64>,
}

impl From<statement::Totals> for StatementTotals {
    fn from(totals: statement::Totals) -> Self {
        let statement::Totals {
            lines,
            included,
            skipped,
            unreadable,
            cents,
            first,
            last,
            per_rule,
            incoming: _,
            outgoing: _,
            all_first: _,
            all_last: _,
        } = totals;
        Self {
            lines: n(lines),
            included: n(included),
            skipped: n(skipped),
            unreadable: n(unreadable),
            cents,
            first,
            last,
            per_rule: per_rule.into_iter().map(n).collect(),
        }
    }
}

/// Everything the sheet "Afschrift controleren" shows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StatementView {
    pub file_name: String,
    pub header: Vec<String>,
    pub delimiter: String,
    pub empty: u64,
    pub mapping: ColumnMapping,
    pub rules: Vec<StatementRule>,
    pub dedupe: bool,
    pub ledgers: Vec<Ledger>,
    pub ledger: u64,
    pub rows: Vec<StatementRow>,
    pub totals: StatementTotals,
    /// Which version of its proposal the sheet shows: a yes on it, and a change made on it, are for that one.
    pub revision: u64,
}

impl From<statement::View> for StatementView {
    fn from(view: statement::View) -> Self {
        let statement::View {
            file_name,
            header,
            delimiter,
            empty,
            mapping,
            rules,
            dedupe,
            ledgers,
            ledger,
            rows,
            totals,
            revision,
        } = view;
        Self {
            file_name,
            header,
            delimiter,
            empty: n(empty),
            mapping: mapping.into(),
            rules: rules.into_iter().map(Into::into).collect(),
            dedupe,
            ledgers: ledgers.into_iter().map(Into::into).collect(),
            ledger: n(ledger),
            rows: rows.into_iter().map(Into::into).collect(),
            totals: totals.into(),
            revision,
        }
    }
}

/// What the user changes on the sheet.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StatementEdit {
    Mapping {
        mapping: ColumnMapping,
    },
    Ledger {
        index: u64,
    },
    Dedupe {
        on: bool,
    },
    AddRule {
        test: RuleTest,
    },
    ToggleRule {
        index: u64,
        on: bool,
    },
    RemoveRule {
        index: u64,
    },
    /// Ticks or unticks these lines by hand.
    Tick {
        lines: Vec<u64>,
        included: bool,
    },
    /// Forgets every tick made by hand: the rules decide again.
    ClearTicks,
}

impl TryFrom<StatementEdit> for statement::Edit {
    type Error = EbError;

    fn try_from(edit: StatementEdit) -> Result<Self, EbError> {
        Ok(match edit {
            StatementEdit::Mapping { mapping } => Self::Mapping {
                mapping: mapping.try_into()?,
            },
            StatementEdit::Ledger { index: at } => Self::Ledger { index: index(at)? },
            StatementEdit::Dedupe { on } => Self::Dedupe { on },
            StatementEdit::AddRule { test } => Self::AddRule {
                test: test.try_into()?,
            },
            StatementEdit::ToggleRule { index: at, on } => Self::ToggleRule {
                index: index(at)?,
                on,
            },
            StatementEdit::RemoveRule { index: at } => Self::RemoveRule { index: index(at)? },
            StatementEdit::Tick { lines, included } => Self::Tick {
                lines: lines.into_iter().map(index).collect::<Result<_, _>>()?,
                included,
            },
            StatementEdit::ClearTicks => Self::ClearTicks,
        })
    }
}

// ---------------------------------------------------------------- the request log

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct KeyValue {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Outcome {
    Running,
    /// The change waits for the user's approval in EB MCP; the tool call has answered already.
    Waiting,
    Ok,
    Error,
    Refused,
}

impl From<reqlog::Outcome> for Outcome {
    fn from(outcome: reqlog::Outcome) -> Self {
        match outcome {
            reqlog::Outcome::Running => Self::Running,
            reqlog::Outcome::Waiting => Self::Waiting,
            reqlog::Outcome::Ok => Self::Ok,
            reqlog::Outcome::Error => Self::Error,
            reqlog::Outcome::Refused => Self::Refused,
        }
    }
}

/// One MCP call of an AI client.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct McpCall {
    pub id: u64,
    pub at: u64,
    pub version: String,
    pub client: String,
    pub tool: String,
    pub args_json: String,
    pub account: Option<String>,
    pub outcome: Outcome,
    /// From the call coming in to its end, the wait for approval included; 0 until it ends.
    pub duration_ms: u64,
    pub bytes: u64,
    pub error: Option<String>,
    /// The e-Boekhouden calls it made, by id.
    pub calls: Vec<u64>,
    /// Only in `log_get`; the list leaves it out.
    pub result_json: Option<String>,
    pub proposal: Option<u64>,
    pub wait_started_at: Option<u64>,
    pub wait_ended_at: Option<u64>,
    pub waited_ms: u64,
}

impl From<reqlog::McpEntry> for McpCall {
    fn from(entry: reqlog::McpEntry) -> Self {
        let reqlog::McpEntry {
            id,
            at,
            version,
            client,
            tool,
            args,
            account,
            outcome,
            duration_ms,
            bytes,
            error,
            calls,
            result,
            proposal,
            wait_started_at,
            wait_ended_at,
            waited_ms,
        } = entry;
        Self {
            id,
            at,
            version,
            client,
            tool,
            args_json: json(&args),
            account,
            outcome: outcome.into(),
            duration_ms,
            bytes: n(bytes),
            error,
            calls,
            result_json: result.as_ref().map(json),
            proposal,
            wait_started_at,
            wait_ended_at,
            waited_ms,
        }
    }
}

/// One call EB MCP made to e-Boekhouden, its secrets masked.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EbCall {
    pub id: u64,
    pub at: u64,
    pub version: String,
    /// The MCP call it belongs to.
    pub parent: Option<u64>,
    pub client: String,
    pub account: Option<String>,
    pub method: String,
    pub path: String,
    pub query: Vec<KeyValue>,
    pub status: u16,
    pub duration_ms: u64,
    pub bytes: u64,
    pub rows: Option<u64>,
    pub error: Option<String>,
    pub headers: Vec<KeyValue>,
    /// Only in `log_get`; the list leaves it out.
    pub response_json: Option<String>,
    pub truncated: bool,
    /// Made by a sign-in: listed, never counted in the statistics.
    pub signin: bool,
}

impl From<reqlog::EbEntry> for EbCall {
    fn from(entry: reqlog::EbEntry) -> Self {
        let reqlog::EbEntry {
            id,
            at,
            version,
            parent,
            client,
            account,
            method,
            path,
            query,
            status,
            duration_ms,
            bytes,
            rows,
            error,
            headers,
            response,
            truncated,
            signin,
        } = entry;
        Self {
            id,
            at,
            version,
            parent,
            client,
            account,
            method,
            path,
            query: pairs(query),
            status,
            duration_ms,
            bytes: n(bytes),
            rows: rows.map(n),
            error,
            headers: pairs(headers),
            response_json: response.as_ref().map(json),
            truncated,
            signin,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum LogEntry {
    Mcp { call: McpCall },
    Eb { call: EbCall },
}

impl From<reqlog::Entry> for LogEntry {
    fn from(entry: reqlog::Entry) -> Self {
        match entry {
            reqlog::Entry::Mcp(call) => Self::Mcp { call: call.into() },
            reqlog::Entry::Eb(call) => Self::Eb { call: call.into() },
        }
    }
}

/// The counts of one minute or one hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StatsBucket {
    /// Minutes or hours since the epoch.
    pub at: u64,
    pub eb: u32,
    pub mcp: u32,
    pub errors: u32,
}

fn buckets(list: Vec<(u64, reqlog::Minute)>) -> Vec<StatsBucket> {
    list.into_iter()
        .map(|(at, reqlog::Minute { eb, mcp, errors })| StatsBucket {
            at,
            eb,
            mcp,
            errors,
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EndpointStats {
    pub path: String,
    pub count: u32,
    pub avg_ms: u64,
    pub p95_ms: u64,
    pub errors: u32,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NamedCount {
    pub name: String,
    pub count: u32,
    /// The e-Boekhouden calls that came of them.
    pub eb: u32,
}

fn named(list: Vec<reqlog::Named>) -> Vec<NamedCount> {
    list.into_iter()
        .map(|reqlog::Named { name, count, eb }| NamedCount { name, count, eb })
        .collect()
}

/// The Dashboard's numbers.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Stats {
    pub started_at: u64,
    pub mcp: u32,
    pub eb: u32,
    pub errors: u32,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub avg_ms: u64,
    pub p95_ms: u64,
    /// Oldest first.
    pub minutes: Vec<StatsBucket>,
    /// Oldest first: every hour that is kept, whatever the period.
    pub hours: Vec<StatsBucket>,
    /// The first hour the counts per hour go back to; none while nothing was counted per hour yet.
    pub hours_from: Option<u64>,
    pub endpoints: Vec<EndpointStats>,
    pub tools: Vec<NamedCount>,
    pub clients: Vec<NamedCount>,
    pub accounts: Vec<NamedCount>,
    pub statuses: Vec<NamedCount>,
}

impl From<reqlog::StatsView> for Stats {
    fn from(view: reqlog::StatsView) -> Self {
        let reqlog::StatsView {
            started_at,
            mcp,
            eb,
            errors,
            bytes_in,
            bytes_out,
            avg_ms,
            p95_ms,
            minutes,
            hours,
            hours_from,
            endpoints,
            tools,
            clients,
            accounts,
            statuses,
        } = view;
        Self {
            started_at,
            mcp,
            eb,
            errors,
            bytes_in,
            bytes_out,
            avg_ms,
            p95_ms,
            minutes: buckets(minutes),
            hours: buckets(hours),
            hours_from,
            endpoints: endpoints
                .into_iter()
                .map(
                    |reqlog::EndpointStats {
                         path,
                         count,
                         avg_ms,
                         p95_ms,
                         errors,
                         bytes,
                     }| EndpointStats {
                        path,
                        count,
                        avg_ms,
                        p95_ms,
                        errors,
                        bytes,
                    },
                )
                .collect(),
            tools: named(tools),
            clients: named(clients),
            accounts: named(accounts),
            statuses: named(statuses),
        }
    }
}

// ---------------------------------------------------------------- AI clients

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum McpClient {
    Claude,
    Cursor,
    ClaudeCode,
    Codex,
}

impl From<connect::Client> for McpClient {
    fn from(client: connect::Client) -> Self {
        match client {
            connect::Client::Claude => Self::Claude,
            connect::Client::Cursor => Self::Cursor,
            connect::Client::ClaudeCode => Self::ClaudeCode,
            connect::Client::Codex => Self::Codex,
        }
    }
}

impl From<McpClient> for connect::Client {
    fn from(client: McpClient) -> Self {
        match client {
            McpClient::Claude => Self::Claude,
            McpClient::Cursor => Self::Cursor,
            McpClient::ClaudeCode => Self::ClaudeCode,
            McpClient::Codex => Self::Codex,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LinkState {
    /// No config file, or no EB MCP entry in it.
    NotLinked,
    Linked,
    /// Linked, but not as EB MCP would write it now.
    Stale,
    /// The file exists but cannot be read.
    Broken,
}

impl From<connect::LinkState> for LinkState {
    fn from(state: connect::LinkState) -> Self {
        match state {
            connect::LinkState::None => Self::NotLinked,
            connect::LinkState::Linked => Self::Linked,
            connect::LinkState::Stale => Self::Stale,
            connect::LinkState::Broken => Self::Broken,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ClientStatus {
    pub client: McpClient,
    pub path: String,
    pub state: LinkState,
    pub error: Option<String>,
}

impl From<connect::ClientStatus> for ClientStatus {
    fn from(status: connect::ClientStatus) -> Self {
        let connect::ClientStatus {
            client,
            path,
            state,
            error,
        } = status;
        Self {
            client: client.into(),
            path,
            state: state.into(),
            error,
        }
    }
}

/// What Koppelen would change, for the confirm sheet. The token is masked.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ConnectPreview {
    pub client: McpClient,
    pub path: String,
    pub exists: bool,
    pub other_servers: Vec<String>,
    pub replaces: bool,
    /// There is still an entry under the old name eb-mcp, which Koppelen removes.
    pub legacy: bool,
    pub entry_json: String,
    /// For Codex: the exact TOML table that will be written.
    pub toml: Option<String>,
    pub backup: String,
}

impl From<connect::Preview> for ConnectPreview {
    fn from(preview: connect::Preview) -> Self {
        let connect::Preview {
            client,
            path,
            exists,
            other_servers,
            replaces,
            legacy,
            entry,
            toml,
            backup,
        } = preview;
        Self {
            client: client.into(),
            path,
            exists,
            other_servers,
            replaces,
            legacy,
            entry_json: json(&entry),
            toml,
            backup,
        }
    }
}

// ---------------------------------------------------------------- events

/// What the app hears without asking: the core's state events, the steps of a sign-in, and proposals that came up.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Event {
    SessionsChanged,
    LogChanged,
    SessionExpired {
        account_id: String,
        label: String,
    },
    /// A change waits for the user's approval, or one was answered or withdrawn.
    ApprovalsChanged,
    /// A step of a running sign-in, and its end.
    Signin {
        event: SigninEvent,
    },
    /// 1Password's prompt or Touch ID was shown and is gone: the app may bring its window back.
    SigninAfterPrompt,
    /// A sign-in ended; its last step came before.
    SigninEnded,
    /// Proposals came up and Instellingen asks for a notification: its title and text, and the proposals.
    ApprovalsArrived {
        title: String,
        body: String,
        proposals: Vec<Proposal>,
    },
}

impl From<state::AppEvent> for Event {
    fn from(event: state::AppEvent) -> Self {
        match event {
            state::AppEvent::SessionsChanged => Self::SessionsChanged,
            state::AppEvent::LogChanged => Self::LogChanged,
            state::AppEvent::SessionExpired { account_id, label } => Self::SessionExpired {
                account_id: account_id.to_string(),
                label,
            },
            state::AppEvent::ApprovalsChanged => Self::ApprovalsChanged,
        }
    }
}
