//! What the app does, without its windows: the stores opened, the MCP server started, the loops that save, keep
//! sessions alive and gather new proposals, and one method per thing a button in the app does. The shell (the
//! Mac app, through `eb-mcp-ffi`) starts one `Service` and calls it; what only a window can
//! do (open a file in its app, the Dock icon, a notification) the shell does itself through `Shell`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use uuid::Uuid;

use crate::accounts::{Account, AccountInput, AccountStore, Store};
use crate::approvals::{self, Place};
use crate::connect;
use crate::creds;
use crate::ebapi::EbClient;
use crate::logstore;
use crate::mcp;
use crate::menubar;
use crate::reqlog;
use crate::secrets;
use crate::settings::{Settings, SettingsStore};
use crate::signin::{self, By, SessionJar, SigninView};
use crate::state::{self, AppEvent, AppState, SessionView, Stays};
use crate::statement;
use crate::tools;

/// How often the request log is saved at most, when it changed.
const LOG_SAVE_INTERVAL: Duration = Duration::from_secs(30);

const MINUTE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });

/// How long proposals that come up close together are gathered into one notification.
const NOTIFY_GATHER: Duration = Duration::from_secs(2);

/// How long an app that starts waits for the one before it (an update starts it again) to let go of its folder.
const TAKE_OVER: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });

/// Opens the approvals in `dir`, which is this app's alone while it runs.
fn open_approvals(approvals: &approvals::Approvals, dir: &Path) -> Result<(), String> {
    use crate::proposals::NotOpen;
    let until = std::time::Instant::now() + TAKE_OVER;
    loop {
        match approvals.open_in(dir) {
            Ok(()) => return Ok(()),
            Err(NotOpen::InUse) if std::time::Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(NotOpen::InUse) => {
                return Err("EB MCP draait al en gebruikt dezelfde map; sluit die eerst".into());
            }
            Err(NotOpen::Failed(why)) => {
                return Err(format!(
                    "De wachtende voorstellen zijn niet te openen: {why}"
                ));
            }
        }
    }
}

/// Where the service keeps its files and where it listens.
pub struct Config {
    /// The app's config folder: accounts, settings, the request log, the approval history and the token.
    pub dir: PathBuf,
    /// Downloads, where exports go first; the config folder when it is missing or cannot be written.
    pub downloads: Option<PathBuf>,
    /// The port of the local MCP server (`mcp::PORT` for the installed app).
    pub port: u16,
}

/// What a shell does for the service: show the steps of a sign-in, and tell the user about proposals that came up.
pub trait Shell: SigninView {
    /// Proposals came up and Instellingen asks for a notification. They came up close together and are announced
    /// once each (`Arrivals`). The shell decides whether one of its windows has the focus already, and if not
    /// shows a notification (`notification_text`).
    fn approvals_arrived(&self, fresh: &[approvals::Proposal]);
}

/// What the UI shows about the local server. The token itself never leaves Rust unless the user asks to copy it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub url: String,
    pub token_tail: String,
    pub running: bool,
    pub error: Option<String>,
    pub sessions: usize,
    pub log_count: usize,
    /// How many tools the server offers.
    pub tool_count: usize,
}

/// An account with what is happening to it right now.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    #[serde(flatten)]
    pub account: Account,
    pub session: Option<SessionView>,
    pub signing_in: bool,
    /// The newest step of this account's latest sign-in since EB MCP started, its end state included.
    pub signin: Option<signin::SigninEvent>,
}

/// "Vanaf 31 december ruimt EB MCP op", with what goes and what can be done about it.
pub fn forgetting_words(at: u64, keep: crate::settings::Keep) -> String {
    const MONTHS: [&str; 12] = [
        "januari",
        "februari",
        "maart",
        "april",
        "mei",
        "juni",
        "juli",
        "augustus",
        "september",
        "oktober",
        "november",
        "december",
    ];
    use chrono::Datelike;
    let day = i64::try_from(at)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|at| at.with_timezone(&chrono::Local))
        .map(|at| format!("{} {}", at.day(), MONTHS[at.month0() as usize]))
        .unwrap_or_default();
    format!(
        "Vanaf {day} ruimt EB MCP op. Van wijzigingen ouder dan {} gaan de namen, bedragen en teksten weg. Verzoeken ouder dan {} gaan helemaal weg. Dit komt niet terug. Wil je iets houden? Maak dan eerst een export, of kies bij Instellingen een langere tijd.",
        days(keep.history_days),
        days(keep.request_days)
    )
}

fn days(days: u32) -> String {
    match days {
        365 => "1 jaar".to_owned(),
        days => format!("{days} dagen"),
    }
}

/// That it is not known how long the user wanted to keep contents.
fn unsure_words(keep: crate::settings::Keep) -> String {
    format!(
        "EB MCP kon niet lezen hoelang je gegevens wilt bewaren. Voor de zekerheid bewaart het nu de geschiedenis {} en verzoeken {}. Is dat te lang? Kies dan een kortere tijd bij Instellingen, Bewaren.",
        days(keep.history_days),
        days(keep.request_days)
    )
}

/// The MCP token and whether the server runs.
struct Server {
    token: Arc<RwLock<String>>,
    store: Box<dyn secrets::SecretStore>,
    error: Mutex<Option<String>>,
}

impl Server {
    fn token(&self) -> String {
        self.token.read().unwrap().clone()
    }
}

pub struct Service {
    pub state: Arc<AppState>,
    pub settings: Arc<SettingsStore>,
    server: Arc<Server>,
    /// Something the user should know from the start of this run (a damaged accounts.json that was kept aside).
    notice: Option<String>,
    dir: PathBuf,
    downloads: Option<PathBuf>,
    port: u16,
    shell: Arc<dyn Shell>,
    runtime: tokio::runtime::Handle,
}

impl Service {
    /// Opens the stores in `config.dir`, starts the MCP server and the loops on `runtime`, and returns the service.
    /// Fails when accounts.json can be neither read nor set aside, and when the folder of what waits cannot be used.
    pub fn start(
        config: Config,
        shell: Arc<dyn Shell>,
        runtime: tokio::runtime::Handle,
    ) -> Result<Arc<Service>, String> {
        let Config {
            dir,
            downloads,
            port,
        } = config;
        let (accounts, notice) = AccountStore::open_or_recover(&dir)?;
        let settings = Arc::new(SettingsStore::open(&dir));
        let app_state = Arc::new(AppState::new(
            accounts,
            EbClient::production(),
            Arc::new(SessionJar::default()),
        ));
        // What waits, the approval history, and the request log with its statistics of earlier runs, before the
        // server takes its first call. What still waited when EB MCP stopped goes on waiting.
        open_approvals(&app_state.approvals, &dir)?;
        app_state.open_imported(&dir);
        app_state.take_up(&dir);
        app_state.set_approval_wait(approval_wait(&settings.get()));
        app_state.set_keep(settings.get().keep());
        app_state.set_unsure_how_long(settings.unsure_how_long());
        // Calls logged by 0.4.0 carry no wait yet: their proposals' records know when it began and ended.
        for detail in app_state.approvals.since(0) {
            let record = &detail.record;
            if record.decision != Some(approvals::Decision::Auto) {
                app_state.log.backfill_wait(
                    record.proposal.id,
                    &record.proposal.tool,
                    record.proposal.asked_at,
                    record.decided_at,
                );
            }
        }

        // The MCP token lives in a file only the user can read (secrets::token_store), where the bridge reads it
        // too without a Keychain prompt. Release builds move the token of an older version out of the Keychain
        // once, so clients linked with it keep working.
        let token_store = secrets::token_store(&dir);
        #[cfg(not(debug_assertions))]
        secrets::migrate_token(token_store.as_ref(), &secrets::SystemStore);
        let server = match secrets::load_or_create_token(token_store.as_ref()) {
            Ok(token) => Arc::new(Server {
                token: Arc::new(RwLock::new(token)),
                store: token_store,
                error: Mutex::new(None),
            }),
            Err(e) => Arc::new(Server {
                token: Arc::new(RwLock::new(String::new())),
                store: token_store,
                error: Mutex::new(Some(format!(
                    "Het MCP-token in {} kon niet worden gelezen of bewaard: {e}",
                    secrets::token_file(&dir).display()
                ))),
            }),
        };

        let service = Arc::new(Service {
            state: app_state,
            settings,
            server,
            notice,
            dir,
            downloads,
            port,
            shell,
            runtime,
        });
        // The `inloggen` tool starts a sign-in exactly as the windows do. Weak: the state keeps this closure.
        let weak = Arc::downgrade(&service);
        service.state.on_sign_in(move |id| {
            if let Some(service) = weak.upgrade() {
                service.sign_in_by(id, By::Itself);
            }
        });
        service.spawn_loops();
        if service.server.error.lock().unwrap().is_none() {
            service.spawn_server();
        }
        Ok(service)
    }

    /// The request log saved, notifications gathered, the approval history saved, sessions signed out when idle
    /// or kept alive.
    fn spawn_loops(self: &Arc<Self>) {
        // The request log is saved when it changed, at most every LOG_SAVE_INTERVAL, and at quit.
        let saving = self.state.clone();
        self.runtime.spawn(async move {
            loop {
                tokio::time::sleep(LOG_SAVE_INTERVAL).await;
                save_log(&saving).await;
            }
        });

        // Proposals that came up get a notification when Instellingen asks for it; those close together share one.
        let (arrived, mut arrivals) = tokio::sync::mpsc::unbounded_channel::<()>();
        let (notifying, choices, shell) = (
            self.state.clone(),
            self.settings.clone(),
            self.shell.clone(),
        );
        self.runtime.spawn(async move {
            let mut seen = Arrivals {
                seen: notifying.approvals.last_id(),
            };
            while arrivals.recv().await.is_some() {
                tokio::time::sleep(NOTIFY_GATHER).await;
                while arrivals.try_recv().is_ok() {}
                let fresh = seen.fresh(&notifying.approvals.list(), notifying.approvals.last_id());
                // Off in Instellingen: what came up is still marked as seen, so turning it on again does not
                // announce old proposals.
                if !fresh.is_empty() && choices.get().notify_approvals {
                    shell.approvals_arrived(&fresh);
                }
            }
        });

        // A change of the queue or the history may lead to a notification and is saved. The app forwards the
        // same events to its windows itself.
        let mut events = self.state.events.subscribe();
        let watching = self.state.clone();
        let runtime = self.runtime.clone();
        self.runtime.spawn(async move {
            loop {
                match events.recv().await {
                    Ok(AppEvent::ApprovalsChanged)
                    // Events were dropped while this loop was busy: one of them may have been about the queue.
                    | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let _ = arrived.send(());
                        let saving = watching.clone();
                        runtime.spawn(async move { save_approvals(&saving).await });
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        // Every minute: idle sign-out, or with Blijf ingelogd the check that keeps the sessions alive.
        let (idle_state, settings) = (self.state.clone(), self.settings.clone());
        self.runtime.spawn(async move {
            let mut kept_alive: Option<std::time::Instant> = None;
            loop {
                tokio::time::sleep(MINUTE).await;
                idle_state.every_minute();
                let now = settings.get();
                let stays = match now.keep_signed_in {
                    true => Stays::Kept,
                    false => Stays::Idle(Duration::from_secs(u64::from(now.idle_minutes) * 60)),
                };
                idle_state.look_after_sessions(stays, &mut kept_alive).await;
            }
        });
    }

    fn spawn_server(self: &Arc<Self>) {
        let (serve_state, token, report, events, port) = (
            self.state.clone(),
            self.server.token.clone(),
            self.server.clone(),
            self.state.events.clone(),
            self.port,
        );
        self.runtime.spawn(async move {
            if let Err(e) = mcp::serve_on(port, serve_state, token).await {
                log::error!("MCP server stopped: {e}");
                *report.error.lock().unwrap() = Some(format!("Poort {port} is niet vrij: {e}"));
                // The windows read server_info again on a state event; without one they keep showing the server
                // as running.
                let _ = events.send(AppEvent::SessionsChanged);
            }
        });
    }

    /// The runtime the service runs its work on.
    pub fn runtime(&self) -> &tokio::runtime::Handle {
        &self.runtime
    }

    /// The app's config folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn server_info(&self) -> ServerInfo {
        let error = self.server.error.lock().unwrap().clone();
        ServerInfo {
            url: self.url(),
            token_tail: secrets::token_tail(&self.server.token()).to_owned(),
            running: error.is_none(),
            error,
            sessions: self.state.session_count(),
            log_count: self.state.log.len(),
            tool_count: tools::tool_count(),
        }
    }

    /// The address AI clients reach the MCP server at.
    pub fn url(&self) -> String {
        mcp::url_at(self.port)
    }

    /// The notice of this start, if any; the UI shows it once it has loaded.
    pub fn startup_notice(&self) -> Option<String> {
        let notices: Vec<String> = [self.notice.clone(), self.forgetting_notice()]
            .into_iter()
            .flatten()
            .collect();
        (!notices.is_empty()).then(|| notices.join("\n\n"))
    }

    /// What the menu-bar icon shows (menubar.rs). `update_waiting`: the shell knows whether an update waits.
    pub fn menubar_facts(&self, update_waiting: bool) -> menubar::Facts {
        let sessions = self.state.sessions();
        menubar::Facts {
            server_stopped: self.server.error.lock().unwrap().is_some(),
            session_expired: sessions.iter().any(|s| s.expired),
            signing_in: self.state.signins.any_running(),
            running_calls: self.state.log.running(),
            update_waiting,
            signed_in: sessions.iter().filter(|s| !s.expired).count(),
        }
    }

    pub fn accounts_list(&self) -> Vec<AccountView> {
        let sessions = self.state.sessions();
        self.state
            .accounts
            .list()
            .into_iter()
            .map(|account| {
                let (signing_in, signin) = self.state.signins.state_of(account.id);
                AccountView {
                    session: sessions
                        .iter()
                        .find(|s| s.account_id == account.id)
                        .cloned(),
                    signing_in,
                    signin,
                    account,
                }
            })
            .collect()
    }

    /// Starts a sign-in for this account; its steps go to the shell.
    pub fn sign_in(&self, id: Uuid) {
        self.sign_in_by(id, By::Window);
    }

    fn sign_in_by(&self, id: Uuid, by: By) {
        let view: Arc<dyn SigninView> = self.shell.clone();
        self.runtime.spawn(signin::sign_in(
            view,
            self.state.clone(),
            self.state.signins.clone(),
            id,
            by,
        ));
    }

    /// Alles inloggen: starts a sign-in for every account without a session that stands. They run side by side, a
    /// few at a time (signin.rs, `Signins`); the ids come back so the window can show each one as started.
    pub fn sign_in_all(&self) -> Vec<Uuid> {
        let ids = self.state.signed_out_accounts();
        for id in &ids {
            self.sign_in(*id);
        }
        ids
    }

    pub fn signin_cancel(&self, id: Uuid) {
        self.state.signins.cancel(id);
    }

    pub fn signin_code(&self, id: Uuid, code: String) -> Result<(), String> {
        self.state.signins.give_code(id, code)
    }

    /// Instellingen › Diagnose: the last sign-ins, step by step, without passwords, codes or cookies.
    pub fn signin_traces(&self) -> Vec<signin::Trace> {
        self.state.signins.traces()
    }

    pub fn sign_out(&self, id: Uuid) {
        self.state.sign_out(id, "Uitloggen gekozen");
    }

    pub fn sign_out_all(&self) {
        self.state.sign_out_all("Alles uitloggen gekozen");
    }

    /// The Login items in 1Password for the account picker; never a password. The shell brings its window back
    /// after 1Password's prompt.
    pub async fn op_items(&self) -> Result<Vec<creds::OpItem>, creds::OpListError> {
        creds::op_items().await
    }

    /// Saving checks the account right away by signing in once through e-Boekhouden's API (signin.rs).
    pub fn account_add(
        &self,
        input: AccountInput,
        password: Option<String>,
    ) -> Result<Account, String> {
        if input.store == Store::System && password.as_deref().unwrap_or_default().is_empty() {
            return Err("Vul het wachtwoord in".into());
        }
        let account = self.state.change_accounts(|accounts| accounts.add(input))?;
        if account.store == Store::System
            && let Err(e) =
                creds::save_password(account.id, password.as_deref().unwrap_or_default())
        {
            let _ = self
                .state
                .change_accounts(|accounts| accounts.remove(account.id));
            return Err(format!("Het wachtwoord kon niet in de sleutelhanger: {e}"));
        }
        self.sign_in(account.id);
        Ok(account)
    }

    /// `before` is what the window had when it opened: only what is another than that is changed. A new password is optional: empty keeps
    /// the one in the store.
    pub fn account_update(
        &self,
        id: Uuid,
        before: AccountInput,
        input: AccountInput,
        password: Option<String>,
    ) -> Result<Account, String> {
        let app_state = &self.state;
        let was = app_state
            .accounts
            .get(id)
            .ok_or("Dit account bestaat niet meer")?;
        if input.store == Store::System
            && input.store != before.store
            && was.store != Store::System
            && password.as_deref().unwrap_or_default().is_empty()
        {
            return Err("Vul het wachtwoord in voor de sleutelhanger".into());
        }
        let account = app_state.change_accounts(|accounts| accounts.update(id, &before, input))?;
        let mut another_way = !was.signs_in_as(&account);
        match account.store {
            Store::System => {
                if let Some(password) = password.filter(|p| !p.is_empty()) {
                    creds::save_password(id, &password)?;
                    another_way = true;
                }
            }
            // Switching to 1Password takes the old password out of the system store.
            Store::OnePassword => creds::delete_password(id)?,
        }
        // Only then a try is another one than the one that failed. A new name is not.
        if another_way {
            app_state.signins.forget_failed(id);
        }
        Ok(account)
    }

    pub fn account_remove(&self, id: Uuid) -> Result<(), String> {
        let app_state = &self.state;
        app_state.signins.cancel(id);
        app_state.sign_out(id, "account verwijderd");
        creds::delete_password(id)?;
        app_state.change_accounts(|accounts| accounts.remove(id))?;
        app_state.signins.forget(id);
        let _ = app_state.events.send(AppEvent::SessionsChanged);
        Ok(())
    }

    pub fn settings_get(&self) -> Settings {
        self.settings.get()
    }

    /// Saves the settings and returns those that were set before, so the shell applies only what changed (the
    /// appearance, the Dock icon).
    pub fn settings_set(&self, value: Settings) -> Result<Settings, String> {
        let before = self.settings.get();
        let (wait, keep) = (approval_wait(&value), value.keep());
        self.settings.set(value)?;
        // From the next minute on.
        self.state.set_keep(keep);
        self.state
            .set_unsure_how_long(self.settings.unsure_how_long());
        // Tool calls that start from now on wait this long; a call that waits already keeps its own limit.
        self.state.set_approval_wait(wait);
        Ok(before)
    }

    /// The changes AI clients asked for that wait for the user's approval, oldest first.
    pub fn approvals_list(&self) -> Vec<approvals::Proposal> {
        self.state.approvals.list()
    }

    /// Goedkeuren of one of them. Only this lets the request go to e-Boekhouden, and only after a look whether it is
    /// still what was shown (again.rs). `revision`: the one that stood on the screen. Another one waits by now: nothing goes.
    pub fn approval_approve(&self, id: u64, revision: u64) -> Result<(), String> {
        let approvals = &self.state.approvals;
        let answered = approvals.approve_shown(id, revision, state::now_ms());
        let _ = self.state.events.send(AppEvent::ApprovalsChanged);
        answered.map_err(|why| match why {
            // The second is of the chat only.
            approvals::NotApproved::Gone | approvals::NotApproved::ByQuestion => NOT_WAITING.into(),
            approvals::NotApproved::Changed(_) => CHANGED_MEANWHILE.into(),
            approvals::NotApproved::SameFile(_) => approvals::SAME_FILE.into(),
        })
    }

    /// Weigeren of one of them.
    pub fn approval_refuse(&self, id: u64) -> Result<(), String> {
        let refused = self.state.approvals.refuse(id, state::now_ms());
        let _ = self.state.events.send(AppEvent::ApprovalsChanged);
        refused.then_some(()).ok_or_else(|| NOT_WAITING.into())
    }

    /// Akkoord, "Terug naar de AI-client": the user sends a waiting proposal back with a remark instead of
    /// approving or refusing it. Nothing goes to e-Boekhouden. The AI client gets the remark as the answer to its
    /// call (or through `akkoord_status`), with the sheet as the user left it when the proposal is a statement,
    /// so it can make a new proposal from there. `revision`: the one that stood on the screen, for a remark is about that one.
    pub fn approval_return(&self, id: u64, revision: u64, remark: &str) -> Result<(), String> {
        let remark = returned_remark(remark)?;
        let answered = self.state.approvals.give_back(
            id,
            revision,
            &remark,
            |remark, statement| returned_message(Place::Window, remark, statement),
            state::now_ms(),
        );
        let _ = self.state.events.send(AppEvent::ApprovalsChanged);
        answered.map_err(|why| match why {
            // The second is of the chat only.
            approvals::NotApproved::Gone | approvals::NotApproved::ByQuestion => NOT_WAITING.into(),
            approvals::NotApproved::Changed(_) => REMARK_TOO_LATE.into(),
            approvals::NotApproved::SameFile(_) => approvals::SAME_FILE.into(),
        })
    }

    /// Akkoord, the sheet "Afschrift controleren": the lines of the statement a waiting proposal reads in, with
    /// what goes along and why not.
    pub fn approval_statement(&self, id: u64) -> Result<statement::View, String> {
        self.state
            .approvals
            .statement(id)
            .ok_or_else(|| NO_STATEMENT.to_owned())
    }

    /// One change on that sheet: the columns, the start line, the account, a rule, a tick. The proposal follows,
    /// so what is approved is what the sheet shows. `revision`: the one of the sheet it was made on.
    pub fn approval_statement_edit(
        &self,
        id: u64,
        revision: u64,
        edit: statement::Edit,
    ) -> Result<statement::View, String> {
        let view = self
            .state
            .approvals
            .statement_edit(id, revision, edit, |statement, went| {
                self.state.read_before(statement, went)
            })
            .ok_or_else(|| NO_STATEMENT.to_owned())??;
        let _ = self.state.events.send(AppEvent::ApprovalsChanged);
        Ok(view)
    }

    /// Alles goedkeuren: exactly the proposals the user saw, each with the revision that was shown, so one that came up or changed
    /// meanwhile is never approved unseen. Says which were approved now and which were not.
    pub fn approvals_approve_all(&self, shown: &[(u64, u64)]) -> approvals::DecideAll {
        let shown: Vec<_> = shown.iter().map(|(id, seen)| (*id, Some(*seen))).collect();
        self.answer_all(&shown, true)
    }

    /// Alles weigeren: exactly the proposals the user saw.
    pub fn approvals_refuse_all(&self, ids: &[u64]) -> approvals::DecideAll {
        let shown: Vec<_> = ids.iter().map(|id| (*id, None)).collect();
        self.answer_all(&shown, false)
    }

    fn answer_all(&self, shown: &[(u64, Option<u64>)], approve: bool) -> approvals::DecideAll {
        let approvals = &self.state.approvals;
        let done = approvals.decide_all_shown(shown, approve, state::now_ms());
        let _ = self.state.events.send(AppEvent::ApprovalsChanged);
        done
    }

    /// What AI clients changed or asked to change, newest first, without the technical data.
    pub fn approvals_history(&self, limit: Option<usize>) -> Vec<approvals::Record> {
        self.state.approvals.history(limit)
    }

    /// One proposal with its technical data: the tool's arguments, the request body and the result.
    pub fn approval_get(&self, id: u64) -> Result<approvals::Detail, String> {
        self.state
            .approvals
            .get(id)
            .ok_or_else(|| "Dit voorstel staat niet meer in de geschiedenis".into())
    }

    /// Akkoord: the file a waiting proposal sends along, for its preview: the bytes the tool read, which are what
    /// goes out after Goedkeuren. Only the file of a proposal that still waits; any other id is refused.
    pub fn approval_file(&self, id: u64) -> Result<approvals::FilePreview, String> {
        let (file, sent) = self
            .state
            .approvals
            .waiting_file(id)
            .ok_or_else(|| NO_FILE.to_owned())?;
        Ok(file.preview(&sent))
    }

    /// Akkoord: the file of a waiting proposal on disk, for the shell to open in its own app (Voorvertoning, the
    /// PDF reader) or, with `reveal`, to show in Finder. Only the file of a proposal that still waits,
    /// and opening only a PDF or an image: the AI client named the file, and opening anything else could run it.
    pub fn approval_file_path(&self, id: u64, reveal: bool) -> Result<PathBuf, String> {
        let (file, _) = self
            .state
            .approvals
            .waiting_file(id)
            .ok_or_else(|| NO_FILE.to_owned())?;
        if !Path::new(&file.path).is_file() {
            return Err(format!("{} staat niet meer op {}.", file.name, file.path));
        }
        if !reveal && !file.openable {
            return Err(format!(
                "{} is geen pdf of afbeelding: zo'n bestand opent EB MCP niet zelf. Bekijk het in zijn map.",
                file.name
            ));
        }
        Ok(PathBuf::from(file.path))
    }

    /// The usernames and 1Password references of the accounts: an export masks them wherever they show up.
    fn hidden_account_values(&self) -> Vec<String> {
        let mut hidden = Vec::new();
        for account in self.state.accounts.list() {
            hidden.push(account.username);
            hidden.extend(account.op_ref);
        }
        hidden
    }

    /// Where an export goes: Downloads, or the app's config folder when that fails.
    fn export_dirs(&self) -> Vec<PathBuf> {
        self.downloads
            .iter()
            .cloned()
            .chain([self.dir.clone()])
            .collect()
    }

    /// The whole approval history with its technical data, as one gzip file in Downloads (or the app's config
    /// folder): a header line, then one record per line, oldest first. Returns its absolute path.
    pub async fn approvals_export(&self) -> Result<PathBuf, String> {
        let hidden = self.hidden_account_values();
        let dirs = self.export_dirs();
        let state = self.state.clone();
        let written = self
            .runtime
            .spawn_blocking(move || {
                let exported_at = chrono::Local::now();
                let mut failures = Vec::new();
                for dir in &dirs {
                    match state.approvals.export(dir, &hidden, &exported_at) {
                        Ok(path) => return Ok(path),
                        Err(e) => {
                            log::warn!("approval history export not written: {e}");
                            failures.push(e);
                        }
                    }
                }
                Err(failures.join("; "))
            })
            .await
            .map_err(|e| format!("De export kon niet worden gemaakt: {e}"))?;
        written.map_err(|e| format!("De export kon niet worden bewaard: {e}"))
    }

    /// What the user has to know of how long contents are kept, in his words: that it could not be read what he chose, and before
    /// old contents go for the first time that they will. `None` when there is neither.
    pub fn forgetting_notice(&self) -> Option<String> {
        let keep = self.state.keep();
        let unsure = self.state.unsure_how_long().then(|| unsure_words(keep));
        let empty = self.state.log.is_empty() && self.state.approvals.history(Some(1)).is_empty();
        let begins = self.state.forgetting_starts_at().filter(|_| !empty);
        let begins = begins.map(|at| forgetting_words(at, keep));
        let words: Vec<String> = [unsure, begins].into_iter().flatten().collect();
        (!words.is_empty()).then(|| words.join("\n\n"))
    }

    /// Leegmaken: the history of approvals, on the disk as well. What waits, runs or is `onbekend` stays. How many went.
    pub async fn approvals_clear(&self) -> Result<usize, String> {
        let state = self.state.clone();
        let cleared = self
            .runtime
            .spawn_blocking(move || state.approvals.clear())
            .await
            .map_err(|e| format!("Leegmaken lukte niet: {e}"))?;
        let _ = self.state.events.send(AppEvent::ApprovalsChanged);
        cleared.map_err(|e| {
            format!("De geschiedenis is hier leeg, maar kon niet worden bewaard: {e}. EB MCP probeert het opnieuw; kijk daarna of zij leeg blijft.")
        })
    }

    /// The user looked in e-Boekhouden what became of a change that ended `onbekend`.
    pub fn approval_settle(&self, id: u64) -> Result<(), String> {
        self.state.approvals.settle(id, state::now_ms())?;
        let _ = self.state.events.send(AppEvent::ApprovalsChanged);
        Ok(())
    }

    /// The request log, newest first and without bodies.
    pub fn log_list(&self) -> Vec<reqlog::Entry> {
        self.state.log.list()
    }

    /// One entry with its request and response, already masked.
    pub fn log_get(&self, id: u64) -> Option<reqlog::Entry> {
        self.state.log.get(id)
    }

    /// Leegmaken empties the log on disk too, so it waits off the async threads for a save that may be running.
    pub async fn log_clear(&self) -> Result<(), String> {
        let state = self.state.clone();
        let cleared = self
            .runtime
            .spawn_blocking(move || state.log.clear())
            .await
            .map_err(|e| format!("Leegmaken lukte niet: {e}"))?;
        let _ = self.state.events.send(AppEvent::LogChanged);
        cleared.map_err(|e| {
            format!("De verzoeken zijn hier weg, maar staan nog op deze computer: {e}. EB MCP probeert het vanzelf opnieuw. Zie je ze na een herstart weer, maak ze dan nog eens leeg.")
        })
    }

    /// A debug export of the request log for a bug report: one gzip file in Downloads (or, when that fails, the
    /// app's config folder) with the log, the statistics and the last sign-ins. Returns its absolute path.
    /// Accounts appear by label only.
    pub async fn log_export(&self) -> Result<PathBuf, String> {
        let sessions = self.state.sessions();
        let hidden = self.hidden_account_values();
        let accounts: Vec<logstore::ExportAccount> = self
            .state
            .accounts
            .list()
            .into_iter()
            .map(|account| logstore::ExportAccount {
                signed_in: sessions
                    .iter()
                    .any(|s| s.account_id == account.id && !s.expired),
                label: account.label,
                administration: account.administration,
                store: account.store,
                rights: account.rights,
            })
            .collect();
        // Oldest first, like the entries.
        let mut traces = self.state.signins.traces();
        traces.reverse();
        let dirs = self.export_dirs();
        let state = self.state.clone();
        let written = self
            .runtime
            .spawn_blocking(move || {
                let input = logstore::ExportInput {
                    accounts: &accounts,
                    traces: &traces,
                    hidden: &hidden,
                    exported_at: chrono::Local::now(),
                };
                let mut failures = Vec::new();
                for dir in &dirs {
                    match logstore::export(dir, &state.log, &input) {
                        Ok(path) => return Ok(path),
                        Err(e) => {
                            log::warn!("debug export not written: {e}");
                            failures.push(e);
                        }
                    }
                }
                Err(failures.join("; "))
            })
            .await
            .map_err(|e| format!("De export kon niet worden gemaakt: {e}"))?;
        written.map_err(|e| format!("De export kon niet worden bewaard: {e}"))
    }

    /// An export from `log_export` or `approvals_export`, for the shell to show in Finder. Only those
    /// files: any other path is refused.
    pub fn export_path(&self, path: &str) -> Result<PathBuf, String> {
        let path = PathBuf::from(path);
        if !logstore::is_export(&path) {
            return Err("Dit exportbestand bestaat niet meer.".into());
        }
        Ok(path)
    }

    pub fn stats(&self, since: Option<u64>) -> reqlog::StatsView {
        self.state.log.stats(since)
    }

    /// The full token, only when the user asks to see or copy it.
    pub fn token_reveal(&self) -> String {
        self.server.token()
    }

    /// A new token; linked clients then need their file written again. Returns its last characters.
    pub fn token_renew(&self) -> Result<String, String> {
        let token = secrets::renew_token(self.server.store.as_ref())?;
        *self.server.token.write().unwrap() = token.clone();
        Ok(secrets::token_tail(&token).to_owned())
    }

    /// The bridge Claude Desktop starts, next to the app's own executable. It finds the token file of the
    /// installed app by itself; development builds keep their own file (secrets::token_file) and pass it.
    pub fn bridge(&self) -> connect::Bridge {
        connect::Bridge {
            path: bridge_path(),
            token_file: cfg!(debug_assertions).then(|| secrets::token_file(&self.dir)),
        }
    }

    pub fn clients_status(&self) -> Vec<connect::ClientStatus> {
        let paths = connect::Paths::system();
        let (token, bridge, url) = (self.server.token(), self.bridge(), self.url());
        [
            connect::Client::Claude,
            connect::Client::Cursor,
            connect::Client::ClaudeCode,
            connect::Client::Codex,
        ]
        .into_iter()
        .map(|c| connect::status(&paths, c, &url, &token, &bridge))
        .collect()
    }

    pub fn connect_preview(&self, client: connect::Client) -> Result<connect::Preview, String> {
        connect::preview(
            &connect::Paths::system(),
            client,
            &self.url(),
            &self.server.token(),
            &self.bridge(),
        )
    }

    pub fn connect_link(&self, client: connect::Client) -> Result<(), String> {
        let needs_bridge = matches!(client, connect::Client::Claude | connect::Client::Codex);
        if needs_bridge && !bridge_path().is_file() {
            return Err(
                "De brug (eb-mcp-bridge) ontbreekt naast de app. Installeer EB MCP opnieuw.".into(),
            );
        }
        connect::link(
            &connect::Paths::system(),
            client,
            &self.url(),
            &self.server.token(),
            &self.bridge(),
        )
    }

    pub fn connect_unlink(&self, client: connect::Client) -> Result<(), String> {
        connect::unlink(&connect::Paths::system(), client)
    }

    /// Settings to paste into any other MCP client that speaks HTTP. Contains the token: only on request.
    pub fn other_client_settings(&self) -> String {
        let value = serde_json::json!({ "e-boekhouden": { "url": self.url(), "headers": { "Authorization": format!("Bearer {}", self.server.token()) } } });
        serde_json::to_string_pretty(&value).unwrap_or_default()
    }

    /// Before restarting into an update: refuse new tool calls, wait (at most 30 s) for the running ones, then
    /// sign every session out at e-Boekhouden. `false` puts things back when the user chose to wait.
    pub async fn prepare_update_restart(&self, ready: bool) {
        if !ready {
            self.state.set_updating(false);
            return;
        }
        self.state.set_updating(true);
        for _ in 0..60 {
            if self.state.log.running() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        // Sessions are only in memory, so forgetting them is immediate.
        self.state.sign_out_all("herstart voor een update");
        // The request log and its statistics carry over into the new version.
        save_log(&self.state).await;
    }

    pub fn running_calls(&self) -> usize {
        self.state.log.running()
    }

    /// Quitting: signs every session out at e-Boekhouden and saves the request log. The shell exits after.
    pub async fn shut_down(&self) {
        self.state.sign_out_all("EB MCP afgesloten");
        save_log(&self.state).await;
    }

    /// Any other way out (an updater's relaunch, the system ending the app): the request log and the approval
    /// history are saved once more when they changed since the last save. Blocks.
    pub fn save_at_exit(&self) {
        if let Err(e) = self.state.log.save() {
            log::warn!("request log not saved at exit: {e}");
        }
        if let Err(e) = self.state.approvals.save() {
            log::warn!("approval history not saved at exit: {e}");
        }
    }

    /// Tells every window to read the state again, for a change the service has no event of its own for.
    pub fn poke(&self) {
        let _ = self.state.events.send(AppEvent::SessionsChanged);
    }
}

const CHANGED_MEANWHILE: &str = "Dit voorstel is intussen veranderd; er is niets goedgekeurd. Bekijk wat er nu staat en keur het dan goed.";
const REMARK_TOO_LATE: &str = "Dit voorstel is intussen veranderd; je opmerking is niet verstuurd. Kijk of zij nog klopt en stuur haar dan opnieuw.";
const NOT_WAITING: &str = "Dit voorstel wacht niet meer: het is al beantwoord of vervallen";
const NO_STATEMENT: &str = "Dit voorstel wacht niet meer of heeft geen afschrift.";
const NO_FILE: &str = "Dit voorstel wacht niet meer of heeft geen bestand.";

/// Next to the app's own executable: inside the .app bundle, or target/<profile> in development.
fn bridge_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("eb-mcp-bridge")))
        .unwrap_or_else(|| "eb-mcp-bridge".into())
}

/// How long a tool call waits for the user's approval under these settings (state.rs, tools.rs).
pub fn approval_wait(settings: &Settings) -> Option<Duration> {
    settings
        .wait_for_approval
        .then(|| Duration::from_secs(u64::from(settings.wait_minutes) * 60))
}

/// Saves the request log and the approval history when they changed, compressing them off the async threads.
async fn save_log(app_state: &Arc<AppState>) {
    if app_state.log.dirty() {
        let state = Arc::clone(app_state);
        match tokio::task::spawn_blocking(move || state.log.save()).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => log::warn!("request log not saved: {e}"),
            Err(e) => log::warn!("request log not saved: {e}"),
        }
    }
    save_approvals(app_state).await;
}

/// Saves the approval history when it changed: after every change of the queue or the history, and with the
/// request log.
async fn save_approvals(app_state: &Arc<AppState>) {
    if !app_state.approvals.dirty() {
        return;
    }
    let state = Arc::clone(app_state);
    match tokio::task::spawn_blocking(move || state.approvals.save()).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => log::warn!("approval history not saved: {e}"),
        Err(e) => log::warn!("approval history not saved: {e}"),
    }
}

/// The remark of a proposal that goes back, as one tidy text. It has to say something: without a remark the AI
/// client would not know what to change.
pub(crate) fn returned_remark(remark: &str) -> Result<String, String> {
    const MAX: usize = 2000;
    let remark = remark
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if remark.is_empty() {
        return Err("Schrijf wat er anders moet: zonder opmerking weet de AI-client niet wat hij moet aanpassen".into());
    }
    if remark.chars().count() > MAX {
        return Err(format!("De opmerking is langer dan {MAX} tekens"));
    }
    Ok(remark)
}

/// What the AI client hears of a proposal the user sent back.
pub(crate) fn returned_message(
    place: Place,
    remark: &str,
    statement: Option<&statement::Statement>,
) -> String {
    let mut message = format!(
        "De gebruiker heeft dit voorstel in {} teruggestuurd met een opmerking; er is niets gewijzigd in \
         e-Boekhouden. De opmerking van de gebruiker: {remark:?}. Pas het voorstel daarop aan en doe de aanroep \
         opnieuw; vraag het de gebruiker als de opmerking niet duidelijk is.",
        if place == Place::Gideon {
            "Gideon"
        } else {
            "EB MCP"
        }
    );
    if let Some(statement) = statement {
        message.push_str(&format!(
            " Zo stond het controlescherm toen de gebruiker het terugstuurde, in de parameters van \
             afschrift_inlezen (neem over wat de gebruiker zelf heeft ingesteld): {}",
            statement.as_args()
        ));
    }
    message
}

/// Remembers the highest proposal id that was considered for a notification, so each proposal is announced at
/// most once.
struct Arrivals {
    seen: u64,
}

impl Arrivals {
    /// The waiting proposals that came up since the last look; `last_id` is the highest id given out now.
    fn fresh(&mut self, waiting: &[approvals::Proposal], last_id: u64) -> Vec<approvals::Proposal> {
        let fresh = waiting
            .iter()
            .filter(|p| p.id > self.seen)
            .cloned()
            .collect();
        self.seen = self.seen.max(last_id);
        fresh
    }
}

/// The notification for proposals that came up together: its title and its text, each change with its account.
pub fn notification_text(fresh: &[approvals::Proposal]) -> (String, String) {
    const SHOWN: usize = 3;
    let title = match fresh.len() {
        1 => "EB MCP: 1 wijziging wacht op je akkoord".to_owned(),
        n => format!("EB MCP: {n} wijzigingen wachten op je akkoord"),
    };
    let mut lines: Vec<String> = fresh
        .iter()
        .take(SHOWN)
        .map(|p| format!("{} ({})", p.title, p.account))
        .collect();
    if fresh.len() > SHOWN {
        lines.push(format!("en nog {}", fresh.len() - SHOWN));
    }
    (title, lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal(id: u64, title: impl crate::words::Said) -> approvals::Proposal {
        approvals::Proposal {
            revision: 1,
            stopped: None,
            label: String::new(),
            batch: None,
            expires_at: None,
            id,
            account_id: Uuid::nil(),
            account: "Studio Noord".into(),
            client: "Claude".into(),
            tool: "mutatie_toevoegen".into(),
            title: title.words(),
            lines: Vec::new(),
            danger: false,
            asked_at: 1,
            file: None,
            statement: None,
        }
    }

    struct NoWindow;

    impl crate::signin::SigninView for NoWindow {
        fn step(&self, _: &crate::signin::SigninEvent) {}
    }

    impl Shell for NoWindow {
        fn approvals_arrived(&self, _: &[approvals::Proposal]) {}
    }

    /// The window was open before the command line took the rights away, and longer than a minute, so the app knows of that by now. The
    /// user saves only a new name.
    #[tokio::test]
    async fn a_window_that_was_open_for_long_puts_no_right_back() {
        use crate::accounts::Rights;
        let dir = std::env::temp_dir().join(format!("ebmcp-service-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = Config {
            dir: dir.clone(),
            downloads: None,
            port: 0,
        };
        let runtime = tokio::runtime::Handle::current();
        let service = Service::start(config, Arc::new(NoWindow), runtime).unwrap();
        let opened = AccountInput {
            label: "Studio Noord".into(),
            username: "lisa@studionoord.example".into(),
            store: Store::System,
            op_ref: None,
            op_title: None,
            op_vault: None,
            rights: Rights::ASK,
        };
        let id = service.state.accounts.add(opened.clone()).unwrap().id;
        let command = AccountStore::open(&dir).unwrap();
        command.set_rights(id, |_| Ok(Rights::OFF)).unwrap();
        service.state.every_minute();
        assert_eq!(service.state.accounts.get(id).unwrap().rights, Rights::OFF);
        let mut named = opened.clone();
        named.label = "Studio Zuid".into();
        service.state.signins.end_for_test(signin::SigninEvent {
            account_id: id,
            step: signin::Step::Failed,
            message: None,
        });
        let saved = service
            .account_update(id, opened.clone(), named.clone(), None)
            .unwrap();
        assert_eq!(
            (saved.label.as_str(), saved.rights),
            ("Studio Zuid", Rights::OFF)
        );
        // With the same password a try would fail again. With another user name it is another one.
        let too_soon = || service.state.signins.not_before(id).is_some();
        assert!(too_soon());
        let mut another = named.clone();
        another.username = "piet@studionoord.example".into();
        service.account_update(id, named, another, None).unwrap();
        assert!(!too_soon());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What the banner and Instellingen say, from the start of the app until the user chose: that his choice could not be read, also
    /// after another setting was saved, and that old contents will go only when there are any.
    #[tokio::test]
    async fn says_that_it_does_not_know_how_long_until_that_is_chosen() {
        let dir = std::env::temp_dir().join(format!("ebmcp-service-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), "{\"historyDays\": 36").unwrap();
        let config = Config {
            dir: dir.clone(),
            downloads: None,
            port: 0,
        };
        let runtime = tokio::runtime::Handle::current();
        let service = Service::start(config, Arc::new(NoWindow), runtime).unwrap();
        let said = || service.forgetting_notice().unwrap_or_default();
        assert!(said().contains("kon niet lezen") && !said().contains("Vanaf"));
        assert!(service.startup_notice().unwrap().contains("1 jaar"));
        let args = serde_json::json!({});
        service.state.log.start_mcp("Claude", "status", args, None);
        assert!(said().contains("kon niet lezen") && said().contains("Vanaf"));
        let mut settings = service.settings.get();
        settings.show_in_dock = !settings.show_in_dock;
        service.settings_set(settings.clone()).unwrap();
        assert!(said().contains("kon niet lezen"));
        settings.history_days = 30;
        service.settings_set(settings).unwrap();
        assert!(!service.state.unsure_how_long());
        assert!(!said().contains("kon niet lezen") && said().contains("ouder dan 30 dagen"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// It says which day, what goes and what can be done, and the days that were chosen.
    #[test]
    fn says_beforehand_what_goes() {
        use chrono::TimeZone;
        let noon = chrono::Local
            .with_ymd_and_hms(2026, 12, 31, 12, 0, 0)
            .unwrap();
        let words = forgetting_words(
            noon.timestamp_millis() as u64,
            crate::settings::Keep {
                history_days: 365,
                request_days: 14,
            },
        );
        let unsure = unsure_words(crate::settings::Keep {
            history_days: 365,
            request_days: 90,
        });
        for part in ["kon niet lezen", "1 jaar", "90 dagen", "kortere tijd"] {
            assert!(unsure.contains(part), "{unsure}");
        }
        for part in [
            "Vanaf 31 december ",
            "wijzigingen ouder dan 1 jaar",
            "Verzoeken ouder dan 14 dagen",
            "export",
        ] {
            assert!(words.contains(part), "{words}");
        }
    }

    #[test]
    fn a_remark_that_goes_back_is_tidied_and_has_to_say_something() {
        assert_eq!(
            returned_remark("  De bakker   is privé \n\n  doe die apart ").unwrap(),
            "De bakker is privé\ndoe die apart"
        );
        assert!(
            returned_remark(" \n ")
                .unwrap_err()
                .contains("zonder opmerking")
        );
        assert!(
            returned_remark(&"a".repeat(2001))
                .unwrap_err()
                .contains("2000")
        );
        let plain = returned_message(Place::Window, "Fout bedrag", None);
        assert!(
            plain.contains("\"Fout bedrag\"") && plain.contains("er is niets gewijzigd"),
            "{plain}"
        );
        assert!(!plain.contains("afschrift_inlezen"));
        let mut read =
            statement::Statement::new("k.csv", b"Datum;Omschrijving;Bedrag\n01-02-2026;A;-1,50")
                .unwrap();
        read.ledgers = vec![statement::Ledger {
            id: 1,
            code: "1820".into(),
            name: "Credit card".into(),
        }];
        let with = returned_message(Place::Window, "Fout bedrag", Some(&read));
        assert!(
            with.contains("afschrift_inlezen") && with.contains("\"rekening\":\"1820\""),
            "{with}"
        );
    }

    #[test]
    fn proposals_that_come_up_together_share_one_notification() {
        let mut seen = Arrivals { seen: 4 };
        // 3 was there before EB MCP started looking; 5 was answered before the look.
        let waiting = [
            proposal(3, "Oud"),
            proposal(6, "Eerste"),
            proposal(7, "Tweede"),
        ];
        let fresh = seen.fresh(&waiting, 7);
        assert_eq!(fresh.iter().map(|p| p.id).collect::<Vec<_>>(), vec![6, 7]);
        assert_eq!(
            notification_text(&fresh),
            (
                "EB MCP: 2 wijzigingen wachten op je akkoord".to_owned(),
                "Eerste (Studio Noord)\nTweede (Studio Noord)".to_owned()
            )
        );
        assert!(seen.fresh(&waiting, 7).is_empty(), "announced once");
        let one = seen.fresh(&[proposal(6, "Eerste"), proposal(8, "Derde")], 8);
        assert_eq!(
            notification_text(&one),
            (
                "EB MCP: 1 wijziging wacht op je akkoord".to_owned(),
                "Derde (Studio Noord)".to_owned()
            )
        );
        let many: Vec<_> = (10..15).map(|n| proposal(n, ours!("Nr {}", n))).collect();
        assert_eq!(
            notification_text(&many).1,
            "Nr 10 (Studio Noord)\nNr 11 (Studio Noord)\nNr 12 (Studio Noord)\nen nog 2"
        );
    }

    #[test]
    fn waiting_for_approval_follows_the_settings() {
        let mut settings = Settings::default();
        assert_eq!(approval_wait(&settings), None);
        settings.wait_for_approval = true;
        settings.wait_minutes = 5;
        assert_eq!(approval_wait(&settings), Some(Duration::from_secs(300)));
    }
}
