//! `eb-mcp-server`: the core of EB MCP without windows, for a server behind an MCP gateway (Bifrost).
//!
//! The same tools, sign-in, approval queue and request log as the app, set up from the environment:
//!
//! - `EB_MCP_TOKEN` (required, at least 32 characters): the bearer token the gateway sends.
//! - `EB_MCP_DATA`: the folder with `accounts.json` (the account list, as the app writes it, with each
//!   account's rights), and the request log and approval history EB MCP keeps there. Without it the server
//!   uses a folder of the user's own (`default_data`): `~/Library/Application Support/eb-mcp-server` on macOS,
//!   `$XDG_DATA_HOME/eb-mcp-server` or `~/.local/share/eb-mcp-server` elsewhere. A folder that is not there yet
//!   is made for its user only. The image sets `/data` (server.Dockerfile).
//! - `EB_MCP_ACCOUNT_<id>_USERNAME` and `_PASSWORD` per account (`creds::env_name`): there is no 1Password app
//!   or Keychain on a server.
//! - `EB_MCP_LISTEN` (default `127.0.0.1:47821`) and `EB_MCP_HOSTS` (default `eb-mcp,localhost,127.0.0.1`): the
//!   address to bind and the Host names a request may use, comma-separated, without a port. The default takes
//!   requests of this computer only; a container has to bind every address to be reached at all, so the image
//!   sets `0.0.0.0:47821` (server.Dockerfile).
//! - `EB_MCP_KEEP_SIGNED_IN` (default `true`): Blijf ingelogd. With `false`, `EB_MCP_IDLE_MINUTES` (default 30).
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
//!   refused as before. With this on, a call is answered as an event stream.
//! - `EB_MCP_FILES` (optional, an existing folder): the only folder a tool reads a file from by path (`pad`) or
//!   saves a file in (`map`). Without it both are refused, and a file comes in the call or through the upload
//!   service (upload.rs). A path is followed through its links first, so a link out of the folder is refused.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use uuid::Uuid;

use crate::accounts::AccountStore;
use crate::ebapi::EbClient;
use crate::signin::{SessionJar, SigninEvent, SigninView};
use crate::state::{AppEvent, AppState};
use crate::{approvals, creds, logstore, mcp, signin};

/// How the server was asked to run.
pub struct Config {
    pub token: String,
    pub data: PathBuf,
    pub listen: SocketAddr,
    pub hosts: Vec<String>,
    pub keep_signed_in: bool,
    pub idle_minutes: u32,
    pub chat_approval: bool,
    pub client_approval: crate::state::ClientApproval,
    pub files: Option<PathBuf>,
    pub credentials: HashMap<Uuid, (String, String)>,
}

/// The shortest token the server accepts: the app makes 64 hex characters.
const MIN_TOKEN: usize = 32;

/// How often the request log and the approval history are saved at most, when they changed (as in the app).
const SAVE_EVERY: Duration = Duration::from_secs(30);

/// How often Blijf ingelogd asks e-Boekhouden whether each session still stands (as in the app).
const KEEP_ALIVE_EVERY: Duration = Duration::from_secs(5 * 60);

impl Config {
    /// The configuration from the process's environment. The accounts are read from `EB_MCP_DATA` first,
    /// since their ids name the credential variables.
    pub fn from_env() -> Result<(Self, AccountStore), String> {
        Self::from(|name| std::env::var(name).ok())
    }

    fn from(var: impl Fn(&str) -> Option<String>) -> Result<(Self, AccountStore), String> {
        let token = var("EB_MCP_TOKEN").unwrap_or_default().trim().to_owned();
        if token.chars().count() < MIN_TOKEN {
            return Err(format!(
                "EB_MCP_TOKEN ontbreekt of is korter dan {MIN_TOKEN} tekens"
            ));
        }
        let data = match given(&var, "EB_MCP_DATA") {
            Some(folder) => PathBuf::from(folder),
            None => default_data(&var)?,
        };
        let listen = var("EB_MCP_LISTEN")
            .unwrap_or_else(|| DEFAULT_LISTEN.into())
            .parse()
            .map_err(|e| format!("EB_MCP_LISTEN is geen adres met poort: {e}"))?;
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
        let chat_approval = flag(var("EB_MCP_CHAT_APPROVAL"), false, "EB_MCP_CHAT_APPROVAL")?;
        let client_approval = client_approval(var("EB_MCP_CLIENT_APPROVAL"))?;
        let files = match var("EB_MCP_FILES")
            .map(|f| f.trim().to_owned())
            .filter(|f| !f.is_empty())
        {
            // Followed through its links once, here: a path is compared with the folder as it really is.
            Some(folder) => Some(
                std::fs::canonicalize(&folder)
                    .ok()
                    .filter(|f| f.is_dir())
                    .ok_or(format!("EB_MCP_FILES is geen bestaande map: {folder}"))?,
            ),
            None => None,
        };
        make_private(&data)?;
        let accounts = AccountStore::open(&data)
            .map_err(|e| format!("accounts.json in {} niet te lezen: {e}", data.display()))?;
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
        Ok((
            Self {
                token,
                data,
                listen,
                hosts,
                keep_signed_in,
                idle_minutes,
                chat_approval,
                client_approval,
                files,
                credentials,
            },
            accounts,
        ))
    }
}

/// The address the server binds unless `EB_MCP_LISTEN` names another: this computer only.
const DEFAULT_LISTEN: &str = "127.0.0.1:47821";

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
pub async fn run(config: Config, accounts: AccountStore) -> Result<(), String> {
    let account_count = accounts.list().len();
    let missing: Vec<String> = accounts
        .list()
        .iter()
        .filter(|a| !config.credentials.contains_key(&a.id))
        .map(|a| a.label.clone())
        .collect();
    creds::use_environment(config.credentials);

    let state = Arc::new(AppState::new(
        accounts,
        EbClient::production(),
        Arc::new(SessionJar::default()),
    ));
    state.log.open(logstore::log_file(&config.data));
    state.approvals.open(approvals::history_file(&config.data));
    // A call through a gateway may not stay open for minutes: a change that needs approval answers at once.
    state.set_approval_wait(None);
    state.set_headless();
    state.set_chat_approval(config.chat_approval);
    state.set_client_approval(config.client_approval);
    crate::tools::limit_files_to(config.files.clone());

    let signing = state.clone();
    state.on_sign_in(move |id| {
        let view: Arc<dyn SigninView> = Arc::new(Logged);
        tokio::spawn(signin::sign_in(
            view,
            signing.clone(),
            signing.signins.clone(),
            id,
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
            tokio::time::sleep(Duration::from_secs(60)).await;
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
        "EB MCP {} serves {} on {} (hosts {}), {} account(s), Blijf ingelogd {}, akkoord in de chat {}, akkoord via de client {}, bestanden {}",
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
        config
            .files
            .as_ref()
            .map_or("uit".to_owned(), |f| f.display().to_string()),
    );
    if !missing.is_empty() {
        log::warn!(
            "no credentials in the environment for: {}",
            missing.join(", ")
        );
    }

    let router = mcp::router_with(
        state.clone(),
        Arc::new(RwLock::new(config.token)),
        &config.hosts,
        config.client_approval != crate::state::ClientApproval::Off,
    );
    let result = tokio::select! {
        served = mcp::serve_at(config.listen, router) => served.map_err(|e| format!("de server stopte: {e}")),
        _ = stopped() => Ok(()),
    };
    state.sign_out_all("eb-mcp-server stopt");
    save(&state).await;
    result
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

    #[test]
    fn names_the_credential_variables_by_account_id() {
        let id = Uuid::parse_str("0a1b2c3d-0000-4000-8000-00000000abcd").unwrap();
        assert_eq!(
            creds::env_name(id, "PASSWORD"),
            "EB_MCP_ACCOUNT_0A1B2C3D00004000800000000000ABCD_PASSWORD"
        );
    }
}
