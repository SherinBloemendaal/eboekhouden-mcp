//! `eb-mcp-server`: the core of EB MCP without windows, for a server behind an MCP gateway (Bifrost).
//!
//! The same tools, sign-in, approval queue and request log as the app, set up from the environment, or from a
//! settings file that holds the same names (`eb-mcp-server serve --env-file`, envfile.rs; what the process's
//! own environment sets goes before the file):
//!
//! - `EB_MCP_TOKEN` (required, at least 32 characters): the bearer token the gateway sends.
//! - `EB_MCP_DATA`: the folder with `accounts.json` (the account list, as the app writes it, with each
//!   account's rights), and what EB MCP keeps there: the request log, the approval history and a file for each
//!   proposal that waits (proposals.rs). One server at a time uses it. Without it the server
//!   uses a folder of the user's own (`default_data`): `~/Library/Application Support/eb-mcp-server` on macOS,
//!   `$XDG_DATA_HOME/eb-mcp-server` or `~/.local/share/eb-mcp-server` elsewhere. A folder that is not there yet
//!   is made for its user only. The image sets `/data` (server.Dockerfile).
//! - `EB_MCP_ACCOUNT_<id>_USERNAME` and `_PASSWORD` per account (`creds::env_name`): nobody answers 1Password
//!   or Touch ID on a server. An account without them signs in with the username in the account list and the
//!   password in the server's own store (`password_store`), where `eb-mcp-server account password` puts it:
//!   the Keychain on macOS, so no password sits in a file there, and `secrets.json` in the data folder
//!   elsewhere, for its user only.
//! - `EB_MCP_PASSWORDS`: `sleutelhanger` or `bestand`, where `account password` keeps a password (`password_store`). For a user that never
//!   logs in on a Mac: he has no Keychain, so there it is `bestand`. Elsewhere it is always the file.
//! - `EB_MCP_LISTEN` (default `127.0.0.1:47821`) and `EB_MCP_HOSTS` (default `eb-mcp,localhost,127.0.0.1`): the
//!   address to bind and the Host names a request may use, comma-separated, without a port. The default takes
//!   requests of this computer only; a container has to bind every address to be reached at all, so the image
//!   sets `0.0.0.0:47821` (server.Dockerfile).
//! - `EB_MCP_KEEP_SIGNED_IN` (default `true`): Blijf ingelogd. With `false`, `EB_MCP_IDLE_MINUTES` (default 30).
//! - `EB_MCP_HISTORY_DAYS` (default 90, at least 30): how many days a change in the history of approvals keeps its contents
//!   (names, amounts, texts) after it was decided. `EB_MCP_REQUEST_DAYS` (default 14, at least 1): how many days a call
//!   stays in the request log.
//! - `EB_MCP_CHAT_APPROVAL` (default `false`): Akkoord in de chat. There is no window to approve in, so a change
//!   that needs approval is refused. With `true`, adding and changing wait until the AI client calls
//!   `akkoord_geven`, which it may do only after the user said yes to that change in the chat (tools.rs). The
//!   server cannot check that the user said it, so deleting, sending and far-reaching changes stay refused
//!   either way: they only run for an account that allows them without approval.
//! - `EB_MCP_CLIENT_APPROVAL` (default `uit`): Akkoord via de client. With `wijzigen`, a change that adds or
//!   changes and needs approval is put to the user by the AI client itself: the server sends it a question
//!   (MCP elicitation) with what the change does, and runs the change only after the answer "accept". With
//!   `alles` that also holds for deleting, sending and far-reaching changes. The answer is the client's, and
//!   a client can be set up to answer by itself, so turn this on only behind something that judges the
//!   answer, such as a gateway that asks the user for a code first. A client that shows no questions is
//!   refused as before. A question nobody answers is no no: the proposal waits a week, and
//!   `akkoord_opnieuw_vragen` puts its question again. With this on, a call is answered as an event stream.
//! - `EB_MCP_FILES` (optional, an existing folder): the only folder a tool reads a file from by path (`pad`) or
//!   saves a file in (`map`). Without it both are refused, and a file comes in the call or through the upload
//!   service (upload.rs). A path is followed through its links first, so a link out of the folder is refused.
//!
//! One thing is in no setting: whether only the yes of the owner in his own app counts. That is `serve --owner-approval`, which root writes
//! in what starts the server, and it holds only on ground that nobody else can change (owner/ground.rs).
//!
//! Next to the MCP address the server answers `GET /health` without a token, with its name and version and
//! nothing else: how `eb-mcp-server service status` and a person with curl see which version runs.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use uuid::Uuid;

use crate::accounts::AccountStore;
use crate::ebapi::EbClient;
use crate::settings::Keep;
use crate::signin::{SessionJar, SigninEvent, SigninView};
use crate::state::{AppEvent, AppState};
use crate::{approvals, creds, mcp, signin};

/// How the server was asked to run.
pub struct Config {
    pub token: String,
    pub data: PathBuf,
    pub listen: SocketAddr,
    pub hosts: Vec<String>,
    pub keep_signed_in: bool,
    pub idle_minutes: u32,
    pub keep: Keep,
    pub chat_approval: bool,
    pub client_approval: crate::state::ClientApproval,
    pub files: Option<PathBuf>,
    /// The same as it was named, before its links were followed.
    pub files_named: Option<PathBuf>,
    pub credentials: HashMap<Uuid, (String, String)>,
    pub passwords: Passwords,
    /// Only a yes of the owner in his own app counts (`serve --owner-approval`). No setting says so: an agent could write that.
    pub owner_approval: bool,
}

impl Config {
    /// What checks a yes of the owner: only when that is what counts (docs/OWNER.md, step E).
    fn checker(&self) -> Option<crate::yes::Checker> {
        self.owner_approval.then(crate::yes::Checker::of_root)
    }

    /// What this server goes by, to see who can change it.
    #[cfg(unix)]
    fn ground<'a>(
        &'a self,
        program: &'a Path,
        settings: Option<&'a Path>,
        checker: &'a Path,
    ) -> crate::owner::ground::Ground<'a> {
        crate::owner::ground::Ground {
            program,
            settings,
            checker,
            data: &self.data,
            files: self.files_named.as_deref(),
            chat: self.chat_approval,
            client: self.client_approval,
            passwords_in_data: self.passwords == Passwords::File,
            passwords_in_settings: !self.credentials.is_empty(),
        }
    }
}

/// Where the server keeps the passwords it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passwords {
    /// The Keychain of the user it runs as, on macOS.
    Keychain,
    /// `secrets.json` in the data folder, a file only its user can read.
    File,
}

impl Passwords {
    /// As `EB_MCP_PASSWORDS` has it, or else as each system does.
    pub fn from(var: &impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let mac = cfg!(target_os = "macos");
        match given(var, "EB_MCP_PASSWORDS")
            .map(|v| v.to_ascii_lowercase())
            .as_deref()
        {
            None if mac => Ok(Self::Keychain),
            None | Some("bestand") => Ok(Self::File),
            Some("sleutelhanger") if mac => Ok(Self::Keychain),
            Some("sleutelhanger") => {
                Err("EB_MCP_PASSWORDS: een sleutelhanger is er alleen op een Mac".into())
            }
            Some(other) => Err(format!(
                "EB_MCP_PASSWORDS is niet bestand of sleutelhanger: {other:?}"
            )),
        }
    }

    /// In words, where a password is kept.
    pub fn name(self) -> &'static str {
        match self {
            Self::Keychain => "de sleutelhanger",
            Self::File => "secrets.json in de datamap",
        }
    }
}

/// The shortest token the server accepts: the app makes 64 hex characters.
const MIN_TOKEN: usize = 32;

/// How often the request log and the approval history are saved at most, when they changed (as in the app).
const SAVE_EVERY: Duration = Duration::from_secs(30);

/// How long a server that starts waits for the one before it to let go of the data folder.
const TAKE_OVER: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });

const MINUTE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });

/// How often Blijf ingelogd asks e-Boekhouden whether each session still stands (as in the app).
const KEEP_ALIVE_EVERY: Duration = Duration::from_secs(5 * 60);

impl Config {
    /// The configuration from the process's environment. The accounts are read from `EB_MCP_DATA` first,
    /// since their ids name the credential variables.
    pub fn from_env() -> Result<(Self, AccountStore), String> {
        Self::from(|name| std::env::var(name).ok())
    }

    /// The configuration from settings by name: the environment, a settings file, or both.
    pub fn from(var: impl Fn(&str) -> Option<String>) -> Result<(Self, AccountStore), String> {
        let token = var("EB_MCP_TOKEN").unwrap_or_default().trim().to_owned();
        if token.chars().count() < MIN_TOKEN {
            return Err(format!(
                "EB_MCP_TOKEN ontbreekt of is korter dan {MIN_TOKEN} tekens"
            ));
        }
        let data = data_folder(&var)?;
        let listen = listen_address(&var)?;
        let hosts = list(
            var("EB_MCP_HOSTS")
                .as_deref()
                .unwrap_or("eb-mcp,localhost,127.0.0.1"),
        );
        if hosts.is_empty() {
            return Err("EB_MCP_HOSTS noemt geen enkele host".into());
        }
        let keep_signed_in = flag(var("EB_MCP_KEEP_SIGNED_IN"), true, "EB_MCP_KEEP_SIGNED_IN")?;
        let idle_minutes = match var("EB_MCP_IDLE_MINUTES") {
            Some(v) => v
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|m| *m > 0)
                .ok_or("EB_MCP_IDLE_MINUTES is geen positief aantal minuten")?,
            None => 30,
        };
        let keep = Keep {
            history_days: days(
                &var,
                "EB_MCP_HISTORY_DAYS",
                approvals::LEAST_DAYS,
                Keep::default().history_days,
            )?,
            request_days: days(
                &var,
                "EB_MCP_REQUEST_DAYS",
                crate::reqlog::LEAST_DAYS,
                Keep::default().request_days,
            )?,
        };
        let chat_approval = flag(var("EB_MCP_CHAT_APPROVAL"), false, "EB_MCP_CHAT_APPROVAL")?;
        let client_approval = client_approval(var("EB_MCP_CLIENT_APPROVAL"))?;
        let files_named = given(&var, "EB_MCP_FILES").map(PathBuf::from);
        let files = match &files_named {
            // Followed through its links once, here: a path is compared with the folder as it really is.
            Some(folder) => Some(
                std::fs::canonicalize(folder)
                    .ok()
                    .filter(|f| f.is_dir())
                    .ok_or(format!(
                        "EB_MCP_FILES is geen bestaande map: {}",
                        folder.display()
                    ))?,
            ),
            None => None,
        };
        let passwords = Passwords::from(&var)?;
        let accounts = open_accounts(&data)?;
        let credentials = credentials_given(&accounts, &var);
        Ok((
            Self {
                token,
                data,
                listen,
                hosts,
                keep_signed_in,
                idle_minutes,
                keep,
                chat_approval,
                client_approval,
                files,
                files_named,
                credentials,
                passwords,
                owner_approval: false,
            },
            accounts,
        ))
    }
}

/// The folder the server keeps its files in: `EB_MCP_DATA`, or the user's own (`default_data`).
pub fn data_folder(var: &impl Fn(&str) -> Option<String>) -> Result<PathBuf, String> {
    match given(var, "EB_MCP_DATA") {
        Some(folder) => Ok(PathBuf::from(folder)),
        None => default_data(var),
    }
}

/// The address the server binds: `EB_MCP_LISTEN`, or `DEFAULT_LISTEN`.
pub fn listen_address(var: &impl Fn(&str) -> Option<String>) -> Result<SocketAddr, String> {
    var("EB_MCP_LISTEN")
        .unwrap_or_else(|| DEFAULT_LISTEN.into())
        .trim()
        .parse()
        .map_err(|e| format!("EB_MCP_LISTEN is geen adres met poort: {e}"))
}

/// The account list in `data`, which is made for its user only when it is not there yet.
pub fn open_accounts(data: &Path) -> Result<AccountStore, String> {
    make_private(data)?;
    AccountStore::open(data)
        .map_err(|e| format!("accounts.json in {} niet te lezen: {e}", data.display()))
}

/// The usernames and passwords the settings hold, per account that has both.
pub fn credentials_given(
    accounts: &AccountStore,
    var: &impl Fn(&str) -> Option<String>,
) -> HashMap<Uuid, (String, String)> {
    let mut credentials = HashMap::new();
    for account in accounts.list() {
        let username = var(&creds::env_name(account.id, "USERNAME"));
        let password = var(&creds::env_name(account.id, "PASSWORD"));
        if let (Some(username), Some(password)) = (username, password)
            && !username.trim().is_empty()
            && !password.is_empty()
        {
            credentials.insert(account.id, (username.trim().to_owned(), password));
        }
    }
    credentials
}

/// The service name the server's passwords are kept under in the macOS Keychain; the item's account is
/// `creds::password_key`. Not the app's service: the two never touch each other's items.
pub const KEYCHAIN_SERVICE: &str = "eb-mcp-server";

/// Where the server keeps the passwords `eb-mcp-server account password` gave it. On macOS the Keychain of
/// the user it runs as: the release is signed with one identity and identifier, so the Keychain takes every
/// version for the program that made the item and hands it over without asking. Elsewhere there is no such
/// store on a server, and a user that never logs in has none on a Mac either: then they are in `secrets.json` in `data`, a file only its
/// user can read.
pub fn password_store(data: &Path, kept: Passwords) -> Box<dyn crate::secrets::SecretStore> {
    match kept {
        Passwords::Keychain => Box::new(crate::secrets::NamedStore(KEYCHAIN_SERVICE)),
        Passwords::File => Box::new(crate::secrets::FileStore(data.join("secrets.json"))),
    }
}

/// The address the server binds unless `EB_MCP_LISTEN` names another: this computer only.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:47821";

/// The path the server says its name and version at, without a token.
pub const HEALTH_PATH: &str = "/health";

/// The name the server gives itself at `HEALTH_PATH`.
pub const HEALTH_NAME: &str = "eb-mcp-server";

/// `GET /health`: the name and the version, for a request that names one of `hosts`. No token is asked and
/// nothing about the accounts is said.
fn health_router(hosts: &[String]) -> axum::Router {
    let hosts: Arc<[String]> = hosts.into();
    axum::Router::new().route(
        HEALTH_PATH,
        axum::routing::get(move |headers: axum::http::HeaderMap| {
            let hosts = hosts.clone();
            async move {
                use axum::response::IntoResponse;
                let named = headers
                    .get(axum::http::header::HOST)
                    .and_then(|host| host.to_str().ok())
                    .map(host_without_port)
                    .is_some_and(|host| hosts.iter().any(|h| h.eq_ignore_ascii_case(host)));
                if !named {
                    return axum::http::StatusCode::FORBIDDEN.into_response();
                }
                axum::Json(serde_json::json!({
                    "name": HEALTH_NAME,
                    "version": env!("CARGO_PKG_VERSION"),
                }))
                .into_response()
            }
        }),
    )
}

/// `127.0.0.1:47821` is `127.0.0.1`, `[::1]:47821` is `::1`.
fn host_without_port(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    host.rsplit_once(':').map_or(host, |(name, _)| name)
}

/// What answered at a server's address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    /// An `eb-mcp-server`, and its version.
    Version(String),
    /// Something answered, but not as an `eb-mcp-server` that says its version: a version before 0.9.1,
    /// or another program. The HTTP status it gave.
    Other(u16),
    /// Nothing answered.
    Silent,
}

/// The address to ask a server that binds `listen`: one that binds every address is asked on this computer.
pub fn local_address(listen: SocketAddr) -> SocketAddr {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, listen.port())
}

/// Asks the server that binds `listen` for its name and version.
pub async fn ask_health(listen: SocketAddr) -> Health {
    let Ok(http) = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
    else {
        return Health::Silent;
    };
    let url = format!("http://{}{HEALTH_PATH}", local_address(listen));
    let Ok(response) = http.get(url).send().await else {
        return Health::Silent;
    };
    let status = response.status().as_u16();
    let said = response.json::<serde_json::Value>().await.ok();
    let version = said.as_ref().and_then(|said| {
        if said.get("name")?.as_str()? != HEALTH_NAME {
            return None;
        }
        said.get("version")?.as_str().map(str::to_owned)
    });
    match version {
        Some(version) if status == 200 => Health::Version(version),
        _ => Health::Other(status),
    }
}

/// The name of the server's own folder inside the user's folder for application data.
const DATA_FOLDER: &str = "eb-mcp-server";

/// A variable's value without the space around it; `None` when it is not set or empty.
fn given(var: &impl Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    var(name)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// The folder the server keeps its files in when `EB_MCP_DATA` names none: the user's own for application
/// data, as each system has it. `XDG_DATA_HOME` counts only as a full path, as its specification says.
fn default_data(var: &impl Fn(&str) -> Option<String>) -> Result<PathBuf, String> {
    let folder = |name: &str| given(var, name).map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        folder("HOME").map(|home| home.join("Library").join("Application Support"))
    } else if cfg!(windows) {
        folder("APPDATA")
    } else {
        folder("XDG_DATA_HOME")
            .filter(|data| data.is_absolute())
            .or_else(|| folder("HOME").map(|home| home.join(".local").join("share")))
    };
    base.map(|base| base.join(DATA_FOLDER)).ok_or_else(|| {
        "EB_MCP_DATA ontbreekt en er is geen eigen map van de gebruiker om er een in te kiezen"
            .to_owned()
    })
}

/// Makes `dir` when it is not there yet, for its user only: it holds the account list, the request log and
/// the approval history. A folder that exists is left as it is.
fn make_private(dir: &Path) -> Result<(), String> {
    if dir.is_dir() {
        return Ok(());
    }
    let failed = |e: std::io::Error| format!("de map {} is niet te maken: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(failed)?;
    }
    Ok(())
}

/// Lets only the yes of the owner count from now on, when nobody but root and the server itself can change what it goes by.
#[cfg(unix)]
pub fn approved_by_owner(config: &mut Config, env_file: Option<&Path>) -> Result<(), String> {
    let program = std::env::current_exe()
        .map_err(|e| format!("Het pad van dit programma is niet te vinden: {e}"))?;
    let checker = crate::yes::Checker::of_root().program;
    crate::owner::ground::check(&config.ground(&program, env_file, &checker))?;
    config.owner_approval = true;
    Ok(())
}

#[cfg(not(unix))]
pub fn approved_by_owner(_: &mut Config, _: Option<&Path>) -> Result<(), String> {
    Err("Akkoord van de eigenaar kan alleen op een Mac en op Linux.".into())
}

fn list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect()
}

/// Which changes the AI client may put to the user (`EB_MCP_CLIENT_APPROVAL`).
fn client_approval(value: Option<String>) -> Result<crate::state::ClientApproval, String> {
    use crate::state::ClientApproval;
    match value
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None | Some("" | "uit" | "0" | "false" | "nee" | "no" | "off") => Ok(ClientApproval::Off),
        Some("wijzigen") => Ok(ClientApproval::Changes),
        Some("alles") => Ok(ClientApproval::All),
        Some(other) => Err(format!(
            "EB_MCP_CLIENT_APPROVAL is niet uit, wijzigen of alles: {other:?}"
        )),
    }
}

/// How many days contents are kept. Too few is refused and not raised in silence: who set it has to know that it does not hold.
fn days(
    var: &impl Fn(&str) -> Option<String>,
    name: &str,
    least: u32,
    default: u32,
) -> Result<u32, String> {
    /// A hundred years: more is a mistake.
    const MOST: u32 = 36_500;
    let Some(value) = given(var, name) else {
        return Ok(default);
    };
    value
        .parse()
        .ok()
        .filter(|days| (least..=MOST).contains(days))
        .ok_or_else(|| {
            format!("{name} is geen aantal dagen van {least} tot en met {MOST}: {value:?}")
        })
}

fn flag(value: Option<String>, default: bool, name: &str) -> Result<bool, String> {
    match value
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None | Some("") => Ok(default),
        Some("1" | "true" | "ja" | "yes" | "on") => Ok(true),
        Some("0" | "false" | "nee" | "no" | "off") => Ok(false),
        Some(other) => Err(format!("{name} is geen ja of nee: {other:?}")),
    }
}

/// A sign-in on the server: no window follows it, the log says how it ended.
struct Logged;

impl SigninView for Logged {
    fn step(&self, event: &SigninEvent) {
        log::info!(
            "sign-in {}: {:?}{}",
            event.account_id,
            event.step,
            event
                .message
                .as_deref()
                .map(|m| format!(" ({m})"))
                .unwrap_or_default()
        );
    }
}

/// Sets up the core from `config` and serves until the process is stopped.
pub async fn run(mut config: Config, accounts: AccountStore) -> Result<(), String> {
    let account_count = accounts.list().len();
    let credentials = creds::ServerCredentials {
        environment: std::mem::take(&mut config.credentials),
        passwords: password_store(&config.data, config.passwords),
    };
    let missing: Vec<String> = accounts
        .list()
        .iter()
        .filter(|a| !credentials.has(a))
        .map(|a| a.label.clone())
        .collect();
    creds::use_server(credentials);

    let state = Arc::new(AppState::new(
        accounts,
        EbClient::production(),
        Arc::new(SessionJar::default()),
    ));
    // The proposals first: the log then knows which of its calls still wait. The folder is this server's alone.
    open_approvals(&state.approvals, &config.data).await?;
    // A call through a gateway may not stay open for minutes: a change that needs approval answers at once.
    state.set_approval_wait(None);
    state.set_headless();
    state.set_chat_approval(config.chat_approval);
    state.set_client_approval(config.client_approval);
    state.set_keep(config.keep);
    // Without one there is nothing to check a yes of the owner with, so none is taken.
    state.open_yeses(&config.data, config.checker());
    #[cfg(unix)]
    if config.owner_approval && !matches!(crate::owner::door::door(&config.data), Ok(Some(_))) {
        log::warn!(
            "alleen een akkoord van de eigenaar telt, maar de socket voor Gideon staat uit: wat er wacht ziet hij nergens (service socket on)"
        );
    }
    if state.stop_mark().is_none() {
        log::warn!(
            "EB MCP is gestopt, of kan niet lezen of dat zo is: er gaat niets naar e-Boekhouden tot dat is opgeheven"
        );
    }
    state.take_up(&config.data);
    crate::tools::limit_files_to(config.files.clone());

    let signing = state.clone();
    state.on_sign_in(move |id| {
        let view: Arc<dyn SigninView> = Arc::new(Logged);
        tokio::spawn(signin::sign_in(
            view,
            signing.clone(),
            signing.signins.clone(),
            id,
            signin::By::Itself,
        ));
    });

    // Saved when changed, every SAVE_EVERY, after each change of the queue, and when the process stops.
    let saving = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(SAVE_EVERY).await;
            save(&saving).await;
        }
    });
    let mut events = state.events.subscribe();
    let watching = state.clone();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(AppEvent::ApprovalsChanged)
                | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    save_approvals(&watching).await
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    // Every minute: with Blijf ingelogd the check that keeps the sessions alive, otherwise idle sign-out.
    let (keep, idle) = (
        config.keep_signed_in,
        Duration::from_secs(u64::from(config.idle_minutes) * 60),
    );
    let idle_state = state.clone();
    tokio::spawn(async move {
        let mut kept_alive: Option<std::time::Instant> = None;
        loop {
            tokio::time::sleep(MINUTE).await;
            idle_state.every_minute();
            if keep {
                if kept_alive.is_none_or(|at| at.elapsed() >= KEEP_ALIVE_EVERY) {
                    kept_alive = Some(std::time::Instant::now());
                    idle_state.keep_alive_all().await;
                }
            } else {
                idle_state.sign_out_idle(idle);
            }
        }
    });

    log::info!(
        "EB MCP {} serves {} on {} (hosts {}), {} account(s), Blijf ingelogd {}, akkoord in de chat {}, akkoord via de client {}, akkoord van de eigenaar {}, bestanden {}",
        env!("CARGO_PKG_VERSION"),
        mcp::PATH,
        config.listen,
        config.hosts.join(", "),
        account_count,
        if keep { "aan" } else { "uit" },
        if config.chat_approval { "aan" } else { "uit" },
        match config.client_approval {
            crate::state::ClientApproval::Off => "uit",
            crate::state::ClientApproval::Changes => "wijzigen",
            crate::state::ClientApproval::All => "alles",
        },
        if config.owner_approval { "aan" } else { "uit" },
        config
            .files
            .as_ref()
            .map_or("uit".to_owned(), |f| f.display().to_string()),
    );
    log::info!(
        "de geschiedenis van akkoorden houdt haar inhoud {} dagen en de verzoeken blijven {} dagen (EB_MCP_HISTORY_DAYS, EB_MCP_REQUEST_DAYS); exports en back-ups ruimt EB MCP niet op",
        config.keep.history_days,
        config.keep.request_days
    );
    if let Some(at) = state.forgetting_starts_at() {
        log::warn!(
            "vanaf {} gaat voor het eerst weg wat ouder is, en dat komt niet terug: bewaar voor die tijd een kopie van {} of kies meer dagen",
            approvals::moment(at),
            config.data.display()
        );
    }
    if !missing.is_empty() {
        log::warn!(
            "no credentials in the environment or in the server's store for: {}",
            missing.join(", ")
        );
    }

    // The lock on the proposals is ours by now, so a socket that is there is one of a server that ended.
    #[cfg(unix)]
    let owner = {
        let (stop, stops) = tokio::sync::watch::channel(false);
        let serving = state.clone();
        let calls: crate::owner::door::Calls =
            Arc::new(move |secret| crate::owner::api::calls(serving.clone(), secret));
        let keeps = tokio::spawn(crate::owner::door::keep(config.data.clone(), calls, stops));
        (stop, keeps)
    };

    let router = mcp::router_with(
        state.clone(),
        Arc::new(RwLock::new(config.token)),
        &config.hosts,
        config.client_approval != crate::state::ClientApproval::Off,
    )
    .merge(health_router(&config.hosts));
    let result = tokio::select! {
        served = mcp::serve_at(config.listen, router) => served.map_err(|e| format!("de server stopte: {e}")),
        _ = stopped() => Ok(()),
    };
    #[cfg(unix)]
    {
        let _ = owner.0.send(true);
        let _ = owner.1.await;
    }
    state.sign_out_all("eb-mcp-server stopt");
    save(&state).await;
    result
}

/// Opens the approvals in `data`. A server that takes over from one that is still stopping waits for it; one
/// that finds the folder in use after that does not start.
async fn open_approvals(approvals: &approvals::Approvals, data: &Path) -> Result<(), String> {
    use crate::proposals::NotOpen;
    let until = std::time::Instant::now() + TAKE_OVER;
    loop {
        match approvals.open_in(data) {
            Ok(()) => return Ok(()),
            Err(NotOpen::InUse) if std::time::Instant::now() < until => {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            Err(NotOpen::InUse) => {
                return Err(format!(
                    "een andere EB MCP gebruikt de datamap {} al; twee tegelijk kan niet",
                    data.display()
                ));
            }
            Err(NotOpen::Failed(why)) => {
                return Err(format!(
                    "de wachtende voorstellen zijn niet te openen: {why}"
                ));
            }
        }
    }
}

/// Resolves when the process is asked to stop (SIGTERM from Docker, or Ctrl-C).
async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(term) => term,
            Err(_) => return std::future::pending().await,
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn save(state: &Arc<AppState>) {
    if state.log.dirty() {
        let saving = Arc::clone(state);
        match tokio::task::spawn_blocking(move || saving.log.save()).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => log::warn!("request log not saved: {e}"),
            Err(e) => log::warn!("request log not saved: {e}"),
        }
    }
    save_approvals(state).await;
}

async fn save_approvals(state: &Arc<AppState>) {
    if !state.approvals.dirty() {
        return;
    }
    let saving = Arc::clone(state);
    match tokio::task::spawn_blocking(move || saving.approvals.save()).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => log::warn!("approval history not saved: {e}"),
        Err(e) => log::warn!("approval history not saved: {e}"),
    }
}

/// A plain logger to standard error, for `docker logs`. Never logs a password: nothing in the core does.
pub struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir_with_account() -> (PathBuf, Uuid) {
        let dir = std::env::temp_dir().join(format!("eb-mcp-server-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let id = Uuid::new_v4();
        let accounts = serde_json::json!([{
            "id": id, "label": "Test B.V.", "username": "", "store": "onePassword",
            "opRef": "op://Kluis/item", "administration": null,
            "rights": {"change": "ask", "delete": "ask", "send": "ask", "heavy": "ask"}
        }]);
        std::fs::write(dir.join("accounts.json"), accounts.to_string()).unwrap();
        (dir, id)
    }

    /// The option gives the server what checks a yes, and what it goes by is held to who can change it.
    #[cfg(unix)]
    #[test]
    fn what_the_owner_approves_by_follows_from_the_settings() {
        use crate::state::ClientApproval;
        let (dir, id) = dir_with_account();
        let files = dir.join("shared");
        std::fs::create_dir_all(&files).unwrap();
        let of = |chat: bool, client: &str, password: bool| {
            let user = creds::env_name(id, "USERNAME");
            let pass = creds::env_name(id, "PASSWORD");
            Config::from(|name| match name {
                "EB_MCP_TOKEN" => Some("x".repeat(40)),
                "EB_MCP_DATA" => Some(dir.display().to_string()),
                "EB_MCP_FILES" => Some(files.display().to_string()),
                "EB_MCP_PASSWORDS" => Some("bestand".into()),
                "EB_MCP_CHAT_APPROVAL" => Some(if chat { "ja" } else { "nee" }.into()),
                "EB_MCP_CLIENT_APPROVAL" => Some(client.into()),
                name if password && name == user => Some("dion@example.nl".into()),
                name if password && name == pass => Some("made up".into()),
                _ => None,
            })
            .unwrap()
            .0
        };
        let (program, env) = (Path::new("/p"), Path::new("/e"));
        let mut config = of(false, "uit", false);
        {
            let ground = config.ground(program, Some(env), program);
            assert_eq!((ground.settings, ground.data), (Some(env), dir.as_path()));
            assert_eq!(ground.files, Some(files.as_path()), "as it was named");
            assert!(ground.passwords_in_data && !ground.passwords_in_settings && !ground.chat);
            assert_eq!(ground.client, ClientApproval::Off);
        }
        let open = of(true, "alles", true);
        let ground = open.ground(program, None, program);
        assert!(ground.chat && ground.passwords_in_settings);
        assert_eq!(ground.client, ClientApproval::All);
        assert!(config.checker().is_none());
        config.owner_approval = true;
        let root = crate::yes::Checker::of_root().program;
        assert_eq!(config.checker().unwrap().program, root);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_the_environment_with_defaults() {
        let (dir, id) = dir_with_account();
        let env: HashMap<String, String> = [
            ("EB_MCP_TOKEN".to_owned(), "x".repeat(40)),
            ("EB_MCP_DATA".to_owned(), dir.display().to_string()),
            (
                creds::env_name(id, "USERNAME"),
                " dion@example.nl ".to_owned(),
            ),
            (creds::env_name(id, "PASSWORD"), "geheim".to_owned()),
        ]
        .into();
        let (config, accounts) = Config::from(|n| env.get(n).cloned()).unwrap();
        assert_eq!(accounts.list().len(), 1);
        assert_eq!(config.listen, "127.0.0.1:47821".parse().unwrap());
        assert_eq!(config.hosts, ["eb-mcp", "localhost", "127.0.0.1"]);
        assert!(config.keep_signed_in);
        assert!(!config.chat_approval, "approving in the chat is asked for");
        assert_eq!(
            config.client_approval,
            crate::state::ClientApproval::Off,
            "the client asking the user is asked for"
        );
        assert_eq!(config.files, None, "no folder to read or save files in");
        assert_eq!(config.keep, Keep::default());
        assert_eq!(
            config.credentials.get(&id),
            Some(&("dion@example.nl".to_owned(), "geheim".to_owned()))
        );
    }

    /// Without `EB_MCP_DATA` the server keeps its files in a folder of the user's own, made for that user only.
    #[test]
    fn keeps_its_files_in_the_users_own_folder_without_a_data_folder() {
        let home = std::env::temp_dir().join(format!("eb-mcp-server-home-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        let roaming = home.join("AppData");
        let env: HashMap<&str, String> = [
            ("EB_MCP_TOKEN", "x".repeat(40)),
            ("EB_MCP_DATA", "  ".to_owned()),
            ("HOME", home.display().to_string()),
            ("APPDATA", roaming.display().to_string()),
        ]
        .into();
        let (config, accounts) = Config::from(|n| env.get(n).cloned()).unwrap();
        let expected = if cfg!(target_os = "macos") {
            home.join("Library/Application Support/eb-mcp-server")
        } else if cfg!(windows) {
            roaming.join("eb-mcp-server")
        } else {
            home.join(".local/share/eb-mcp-server")
        };
        assert_eq!(config.data, expected);
        assert!(config.data.is_dir(), "the folder is made");
        assert!(accounts.list().is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&config.data)
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "nobody else reads the account list");
        }
    }

    /// `XDG_DATA_HOME` is used where it is a full path, and no folder at all is an error that names the variable.
    #[test]
    fn picks_the_default_folder_per_system() {
        let none = |_: &str| None;
        let error = default_data(&none).unwrap_err();
        assert!(error.contains("EB_MCP_DATA"), "{error}");
        if cfg!(any(target_os = "macos", windows)) {
            return;
        }
        let xdg: HashMap<&str, String> = [
            ("HOME", "/home/eb".to_owned()),
            ("XDG_DATA_HOME", "/srv/data".to_owned()),
        ]
        .into();
        assert_eq!(
            default_data(&|n: &str| xdg.get(n).cloned()).unwrap(),
            PathBuf::from("/srv/data/eb-mcp-server")
        );
        let relative: HashMap<&str, String> = [
            ("HOME", "/home/eb".to_owned()),
            ("XDG_DATA_HOME", "data".to_owned()),
        ]
        .into();
        assert_eq!(
            default_data(&|n: &str| relative.get(n).cloned()).unwrap(),
            PathBuf::from("/home/eb/.local/share/eb-mcp-server")
        );
    }

    /// Akkoord in de chat is asked for, and the folder for files is an existing one, followed through its links.
    #[test]
    fn reads_which_changes_the_client_may_put_to_the_user() {
        use crate::state::ClientApproval;
        let read = |value: &str| client_approval(Some(value.to_owned()));
        assert_eq!(client_approval(None), Ok(ClientApproval::Off));
        assert_eq!(read(" uit "), Ok(ClientApproval::Off));
        assert_eq!(read("false"), Ok(ClientApproval::Off));
        assert_eq!(read("Wijzigen"), Ok(ClientApproval::Changes));
        assert_eq!(read("alles"), Ok(ClientApproval::All));
        // A plain yes does not say how far it goes, so it is no answer.
        assert!(read("ja").is_err_and(|e| e.contains("uit, wijzigen of alles")));
    }

    #[test]
    fn reads_chat_approval_and_the_folder_for_files() {
        let (dir, _) = dir_with_account();
        let files = dir.join("bestanden");
        std::fs::create_dir_all(&files).unwrap();
        let env = |files: String| -> HashMap<&str, String> {
            [
                ("EB_MCP_TOKEN", "x".repeat(40)),
                ("EB_MCP_DATA", dir.display().to_string()),
                ("EB_MCP_CHAT_APPROVAL", "ja".to_owned()),
                ("EB_MCP_FILES", files),
            ]
            .into()
        };
        let set = env(format!(" {} ", files.display()));
        let (config, _) = Config::from(|n| set.get(n).cloned()).unwrap();
        assert!(config.chat_approval);
        assert_eq!(config.files, Some(std::fs::canonicalize(&files).unwrap()));
        let gone = env(dir.join("weg").display().to_string());
        let Err(error) = Config::from(|n| gone.get(n).cloned()) else {
            panic!("a folder that is not there is refused");
        };
        assert!(error.contains("EB_MCP_FILES"), "{error}");
        let file = env(dir.join("accounts.json").display().to_string());
        assert!(Config::from(|n| file.get(n).cloned()).is_err());
    }

    /// Contents that go do not come back, so a number that does not hold is refused and not made to fit.
    #[test]
    fn takes_how_long_contents_are_kept() {
        let (dir, _) = dir_with_account();
        let config = |history: &str, requests: &str| {
            let env: HashMap<&str, String> = [
                ("EB_MCP_TOKEN", "x".repeat(40)),
                ("EB_MCP_DATA", dir.display().to_string()),
                ("EB_MCP_HISTORY_DAYS", history.to_owned()),
                ("EB_MCP_REQUEST_DAYS", requests.to_owned()),
            ]
            .into();
            Config::from(|n| env.get(n).cloned()).map(|(config, _)| config.keep)
        };
        let keep = |history_days, request_days| Keep {
            history_days,
            request_days,
        };
        assert_eq!(config("400", " 1 "), Ok(keep(400, 1)));
        assert_eq!(config("", ""), Ok(Keep::default()));
        for (history, requests, name) in [
            ("29", "14", "EB_MCP_HISTORY_DAYS"),
            ("0", "14", "EB_MCP_HISTORY_DAYS"),
            ("altijd", "14", "EB_MCP_HISTORY_DAYS"),
            ("90", "0", "EB_MCP_REQUEST_DAYS"),
            ("90", "-1", "EB_MCP_REQUEST_DAYS"),
            ("90", "99999", "EB_MCP_REQUEST_DAYS"),
        ] {
            let why = config(history, requests).unwrap_err();
            assert!(why.contains(name), "{why}");
        }
    }

    #[test]
    fn refuses_a_short_token_and_a_bad_flag() {
        let (dir, _) = dir_with_account();
        let data = dir.display().to_string();
        let short: HashMap<&str, String> = [
            ("EB_MCP_TOKEN", "kort".to_owned()),
            ("EB_MCP_DATA", data.clone()),
        ]
        .into();
        assert!(Config::from(|n| short.get(n).cloned()).is_err());
        let bad: HashMap<&str, String> = [
            ("EB_MCP_TOKEN", "x".repeat(40)),
            ("EB_MCP_DATA", data),
            ("EB_MCP_CHAT_APPROVAL", "misschien".to_owned()),
        ]
        .into();
        assert!(Config::from(|n| bad.get(n).cloned()).is_err());
    }

    /// What `eb-mcp-server service status` and a person with curl ask: the name and the version, without a
    /// token, and only under a Host the server takes.
    #[tokio::test]
    async fn health_says_the_name_and_version_without_a_token() {
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let ask = |host: &'static str| async move {
            let request = axum::http::Request::get(HEALTH_PATH)
                .header("host", host)
                .body(axum::body::Body::empty())
                .unwrap();
            let response = health_router(&["localhost".to_owned(), "127.0.0.1".to_owned()])
                .oneshot(request)
                .await
                .unwrap();
            let status = response.status().as_u16();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            (status, String::from_utf8(body.to_vec()).unwrap())
        };
        let (status, body) = ask("127.0.0.1:47821").await;
        assert_eq!(status, 200);
        let said: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            said,
            serde_json::json!({"name": "eb-mcp-server", "version": env!("CARGO_PKG_VERSION")})
        );
        assert_eq!(ask("LocalHost").await.0, 200);
        // A web page that reaches 127.0.0.1 through a name of its own gets nothing.
        let (status, body) = ask("evil.example:47821").await;
        assert_eq!((status, body.as_str()), (403, ""));
    }

    /// The whole way `service status` goes: a server on a port of this computer, asked over HTTP.
    #[tokio::test]
    async fn asks_a_running_server_for_its_version() {
        let serve = |router: axum::Router| async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            tokio::spawn(async move { axum::serve(listener, router).await });
            address
        };
        let ours = serve(health_router(&["127.0.0.1".to_owned()])).await;
        assert_eq!(
            ask_health(ours).await,
            Health::Version(env!("CARGO_PKG_VERSION").to_owned())
        );
        // A version before 0.9.1 has no such path and asks a token for everything.
        let older = serve(axum::Router::new().fallback(|| async {
            (
                axum::http::StatusCode::UNAUTHORIZED,
                "Token ontbreekt of klopt niet",
            )
        }))
        .await;
        assert_eq!(ask_health(older).await, Health::Other(401));
        // Another program that happens to answer with JSON is not taken for the server.
        let other = serve(axum::Router::new().fallback(|| async {
            axum::Json(serde_json::json!({"name": "iets anders", "version": "1"}))
        }))
        .await;
        assert_eq!(ask_health(other).await, Health::Other(200));
        let nobody = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap()
        };
        assert_eq!(ask_health(nobody).await, Health::Silent);
    }

    #[test]
    fn asks_a_server_that_binds_every_address_on_this_computer() {
        let address = |text: &str| -> SocketAddr { text.parse().unwrap() };
        assert_eq!(
            local_address(address("0.0.0.0:47821")),
            address("127.0.0.1:47821")
        );
        assert_eq!(local_address(address("[::]:47821")), address("[::1]:47821"));
        assert_eq!(local_address(address("10.0.0.5:1")), address("10.0.0.5:1"));
        assert_eq!(host_without_port("127.0.0.1:47821"), "127.0.0.1");
        assert_eq!(host_without_port("[::1]:47821"), "::1");
        assert_eq!(host_without_port("eb-mcp"), "eb-mcp");
    }

    /// The parts the commands around the server use on their own read the same settings as the server.
    #[test]
    fn the_parts_of_the_settings_read_alone_as_they_do_in_the_whole() {
        let (dir, id) = dir_with_account();
        let env: HashMap<String, String> = [
            ("EB_MCP_DATA".to_owned(), format!(" {} ", dir.display())),
            ("EB_MCP_LISTEN".to_owned(), " 127.0.0.1:1234 ".to_owned()),
            (creds::env_name(id, "USERNAME"), "a@example.nl".to_owned()),
            (creds::env_name(id, "PASSWORD"), "geheim".to_owned()),
        ]
        .into();
        let var = |n: &str| env.get(n).cloned();
        assert_eq!(data_folder(&var).unwrap(), dir);
        assert_eq!(
            listen_address(&var).unwrap(),
            "127.0.0.1:1234".parse().unwrap()
        );
        let accounts = open_accounts(&dir).unwrap();
        assert_eq!(
            credentials_given(&accounts, &var).get(&id),
            Some(&("a@example.nl".to_owned(), "geheim".to_owned()))
        );
        assert_eq!(
            listen_address(&|_: &str| None).unwrap(),
            DEFAULT_LISTEN.parse().unwrap()
        );
        assert!(listen_address(&|_: &str| Some("47821".to_owned())).is_err());
    }

    #[test]
    fn names_the_credential_variables_by_account_id() {
        let id = Uuid::parse_str("0a1b2c3d-0000-4000-8000-00000000abcd").unwrap();
        assert_eq!(
            creds::env_name(id, "PASSWORD"),
            "EB_MCP_ACCOUNT_0A1B2C3D00004000800000000000ABCD_PASSWORD"
        );
    }
}
