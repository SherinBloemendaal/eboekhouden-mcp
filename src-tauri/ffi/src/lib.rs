//! EB MCP's core for the native macOS app, as one typed interface through UniFFI.
//!
//! Swift makes one [`EbMcp`]: `live` starts the core's `Service` (the stores, the MCP server, the loops) on a runtime
//! of its own, `demo` serves the invented data of the Vue app's demo entry (`src/demo/fixtures.ts`) and touches
//! nothing on disk or on the network. Both answer the same methods, one per command of the Tauri app that does not
//! need a window. What the app hears without asking (state changes, the steps of a sign-in, proposals that came up)
//! goes to the [`EventListener`] Swift passes in, on a background thread.
//!
//! The commands that only a window does (the panel's height, the glass, the Dock icon, opening a URL or a file,
//! autostart, the updater) are the Swift app's own; for opening a file or an export this interface hands out the
//! path once it has checked that the file may be opened.

uniffi::setup_scaffolding!();

mod demo;
mod scenes;
mod types;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eb_mcp_core::menubar::{self, Smoother};
use eb_mcp_core::service::{self, Service};
use eb_mcp_core::{approvals, links, signin, state};
use uuid::Uuid;

pub use scenes::DemoScene;
pub use types::*;

/// What went wrong, for the app to show.
#[derive(Debug, Clone, PartialEq, uniffi::Error)]
pub enum EbError {
    /// The core's own message, in Dutch, to show as it is.
    Failed { message: String },
    /// The demo has no 1Password, no files and no token: "Dit werkt niet in de demo."
    NotInDemo,
}

impl std::fmt::Display for EbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed { message } => f.write_str(message),
            Self::NotInDemo => f.write_str(demo::NOT_IN_DEMO),
        }
    }
}

impl std::error::Error for EbError {}

impl From<String> for EbError {
    fn from(message: String) -> Self {
        Self::Failed { message }
    }
}

fn account_id(id: &str) -> Result<Uuid, EbError> {
    Uuid::parse_str(id).map_err(|_| EbError::Failed {
        message: "Dit account bestaat niet meer".into(),
    })
}

fn path_text(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

/// Gets the app's events, on a background thread: hop to the main actor before touching the interface.
#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: Event);
}

/// Where the live core keeps its files and where it listens.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LiveConfig {
    /// The app's own folder in Application Support: accounts, settings, the request log, the history, the token.
    pub config_dir: String,
    /// Downloads, where exports go first.
    pub downloads_dir: Option<String>,
    /// The local MCP server's port. A development build takes another than the installed app's 47821.
    pub port: u16,
}

/// The port of the installed app's MCP server.
#[uniffi::export]
pub fn default_port() -> u16 {
    eb_mcp_core::mcp::PORT
}

/// e-Boekhouden's login page, for "Open e-Boekhouden in je browser".
#[uniffi::export]
pub fn login_url() -> String {
    links::LOGIN_URL.to_owned()
}

/// The 1Password CLI's install guide, for the account picker when `op` is missing.
#[uniffi::export]
pub fn op_cli_install_url() -> String {
    links::OP_CLI_INSTALL.to_owned()
}

/// EB MCP's website, its source and a new issue, for the Help menu.
#[uniffi::export]
pub fn website_url() -> String {
    links::WEBSITE.to_owned()
}

#[uniffi::export]
pub fn source_url() -> String {
    links::SOURCE.to_owned()
}

#[uniffi::export]
pub fn issues_url() -> String {
    links::ISSUES.to_owned()
}

/// The core's version, the one the Tauri app has.
#[uniffi::export]
pub fn core_version() -> String {
    eb_mcp_core::reqlog::APP_VERSION.to_owned()
}

/// What the live core tells Swift.
struct Listener(Arc<dyn EventListener>);

impl signin::SigninView for Listener {
    fn step(&self, event: &signin::SigninEvent) {
        self.0.on_event(Event::Signin {
            event: event.clone().into(),
        });
    }

    fn after_prompt(&self) {
        self.0.on_event(Event::SigninAfterPrompt);
    }

    fn ended(&self) {
        self.0.on_event(Event::SigninEnded);
    }
}

impl service::Shell for Listener {
    fn approvals_arrived(&self, fresh: &[approvals::Proposal]) {
        let (title, body) = service::notification_text(fresh);
        self.0.on_event(Event::ApprovalsArrived {
            title,
            body,
            proposals: fresh.iter().cloned().map(Into::into).collect(),
        });
    }
}

struct Live {
    service: Arc<Service>,
    smoother: Mutex<Smoother>,
    /// Last, so it stops after the service is gone.
    runtime: tokio::runtime::Runtime,
}

impl Live {
    fn start(config: LiveConfig, listener: Arc<dyn EventListener>) -> Result<Self, EbError> {
        let _ = log::set_logger(&eb_mcp_core::server::StderrLog);
        log::set_max_level(log::LevelFilter::Info);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("eb-mcp")
            .build()
            .map_err(|e| EbError::Failed {
                message: format!("EB MCP kon niet starten: {e}"),
            })?;
        let LiveConfig {
            config_dir,
            downloads_dir,
            port,
        } = config;
        let service = Service::start(
            service::Config {
                dir: PathBuf::from(config_dir),
                downloads: downloads_dir.map(PathBuf::from),
                port,
            },
            Arc::new(Listener(listener.clone())),
            runtime.handle().clone(),
        )?;
        // The core's state events, as they come. Dropped events may have been about the queue.
        let mut events = service.state.events.subscribe();
        runtime.spawn(async move {
            loop {
                let event = match events.recv().await {
                    Ok(event) => event,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        state::AppEvent::ApprovalsChanged
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };
                listener.on_event(event.into());
            }
        });
        Ok(Self {
            service,
            smoother: Mutex::new(Smoother::default()),
            runtime,
        })
    }

    /// Runs `work` on the core's runtime, which the core's async work needs, and waits for it from any executor.
    async fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, EbError> {
        self.runtime.spawn(work).await.map_err(|e| EbError::Failed {
            message: format!("EB MCP stopte onverwacht: {e}"),
        })
    }
}

enum Backend {
    Live(Live),
    Demo(Box<demo::Demo>),
}

/// EB MCP for Swift: the live core, or the demo.
#[derive(uniffi::Object)]
pub struct EbMcp {
    backend: Backend,
}

#[uniffi::export]
impl EbMcp {
    /// Starts the core: opens the stores in `config.config_dir`, starts the MCP server on `config.port` and the
    /// loops that save, keep sessions alive and gather new proposals. Fails only when accounts.json can be neither
    /// read nor set aside, or the runtime does not start.
    #[uniffi::constructor]
    pub fn live(
        config: LiveConfig,
        listener: Arc<dyn EventListener>,
    ) -> Result<Arc<Self>, EbError> {
        Ok(Arc::new(Self {
            backend: Backend::Live(Live::start(config, listener)?),
        }))
    }

    /// The demo: the invented accounts, proposals, request log and numbers of the Vue app's demo entry. Reads
    /// answer with them; changes do nothing; what needs 1Password, a file or the token is refused.
    #[uniffi::constructor]
    pub fn demo() -> Arc<Self> {
        Arc::new(Self {
            backend: Backend::Demo(Box::new(demo::Demo::new())),
        })
    }

    /// The demo in another state (`DemoScene`), to look at the screens as they are then.
    #[uniffi::constructor]
    pub fn demo_scene(scene: DemoScene) -> Arc<Self> {
        Arc::new(Self {
            backend: Backend::Demo(Box::new(demo::Demo::scene(scene))),
        })
    }

    pub fn is_demo(&self) -> bool {
        matches!(self.backend, Backend::Demo(_))
    }

    pub fn server_info(&self) -> ServerInfo {
        match &self.backend {
            Backend::Live(live) => live.service.server_info().into(),
            Backend::Demo(demo) => demo.server_info.clone(),
        }
    }

    /// Something the user should know from the start of this run (a damaged accounts.json that was kept aside).
    pub fn startup_notice(&self) -> Option<String> {
        match &self.backend {
            Backend::Live(live) => live.service.startup_notice(),
            Backend::Demo(demo) => demo.scene.and_then(DemoScene::startup_notice),
        }
    }

    /// What the menu-bar item shows now. `update_waiting`: the app knows whether an update waits.
    pub fn menubar(&self, update_waiting: bool) -> MenubarLook {
        let (facts, waiting, state) = match &self.backend {
            Backend::Live(live) => {
                let facts = live.service.menubar_facts(update_waiting);
                let state = live.smoother.lock().unwrap().state(&facts, Instant::now());
                (facts, live.service.state.approvals.count(), state)
            }
            Backend::Demo(demo) => {
                let facts = demo.menubar_facts(update_waiting);
                (facts, demo.queue.len(), menubar::State::of(&facts))
            }
        };
        MenubarLook {
            state: state.into(),
            title: menubar::badge(waiting),
            tooltip: menubar::tooltip(state, &facts, waiting),
            recheck_ms: Smoother::pause(state).as_millis() as u64,
        }
    }

    pub fn accounts_list(&self) -> Vec<AccountView> {
        match &self.backend {
            Backend::Live(live) => live
                .service
                .accounts_list()
                .into_iter()
                .map(Into::into)
                .collect(),
            Backend::Demo(demo) => demo.accounts(),
        }
    }

    /// Saves the account and checks it right away by signing in once. With the Keychain as store the password is
    /// needed; it goes straight to the Keychain.
    pub fn account_add(
        &self,
        input: AccountInput,
        password: Option<String>,
    ) -> Result<Account, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.account_add(input.into(), password)?.into()),
            Backend::Demo(demo) => {
                demo.scene.map_or(Ok(()), |scene| scene.save("Opslaan"))?;
                Ok(demo.account("").account)
            }
        }
    }

    /// `before` is what the window had when it opened: only what is another than that is changed. A new password is optional: none or
    /// empty keeps the one in the store.
    pub fn account_update(
        &self,
        id: String,
        before: AccountInput,
        input: AccountInput,
        password: Option<String>,
    ) -> Result<Account, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live
                .service
                .account_update(account_id(&id)?, before.into(), input.into(), password)?
                .into()),
            Backend::Demo(demo) => {
                demo.scene.map_or(Ok(()), |scene| scene.save("Opslaan"))?;
                Ok(demo.account(&id).account)
            }
        }
    }

    pub fn account_remove(&self, id: String) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.account_remove(account_id(&id)?)?),
            Backend::Demo(demo) => demo.scene.map_or(Ok(()), |scene| scene.save("Verwijderen")),
        }
    }

    /// Starts a sign-in; its steps come as `Event::Signin`.
    pub fn sign_in(&self, id: String) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => {
                live.service.sign_in(account_id(&id)?);
                Ok(())
            }
            Backend::Demo(demo) => {
                demo.sign_in(&id);
                Ok(())
            }
        }
    }

    /// Alles inloggen: a sign-in for every account without a session that stands. Returns their ids.
    pub fn sign_in_all(&self) -> Vec<String> {
        match &self.backend {
            Backend::Live(live) => live
                .service
                .sign_in_all()
                .into_iter()
                .map(|id| id.to_string())
                .collect(),
            Backend::Demo(_) => Vec::new(),
        }
    }

    pub fn signin_cancel(&self, id: String) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => {
                live.service.signin_cancel(account_id(&id)?);
                Ok(())
            }
            Backend::Demo(demo) => {
                demo.signin_cancel(&id);
                Ok(())
            }
        }
    }

    /// A two-step code for a sign-in that waits for one.
    pub fn signin_code(&self, id: String, code: String) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.signin_code(account_id(&id)?, code)?),
            Backend::Demo(demo) => demo.signin_code(&id, &code),
        }
    }

    /// Instellingen › Diagnose: the last sign-ins, step by step.
    pub fn signin_traces(&self) -> Vec<SigninTrace> {
        match &self.backend {
            Backend::Live(live) => live
                .service
                .signin_traces()
                .into_iter()
                .map(Into::into)
                .collect(),
            Backend::Demo(demo) => demo.traces(),
        }
    }

    pub fn sign_out(&self, id: String) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => {
                live.service.sign_out(account_id(&id)?);
                Ok(())
            }
            Backend::Demo(demo) => demo.scene.map_or(Ok(()), DemoScene::change),
        }
    }

    pub fn sign_out_all(&self) {
        if let Backend::Live(live) = &self.backend {
            live.service.sign_out_all();
        }
    }

    /// The Login items in 1Password for the account picker; never a password. 1Password asks the user first.
    pub async fn op_items(&self) -> Result<Vec<OpItem>, OpListError> {
        match &self.backend {
            Backend::Live(live) => {
                let service = live.service.clone();
                live.run(async move { service.op_items().await })
                    .await
                    .map_err(|e| OpListError::Other {
                        message: e.to_string(),
                    })?
                    .map(|items| items.into_iter().map(Into::into).collect())
                    .map_err(Into::into)
            }
            Backend::Demo(demo) => demo.scene.map_or_else(
                || {
                    Err(OpListError::Other {
                        message: demo::NOT_IN_DEMO.into(),
                    })
                },
                DemoScene::op_items,
            ),
        }
    }

    pub fn settings_get(&self) -> Settings {
        match &self.backend {
            Backend::Live(live) => live.service.settings_get().into(),
            Backend::Demo(demo) => demo.settings.clone(),
        }
    }

    /// Saves the settings and returns the ones from before, so the app applies only what changed (the
    /// appearance, the Dock icon).
    pub fn settings_set(&self, value: Settings) -> Result<Settings, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.settings_set(value.into())?.into()),
            Backend::Demo(demo) => {
                demo.scene.map_or(Ok(()), |scene| scene.save("Opslaan"))?;
                Ok(demo.settings.clone())
            }
        }
    }

    /// The changes that wait for the user's approval, oldest first.
    pub fn approvals_list(&self) -> Vec<Proposal> {
        match &self.backend {
            Backend::Live(live) => live
                .service
                .approvals_list()
                .into_iter()
                .map(Into::into)
                .collect(),
            Backend::Demo(demo) => demo.queue(),
        }
    }

    /// Goedkeuren or Weigeren. Only an approval lets the change go to e-Boekhouden.
    pub fn approval_decide(&self, id: u64, approve: bool) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.approval_decide(id, approve, None)?),
            Backend::Demo(demo) => demo.scene.map_or(Ok(()), DemoScene::change),
        }
    }

    /// Goedkeuren of the proposal as it was shown in `revision` (`Proposal::revision`).
    pub fn approval_approve(&self, id: u64, revision: u64) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.approval_decide(id, true, Some(revision))?),
            Backend::Demo(demo) => demo.scene.map_or(Ok(()), DemoScene::change),
        }
    }

    /// "Terug naar de AI-client": the proposal goes back with the user's remark; nothing changes.
    pub fn approval_return(&self, id: u64, remark: String) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.approval_return(id, &remark)?),
            Backend::Demo(demo) => demo.scene.map_or(Ok(()), DemoScene::change),
        }
    }

    /// The sheet "Afschrift controleren" of a waiting statement.
    pub fn approval_statement(&self, id: u64) -> Result<StatementView, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.approval_statement(id)?.into()),
            Backend::Demo(demo) => demo.statement(id),
        }
    }

    /// One change on that sheet; the proposal follows.
    pub fn approval_statement_edit(
        &self,
        id: u64,
        edit: StatementEdit,
    ) -> Result<StatementView, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live
                .service
                .approval_statement_edit(id, edit.try_into()?)?
                .into()),
            Backend::Demo(demo) => demo.statement_edit(id, edit.try_into()?),
        }
    }

    /// One answer for exactly these proposals, the ones the user saw.
    pub fn approvals_decide_all(&self, ids: Vec<u64>, approve: bool) -> DecideAll {
        match &self.backend {
            Backend::Live(live) => {
                let shown: Vec<(u64, Option<u64>)> = ids.iter().map(|id| (*id, None)).collect();
                live.service.approvals_decide_all(&shown, approve).into()
            }
            Backend::Demo(_) => DecideAll {
                decided: ids,
                gone: Vec::new(),
            },
        }
    }

    /// Alles goedkeuren: these proposals, each as it was shown in its revision.
    pub fn approvals_approve_all(&self, shown: Vec<ShownProposal>) -> DecideAll {
        match &self.backend {
            Backend::Live(live) => {
                let shown: Vec<(u64, Option<u64>)> =
                    shown.iter().map(|p| (p.id, Some(p.revision))).collect();
                live.service.approvals_decide_all(&shown, true).into()
            }
            Backend::Demo(_) => DecideAll {
                decided: shown.iter().map(|p| p.id).collect(),
                gone: Vec::new(),
            },
        }
    }

    /// What AI clients changed or asked to change, newest first, without the technical data.
    pub fn approvals_history(&self, limit: Option<u32>) -> Vec<ApprovalRecord> {
        let limit = limit.map(|l| l as usize);
        match &self.backend {
            Backend::Live(live) => live
                .service
                .approvals_history(limit)
                .into_iter()
                .map(Into::into)
                .collect(),
            Backend::Demo(demo) => demo.history(limit),
        }
    }

    /// One proposal with its technical data.
    pub fn approval_get(&self, id: u64) -> Result<ApprovalDetail, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.approval_get(id)?.into()),
            Backend::Demo(demo) => demo.detail(id),
        }
    }

    /// The bytes a waiting proposal sends along, for its preview.
    pub fn approval_file(&self, id: u64) -> Result<FilePreview, EbError> {
        match &self.backend {
            Backend::Live(live) => live.service.approval_file(id)?.try_into(),
            Backend::Demo(demo) => demo
                .scene
                .map_or(Err(EbError::NotInDemo), |scene| scene.file(demo, id)),
        }
    }

    /// The file of a waiting proposal on disk, for the app to open in its own app (only a PDF or an image) or,
    /// with `reveal`, to show in Finder.
    pub fn approval_file_path(&self, id: u64, reveal: bool) -> Result<String, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(path_text(live.service.approval_file_path(id, reveal)?)),
            Backend::Demo(demo) => {
                demo.scene
                    .map_or(Err(EbError::NotInDemo), |scene| scene.file(demo, id))?;
                Err(EbError::NotInDemo)
            }
        }
    }

    /// The whole approval history as one gzip file in Downloads. Returns its path.
    pub async fn approvals_export(&self) -> Result<String, EbError> {
        match &self.backend {
            Backend::Live(live) => {
                let service = live.service.clone();
                Ok(path_text(
                    live.run(async move { service.approvals_export().await })
                        .await??,
                ))
            }
            Backend::Demo(demo) => demo.scene.map_or(Err(EbError::NotInDemo), |scene| {
                scene.save("Exporteren")?;
                Ok("~/Downloads/eb-mcp-akkoord-2026-12-26-1432.jsonl.gz".into())
            }),
        }
    }

    /// Leegmaken: the history of approvals, on the disk as well. What waits, runs or has an unknown outcome stays. How many went.
    pub async fn approvals_clear(&self) -> Result<u32, EbError> {
        match &self.backend {
            Backend::Live(live) => {
                let service = live.service.clone();
                let gone = live
                    .run(async move { service.approvals_clear().await })
                    .await??;
                Ok(u32::try_from(gone).unwrap_or(u32::MAX))
            }
            Backend::Demo(demo) => demo
                .scene
                .map_or(Ok(0), |scene| scene.save("Leegmaken").map(|()| 0)),
        }
    }

    /// The user looked in e-Boekhouden what became of a change with an unknown outcome.
    pub fn approval_settle(&self, id: u64) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.approval_settle(id)?),
            Backend::Demo(demo) => demo.scene.map_or(Ok(()), |scene| scene.save("Opslaan")),
        }
    }

    /// What the user has to know before old contents go for the first time; nothing once that began.
    pub fn forgetting_notice(&self) -> Option<String> {
        match &self.backend {
            Backend::Live(live) => live.service.forgetting_notice(),
            Backend::Demo(demo) => Some(demo.forgetting_notice()),
        }
    }

    /// The request log, newest first and without bodies.
    pub fn log_list(&self) -> Vec<LogEntry> {
        match &self.backend {
            Backend::Live(live) => live
                .service
                .log_list()
                .into_iter()
                .map(Into::into)
                .collect(),
            Backend::Demo(demo) => demo.log_list(),
        }
    }

    /// One entry with its request and response, already masked.
    pub fn log_get(&self, id: u64) -> Option<LogEntry> {
        match &self.backend {
            Backend::Live(live) => live.service.log_get(id).map(Into::into),
            Backend::Demo(demo) => demo.log_get(id),
        }
    }

    /// Leegmaken: the log in memory and on disk. The statistics keep counting.
    pub async fn log_clear(&self) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => {
                let service = live.service.clone();
                Ok(live.run(async move { service.log_clear().await }).await??)
            }
            Backend::Demo(demo) => demo.scene.map_or(Ok(()), |scene| scene.save("Leegmaken")),
        }
    }

    /// A debug export of the request log for a bug report, in Downloads. Returns its path.
    pub async fn log_export(&self) -> Result<String, EbError> {
        match &self.backend {
            Backend::Live(live) => {
                let service = live.service.clone();
                Ok(path_text(
                    live.run(async move { service.log_export().await })
                        .await??,
                ))
            }
            Backend::Demo(demo) => demo.scene.map_or(Err(EbError::NotInDemo), |scene| {
                scene.save("Exporteren")?;
                Ok("~/Downloads/eb-mcp-verzoeken-2026-12-26-1432.jsonl.gz".into())
            }),
        }
    }

    /// An export of `log_export` or `approvals_export`, for the app to show in Finder. Any other path is refused.
    pub fn export_path(&self, path: String) -> Result<String, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(path_text(live.service.export_path(&path)?)),
            Backend::Demo(_) => Err(EbError::NotInDemo),
        }
    }

    /// The Dashboard's numbers, counted from `since` (milliseconds since the epoch) when given.
    pub fn stats(&self, since: Option<u64>) -> Stats {
        match &self.backend {
            Backend::Live(live) => live.service.stats(since).into(),
            Backend::Demo(demo) => demo.stats.clone(),
        }
    }

    /// The full MCP token, only when the user asks to see or copy it.
    pub fn token_reveal(&self) -> Result<String, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.token_reveal()),
            Backend::Demo(demo) => demo.scene.map_or(Err(EbError::NotInDemo), DemoScene::token),
        }
    }

    /// A new token; linked clients then need their file written again. Returns its last characters.
    pub fn token_renew(&self) -> Result<String, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.token_renew()?),
            Backend::Demo(demo) => demo.scene.map_or(Err(EbError::NotInDemo), |scene| {
                scene.token().map(|_| "d3m0".into())
            }),
        }
    }

    pub fn clients_status(&self) -> Vec<ClientStatus> {
        match &self.backend {
            Backend::Live(live) => live
                .service
                .clients_status()
                .into_iter()
                .map(Into::into)
                .collect(),
            Backend::Demo(demo) => demo.clients.clone(),
        }
    }

    /// What Koppelen would change, for the confirm sheet.
    pub fn connect_preview(&self, client: McpClient) -> Result<ConnectPreview, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.connect_preview(client.into())?.into()),
            Backend::Demo(demo) => demo
                .scene
                .map_or(Err(EbError::NotInDemo), |scene| scene.preview(client)),
        }
    }

    pub fn connect_link(&self, client: McpClient) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.connect_link(client.into())?),
            Backend::Demo(demo) => demo.scene.map_or(Ok(()), |scene| scene.save("Koppelen")),
        }
    }

    pub fn connect_unlink(&self, client: McpClient) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.connect_unlink(client.into())?),
            Backend::Demo(demo) => demo.scene.map_or(Ok(()), |scene| scene.save("Ontkoppelen")),
        }
    }

    /// Settings to paste into any other MCP client that speaks HTTP. Holds the token: only on request.
    pub fn other_client_settings(&self) -> Result<String, EbError> {
        match &self.backend {
            Backend::Live(live) => Ok(live.service.other_client_settings()),
            Backend::Demo(demo) => demo
                .scene
                .map_or(Err(EbError::NotInDemo), |scene| scene.token()),
        }
    }

    /// Before restarting into an update: refuse new calls, wait for the running ones, sign everything out.
    /// `false` puts things back when the user chose to wait.
    pub async fn prepare_update_restart(&self, ready: bool) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => {
                let service = live.service.clone();
                live.run(async move { service.prepare_update_restart(ready).await })
                    .await
            }
            Backend::Demo(_) => Ok(()),
        }
    }

    pub fn running_calls(&self) -> u64 {
        match &self.backend {
            Backend::Live(live) => live.service.running_calls() as u64,
            Backend::Demo(_) => demo::RUNNING_CALLS,
        }
    }

    /// Before quitting: signs every session out and saves the request log. The app terminates after.
    pub async fn shut_down(&self) -> Result<(), EbError> {
        match &self.backend {
            Backend::Live(live) => {
                let service = live.service.clone();
                live.run(async move { service.shut_down().await }).await
            }
            Backend::Demo(_) => Ok(()),
        }
    }

    /// When the app ends any other way: saves the request log and the history once more. Blocks.
    pub fn save_at_exit(&self) {
        if let Backend::Live(live) = &self.backend {
            live.service.save_at_exit();
        }
    }

    /// Makes every view read the state again (`Event::SessionsChanged`), for a change the core has no event of
    /// its own for, such as an update that came to wait.
    pub fn poke(&self) {
        if let Backend::Live(live) = &self.backend {
            live.service.poke();
        }
    }
}
