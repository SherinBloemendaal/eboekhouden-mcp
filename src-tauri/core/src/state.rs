//! What the app knows while it runs. Sessions live only here, in memory: per
//! signed-in account the cookies e-Boekhouden's `auth/login` gave, the
//! `auth-token` among them (signin.rs, SessionJar).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::accounts::AccountStore;
use crate::ebapi::{ApiCall, EbClient};
use crate::reqlog::RequestLog;
use crate::settings::Keep;

/// Holds the cookies of each session, by key, and forgets them at sign-out. The app keeps them in memory
/// (signin.rs, SessionJar); tests use a fake. Signing out only forgets: e-Boekhouden's API has no sign-out.
/// What a keep-alive check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepAlive {
    /// e-Boekhouden still knows the session.
    Alive,
    /// e-Boekhouden no longer knows it: the session is marked expired.
    Expired,
    /// No answer or a server error: nothing learned, nothing changed.
    Unknown,
    /// There was no session to check.
    NoSession,
}

pub trait CookieJar: Send + Sync {
    fn cookies(&self, key: &str) -> Result<Vec<(String, String)>, String>;
    fn put(&self, key: &str, cookies: Vec<(String, String)>);
    fn sign_out(&self, key: &str);
}

#[derive(Clone, Debug)]
pub struct Session {
    pub account_id: Uuid,
    /// Whose sign-in it is (`proposals::identity`): the details of the account can be another's since.
    pub who: String,
    pub label: String,
    pub administration: Option<String>,
    /// Where the session's cookies are in the CookieJar.
    pub key: String,
    pub started_at: u64,
    /// For how long it was not used: this one does not go on while the computer sleeps, as no call does then.
    pub last_used: Instant,
    /// When that was, by the clock of the day.
    pub used_at: u64,
    pub expired: bool,
}

/// What becomes here of a session that nobody uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stays {
    /// Blijf ingelogd: it is kept alive.
    Kept,
    /// It is signed out after this long without use.
    Idle(Duration),
}

/// How often Blijf ingelogd asks e-Boekhouden whether each session still stands. How long e-Boekhouden keeps
/// an unused session is not published; five minutes is well inside the half hour its sessions were seen to
/// last, and costs one small request per account.
const KEEP_ALIVE_EVERY: Duration = Duration::from_secs(5 * 60);

/// How long a sign-in holds. e-Boekhouden can end it sooner, and does not say when: that shows only once it has (`SignedIn::Expired`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holds {
    /// Until when it is not signed out here, also when nobody uses it. Each use moves it. `None` when it is kept, or not known yet.
    pub until: Option<u64>,
    /// It is not signed out here at all, and kept alive.
    pub kept: bool,
    /// When it was last used, or began when it was not yet: any call to e-Boekhouden in it, but not the check that keeps it alive.
    pub used_at: u64,
}

/// A session as the UI and the `status` tool see it.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub account_id: Uuid,
    pub label: String,
    pub administration: Option<String>,
    pub started_at: u64,
    /// When an AI client last used the session, or when it was signed in: EB MCP forgets it a set time
    /// after this (Instellingen), which is what the Accounts page counts down to.
    pub last_used_at: u64,
    pub expired: bool,
}

/// How it stands with the sign-in of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignedIn {
    Yes,
    /// It is being tried right now.
    Busy,
    /// e-Boekhouden ended the session.
    Expired,
    /// The last try failed, with what was said of it.
    Failed(String),
    No,
}

/// Why no sign-in was started for the owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotStarted {
    /// One runs, or EB MCP is being updated.
    Busy,
    /// The last one failed a moment ago: not before this moment, or e-Boekhouden may close the account.
    TooSoon(u64),
    /// Nothing here can start one.
    Nothing,
}

/// Things the UI should hear about.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AppEvent {
    SessionsChanged,
    LogChanged,
    SessionExpired {
        account_id: Uuid,
        label: String,
    },
    /// A change waits for the user's approval, or one was answered or withdrawn.
    ApprovalsChanged,
}

/// The cookies of a live session and the account's label.
struct SessionCookies {
    cookies: Vec<(String, String)>,
    label: String,
    key: String,
}

pub struct AppState {
    pub accounts: AccountStore,
    pub client: EbClient,
    pub log: Arc<RequestLog>,
    /// Changes AI clients asked for that wait for the user's word (approvals.rs).
    pub approvals: crate::approvals::Approvals,
    jar: Arc<dyn CookieJar>,
    sessions: RwLock<HashMap<Uuid, Session>>,
    pub events: broadcast::Sender<AppEvent>,
    /// Set while EB MCP gets ready to restart into an update: new tool calls are refused.
    updating: AtomicBool,
    /// The sign-ins that run and how the last one of each account ended (signin.rs).
    pub signins: Arc<crate::signin::Signins>,
    /// The data folder, once the yeses are open.
    data: OnceLock<std::path::PathBuf>,
    /// The yeses of the owner in his own app, and the stop (`open_yeses`). Not there in the app with windows.
    yeses: OnceLock<Arc<crate::yes::Yeses>>,
    /// What came of those yeses.
    tries: OnceLock<Arc<crate::owner::tries::Tries>>,
    /// What was booked before for the relation of a proposal, for the owner in his own app.
    pub pasts: crate::owner::past::Pasts,
    /// Which lines of a bank statement were read in before.
    pub imported: crate::imported::Imported,
    /// The last look for the lines of an import of which nobody knows what became (`owner/imports.rs`).
    pub found: Mutex<HashMap<u64, crate::owner::imports::Found>>,
    /// The ledgers of each account as they were read last, for their names alone.
    books: Mutex<HashMap<Uuid, Arc<crate::write::Books>>>,
    /// Starts a sign-in the way the app's own button does. Set once the service runs.
    sign_in: OnceLock<Box<dyn Fn(Uuid) + Send + Sync>>,
    /// How long a tool call waits for the user's approval, in seconds; 0 when it answers at once with status
    /// wacht (Instellingen, Wacht op akkoord in de aanroep). Set from the settings.
    approval_wait_secs: AtomicU64,
    /// How long contents are kept (Instellingen, Bewaren; on a server its settings).
    keep: std::sync::Mutex<Keep>,
    unsure_how_long: AtomicBool,
    /// Whether the time can be believed by which they go.
    clock: crate::clock::Clock,
    /// Akkoord in de chat (`eb-mcp-server`): there is no window to approve in, so the AI client approves a
    /// waiting change with `akkoord_geven`, and only after the user said yes in the chat. Off in the app.
    chat_approval: AtomicBool,
    /// What the app on the phone last said of a booking (`phone_draws`). In memory alone: it says it again with each yes.
    phone_draws_bookings: AtomicBool,
    /// What stands before the names of the tools where an app sees them, when something in between renames them.
    tool_prefix: OnceLock<String>,
    /// `eb-mcp-server`: there is no window, so nobody can approve there. A change that needs approval is then
    /// refused, unless it is one the chat may approve (`chat_approval`, adding and changing only) or one the
    /// AI client asks the user about itself (`client_approval`).
    headless: AtomicBool,
    /// Akkoord via de client (`eb-mcp-server`): which changes the AI client asks the user about, as a
    /// `ClientApproval`.
    client_approval: std::sync::atomic::AtomicU8,
    /// How long after its look a change may still leave (`again::FRESH`), in milliseconds.
    fresh: AtomicU64,
    /// What happens in a test at the moment the turn of a change has come.
    #[cfg(test)]
    pub at_turn: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    #[cfg(test)]
    pub look_wait: Mutex<Option<Duration>>,
    /// How long a yes to a question counts, as if the machine slept while it was open.
    #[cfg(test)]
    pub answer_wait: Mutex<Option<Duration>>,
    /// And right after its first request came back, or was held back.
    #[cfg(test)]
    pub after_turn: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// When EB MCP last signed an account in again by itself after its session expired (`revive`).
    revived: Mutex<HashMap<Uuid, Instant>>,
    /// What becomes of a session that nobody uses. `None` until the program said so.
    stays: Mutex<Option<Stays>>,
}

/// Akkoord via de client: which changes that need approval a server lets the AI client put to the user, as a
/// question the client shows itself (MCP elicitation). The answer is the client's, so a server that turns
/// this on stands behind something that judges it, such as a gateway that asks for a code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ClientApproval {
    /// None: a change that needs approval is refused, or goes through the chat.
    #[default]
    Off = 0,
    /// Adding and changing.
    Changes = 1,
    /// Deleting, sending and far-reaching changes too.
    All = 2,
}

impl ClientApproval {
    fn of(value: u8) -> Self {
        match value {
            1 => Self::Changes,
            2 => Self::All,
            _ => Self::Off,
        }
    }

    /// Whether a change of this kind is covered.
    pub fn covers(self, danger: bool) -> bool {
        match self {
            Self::Off => false,
            Self::Changes => !danger,
            Self::All => true,
        }
    }
}

/// EB MCP signs an account in again by itself at most once in this time: a sign-in that keeps failing can get the
/// account blocked at e-Boekhouden, so a second failure is the user's to look at.
const REVIVE_EVERY: Duration = Duration::from_secs(10 * 60);

/// How long a call waits for that sign-in. A sign-in takes a few seconds; the rest is 1Password or Touch ID
/// waiting for the user, and then the call answers that the account is not signed in, as before.
const REVIVE_WAIT: Duration = Duration::from_secs(40);

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Of a change that always asks (`Run::always_asks`), where only a word in the chat could approve it.
pub const ASKS_THE_USER_HIMSELF: &str = "Deze wijziging bepaalt wat klanten later vanzelf gemaild krijgen, en vraagt daarom altijd het akkoord van de gebruiker zelf. Dat kan op deze server alleen in een vraag die je AI-client toont, en dat kan hier niet; een ja in de chat telt hiervoor niet. Er is niets gewijzigd. Probeer het niet opnieuw; de gebruiker doet dit in e-Boekhouden zelf, met de EB MCP-app, of in een client die vragen van een MCP-server toont.";

impl AppState {
    pub fn new(accounts: AccountStore, client: EbClient, jar: Arc<dyn CookieJar>) -> Self {
        let (events, _) = broadcast::channel(64);
        let log = Arc::new(RequestLog::default());
        Self {
            accounts,
            client,
            log: log.clone(),
            approvals: crate::approvals::Approvals::with_log(log),
            jar,
            sessions: RwLock::new(HashMap::new()),
            events,
            updating: AtomicBool::new(false),
            signins: Arc::default(),
            sign_in: OnceLock::new(),
            approval_wait_secs: AtomicU64::new(0),
            keep: Default::default(),
            unsure_how_long: AtomicBool::new(false),
            clock: Default::default(),
            chat_approval: AtomicBool::new(false),
            phone_draws_bookings: AtomicBool::new(false),
            tool_prefix: OnceLock::new(),
            headless: AtomicBool::new(false),
            client_approval: std::sync::atomic::AtomicU8::new(ClientApproval::Off as u8),
            fresh: AtomicU64::new(crate::again::FRESH.as_millis() as u64),
            #[cfg(test)]
            at_turn: Mutex::default(),
            #[cfg(test)]
            look_wait: Mutex::default(),
            #[cfg(test)]
            answer_wait: Mutex::default(),
            #[cfg(test)]
            after_turn: Mutex::default(),
            data: OnceLock::new(),
            yeses: OnceLock::new(),
            tries: OnceLock::new(),
            pasts: Default::default(),
            imported: Default::default(),
            found: Mutex::default(),
            books: Mutex::default(),
            revived: Mutex::default(),
            stays: Mutex::default(),
        }
    }

    /// Says what becomes of a session that nobody uses, for who asks (`holds`). What does it is `look_after_sessions`.
    pub fn set_stays(&self, stays: Stays) {
        *self.stays.lock().unwrap_or_else(|e| e.into_inner()) = Some(stays);
    }

    /// How long the sign-in of this account holds, as far as that is known. `None`: it is not signed in.
    pub fn holds(&self, account_id: Uuid) -> Option<Holds> {
        let (unused, used_at) = {
            let sessions = self.sessions.read().unwrap();
            let session = sessions.get(&account_id).filter(|s| !s.expired)?;
            (session.last_used.elapsed(), session.used_at)
        };
        let stays = *self.stays.lock().unwrap_or_else(|e| e.into_inner());
        let until = match stays {
            // To the minute before it, for it is not over sooner. It is looked at once a minute, so it goes in the two minutes after this.
            Some(Stays::Idle(idle)) => {
                let left = idle.saturating_sub(unused).as_millis() as u64;
                Some((now_ms() + left) / 60_000 * 60_000)
            }
            Some(Stays::Kept) | None => None,
        };
        Some(Holds {
            until,
            kept: stays == Some(Stays::Kept),
            used_at,
        })
    }

    /// Once a minute, by every program that signs in: keeps the sessions alive, or signs out the ones nobody used. `asked`: when they were
    /// kept alive last, by this very function.
    pub async fn look_after_sessions(&self, stays: Stays, asked: &mut Option<Instant>) {
        self.set_stays(stays);
        match stays {
            // Right after it is turned on, then every KEEP_ALIVE_EVERY.
            Stays::Kept if asked.is_none_or(|at| at.elapsed() >= KEEP_ALIVE_EVERY) => {
                *asked = Some(Instant::now());
                self.keep_alive_all().await;
            }
            Stays::Kept => {}
            Stays::Idle(idle) => {
                *asked = None;
                self.sign_out_idle(idle);
            }
        }
    }

    /// Whether a waiting change is approved through the chat (`akkoord_geven`) instead of in a window.
    pub fn chat_approval(&self) -> bool {
        self.chat_approval.load(Ordering::Relaxed)
    }

    /// Turns approval through the chat on; set once at the start, before the server takes calls.
    pub fn set_chat_approval(&self, on: bool) {
        self.chat_approval.store(on, Ordering::Relaxed);
    }

    pub fn tool_prefix(&self) -> &str {
        self.tool_prefix.get().map_or("", String::as_str)
    }

    /// Set once at the start (`EB_MCP_TOOL_PREFIX`).
    pub fn set_tool_prefix(&self, prefix: String) {
        let _ = self.tool_prefix.set(prefix);
    }

    /// Whether EB MCP runs without a window (`eb-mcp-server`).
    pub fn headless(&self) -> bool {
        self.headless.load(Ordering::Relaxed)
    }

    /// From here on a stop holds for everything that leaves, and yeses of the owner are kept. Once, before anything is taken up. Without
    /// a `checker` such a yes is taken only for what has a switch of its own that is on (`owner::switch`), and then the other ways to a yes stay.
    pub fn open_yeses(&self, data: &std::path::Path, checker: Option<crate::yes::Checker>) {
        use crate::owner::switch::{BOOKINGS, COMPANIES, RIGHTS, always};
        let apart = vec![
            BOOKINGS.apart(data),
            COMPANIES.apart(data),
            RIGHTS.apart(data),
            always(),
        ];
        self.open_yeses_for(data, checker, apart, crate::yes::LIFE);
    }

    /// The same with statements that are good for this long.
    pub(crate) fn open_yeses_for(
        &self,
        data: &std::path::Path,
        checker: Option<crate::yes::Checker>,
        apart: Vec<crate::yes::Apart>,
        life: Duration,
    ) {
        self.data.get_or_init(|| data.to_path_buf());
        let yeses = crate::yes::Yeses::new(data.to_path_buf(), checker, life).with_apart(apart);
        let yeses = self.yeses.get_or_init(|| Arc::new(yeses)).clone();
        self.approvals.stop_by(move || yeses.mark());
        self.tries
            .get_or_init(|| Arc::new(crate::owner::tries::Tries::open(data, &self.approvals)));
    }

    pub fn tries(&self) -> Option<&Arc<crate::owner::tries::Tries>> {
        self.tries.get()
    }

    pub fn keep_books(&self, account: Uuid, books: &crate::write::Books) {
        let mut all = self.books.lock().unwrap_or_else(|e| e.into_inner());
        all.insert(account, Arc::new(books.clone()));
    }

    /// Nothing of the books of a company stays that was removed.
    fn forget_removed(&self) {
        let mut all = self.books.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|id, _| self.accounts.get(*id).is_some());
    }

    /// The ledgers as some call read them last. Nothing is built with these: what a change is made of is read for it.
    pub fn books_of(&self, account: Uuid) -> Option<Arc<crate::write::Books>> {
        let all = self.books.lock().unwrap_or_else(|e| e.into_inner());
        all.get(&account).cloned()
    }

    pub fn data(&self) -> Option<&std::path::Path> {
        self.data.get().map(std::path::PathBuf::as_path)
    }

    pub fn yeses(&self) -> Option<&Arc<crate::yes::Yeses>> {
        self.yeses.get()
    }

    /// The mark of the last stop, `None` while there is one.
    pub fn stop_mark(&self) -> Option<String> {
        self.yeses
            .get()
            .map_or(Some(String::new()), |yeses| yeses.mark())
    }

    /// Goes on with what was kept in the data folder, once the approvals are open: what the account list does not allow any
    /// more ends, and the request log hears which of its calls still wait. The one way a program starts, with windows or
    /// without. After the settings that say how a change is asked: they count for what waits.
    pub fn take_up(&self, data: &std::path::Path) {
        self.clock.open(data);
        // Only a server takes companies away so, and the app does not know its store of passwords.
        if self.headless() {
            crate::owner::away::finish(data, &self.accounts);
        }
        // From here on it can be said when old contents begin to go.
        self.clock.see(now_ms());
        self.approvals.check_accounts(
            &self.accounts,
            self.headless(),
            &|danger| self.headless() && self.client_approval().covers(danger),
            now_ms(),
        );
        self.log.open_with(
            crate::logstore::log_file(data),
            &self.approvals.waiting_log_ids(),
        );
    }

    /// What has to be done every minute as long as the program runs, for what waits and for its files.
    pub fn every_minute(&self) {
        if let Err(why) = self.read_accounts_again() {
            log::warn!("the list of accounts could not be read again: {why}");
        }
        if let Some(yeses) = self.yeses() {
            yeses.write_the_stop();
        }
        self.minute_at(now_ms());
    }

    /// As if the program ran that long since its last minute.
    #[cfg(test)]
    pub(crate) fn runs_on(&self, ms: u64) {
        self.clock.ran.fetch_add(ms, Ordering::SeqCst);
    }

    /// The time in seconds since 1970, when it can be believed for throwing something away.
    pub(crate) fn believed_s(&self) -> Option<u64> {
        self.clock.see(now_ms()).map(|now| now / 1000)
    }

    /// As after the week in which the clock proved itself.
    #[cfg(test)]
    pub(crate) fn believe_the_clock(&self) {
        self.clock.believe(now_ms());
    }

    pub(crate) fn minute_at(&self, now: u64) {
        let mut changed = self.approvals.tidy(now) > 0;
        // Contents go for good, so only by a time that can be believed.
        if let Some(now) = self.clock.see(now) {
            let keep = self.keep();
            self.approvals.forget_contents(now, keep.history_days);
            if self.log.forget(now, keep.request_days) > 0 {
                let _ = self.events.send(AppEvent::LogChanged);
            }
        }
        // Also what could not be written before: the programs save on this event.
        changed |= self.approvals.dirty();
        if changed {
            let _ = self.events.send(AppEvent::ApprovalsChanged);
        }
    }

    /// How long the contents of the history and the request log are kept.
    pub fn keep(&self) -> Keep {
        *self.keep.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether those are the longest there are, since it could not be read what was chosen.
    pub fn unsure_how_long(&self) -> bool {
        self.unsure_how_long.load(Ordering::Relaxed)
    }

    pub fn set_unsure_how_long(&self, unsure: bool) {
        self.unsure_how_long.store(unsure, Ordering::Relaxed);
    }

    pub fn set_keep(&self, keep: Keep) {
        *self.keep.lock().unwrap_or_else(|e| e.into_inner()) = keep;
    }

    /// From when on old contents go for the first time, when that did not begin yet.
    pub fn forgetting_starts_at(&self) -> Option<u64> {
        self.clock.starts_at()
    }

    /// Says EB MCP runs without a window; set once at the start, before the server takes calls.
    pub fn set_headless(&self) {
        self.headless.store(true, Ordering::Relaxed);
    }

    /// Which changes the AI client asks the user about itself, on a server.
    pub fn client_approval(&self) -> ClientApproval {
        ClientApproval::of(self.client_approval.load(Ordering::Relaxed))
    }

    /// Sets which changes the AI client asks the user about; set once at the start.
    pub fn set_client_approval(&self, which: ClientApproval) {
        self.client_approval.store(which as u8, Ordering::Relaxed);
    }

    /// Whether a change of this kind (`danger`: deleting, sending, far-reaching) is put to the user by the AI
    /// client that asked for it: on a server, when Akkoord via de client covers the kind and the client said
    /// it can show a question (`can_ask`).
    pub fn asks_client(&self, danger: bool, can_ask: bool) -> bool {
        self.headless() && can_ask && self.client_approval().covers(danger)
    }

    /// Whether the owner approves in Gideon, and nobody anywhere else (`serve --owner-approval`).
    pub fn asks_owner(&self) -> bool {
        self.yeses().is_some_and(|yeses| yeses.alone())
    }

    /// What the app on the phone said that it draws, with a `prepare` of `forms`. It names all it has, and one that prepares a booking and cannot draw it says so
    /// by leaving it out.
    pub(crate) fn phone_draws(&self, forms: &[crate::yes::Form], draws: &crate::yes::Draws) {
        const BOOKING: crate::yes::Form = crate::owner::booking::BOOKING;
        let draws = crate::yes::Form::newest(&[BOOKING], draws).is_ok();
        if draws || forms.contains(&BOOKING) {
            self.phone_draws_bookings.store(draws, Ordering::SeqCst);
        }
    }

    /// As after a start of the program.
    #[cfg(test)]
    pub(crate) fn forgets_the_phone(&self) {
        self.phone_draws_bookings.store(false, Ordering::SeqCst);
    }

    /// Whether what is too long for a question can wait for a yes in Gideon: one is taken there, and the app on the phone said since this program started that it
    /// draws a booking. Without that it would wait a week for a yes that nobody can give.
    pub fn draws_in_gideon(&self) -> bool {
        self.phone_draws_bookings.load(Ordering::SeqCst) && self.also_in_gideon()
    }

    /// Whether he can approve in Gideon at this moment, beside the other ways (`eb-mcp-server yes on`). Not while there is a stop, nor without the socket, for
    /// then Gideon sees nothing of it. It looks at the disk.
    pub fn also_in_gideon(&self) -> bool {
        let sees = |data| matches!(crate::owner::door::door(data), Ok(Some(_)));
        if !self.data().is_some_and(sees) {
            return false;
        }
        self.yeses()
            .is_some_and(|yeses| !yeses.alone() && yeses.on() && !yeses.stopped().holds())
    }

    /// Where the user approves what waits.
    pub fn where_he_approves(&self) -> &'static str {
        match self.asks_owner() {
            true => "Gideon",
            false => "EB MCP",
        }
    }

    /// Why nobody can approve a change of this kind here, when that is so: on a server there is no window.
    /// The AI client can put the change to the user itself when Akkoord via de client covers it and the
    /// client can show a question (`can_ask`). Else the chat approves adding and changing only (`danger`:
    /// deleting, sending, far-reaching), and only when Akkoord in de chat is on. A yes in the chat is words
    /// the AI client passes on, which a server cannot check; that is too little for a change that cannot be
    /// taken back.
    pub fn cannot_approve(&self, danger: bool, can_ask: bool) -> Option<&'static str> {
        if !self.headless() || self.asks_owner() || self.asks_client(danger, can_ask) {
            return None;
        }
        // Covered, but this client shows no questions: say that, when the chat cannot approve it either.
        if self.client_approval().covers(danger) && (danger || !self.chat_approval()) {
            return Some(
                "Deze wijziging vraagt akkoord, en op deze server geeft de gebruiker dat in een vraag die je AI-client toont. Deze client kan zo'n vraag niet tonen. Er is niets gewijzigd. Probeer het niet opnieuw; de gebruiker doet dit in e-Boekhouden zelf, met de EB MCP-app, of in een client die vragen van een MCP-server toont.",
            );
        }
        if !self.chat_approval() {
            return Some(
                "Deze wijziging vraagt akkoord en op deze server kan niemand akkoord geven: er is geen venster en akkoord in de chat staat uit. Er is niets gewijzigd. Probeer het niet opnieuw; de gebruiker doet dit in e-Boekhouden zelf of met de EB MCP-app.",
            );
        }
        danger.then_some(
            "Verwijderen, versturen en ingrijpende wijzigingen vragen akkoord in een venster van EB MCP, en dat heeft deze server niet: akkoord in de chat geldt alleen voor boeken en wijzigen. Er is niets gewijzigd. Probeer het niet opnieuw; de gebruiker doet dit in e-Boekhouden zelf of met de EB MCP-app.",
        )
    }

    /// Why a change that always asks (`Run::always_asks`) cannot be approved here, when only a word in the chat could: that is the agent's own, and what
    /// it lets through goes to customers later with nobody asked.
    pub fn only_chat_approves(&self, danger: bool, can_ask: bool) -> Option<&'static str> {
        let user = !self.headless() || self.asks_owner() || self.asks_client(danger, can_ask);
        (!user).then_some(ASKS_THE_USER_HIMSELF)
    }

    /// How long after the look at it a change may still leave for e-Boekhouden.
    pub fn fresh(&self) -> Duration {
        Duration::from_millis(self.fresh.load(Ordering::Relaxed))
    }

    /// How long the owner waits for a look (`owner::api::LOOK`).
    pub fn look_wait(&self) -> Duration {
        #[cfg(test)]
        if let Some(wait) = *self.look_wait.lock().unwrap() {
            return wait;
        }
        crate::owner::api::LOOK
    }

    #[cfg(test)]
    pub fn set_fresh(&self, fresh: Duration) {
        self.fresh
            .store(fresh.as_millis() as u64, Ordering::Relaxed);
    }

    /// How long a tool call waits for the user's approval; `None`: it does not wait.
    pub fn approval_wait(&self) -> Option<Duration> {
        match self.approval_wait_secs.load(Ordering::Relaxed) {
            0 => None,
            secs => Some(Duration::from_secs(secs)),
        }
    }

    /// Sets how long a tool call waits for the user's approval; `None` or zero: not at all.
    pub fn set_approval_wait(&self, wait: Option<Duration>) {
        self.approval_wait_secs
            .store(wait.map_or(0, |w| w.as_secs()), Ordering::Relaxed);
    }

    /// How a sign-in is started from outside the app's own windows (the `inloggen` tool). Set once.
    pub fn on_sign_in(&self, start: impl Fn(Uuid) + Send + Sync + 'static) {
        let _ = self.sign_in.set(Box::new(start));
    }

    /// How it stands with the sign-in of this account, and since when (`Signins::since`).
    pub fn signed_in(&self, account_id: Uuid) -> SignedIn {
        use crate::signin::Step;
        let (running, last) = self.signins.state_of(account_id);
        if running {
            return SignedIn::Busy;
        }
        let expired = match self.sessions.read().unwrap().get(&account_id) {
            Some(session) if !session.expired => return SignedIn::Yes,
            session => session.is_some(),
        };
        match last {
            // Also after a session that expired: the end of one that worked would be the last then.
            Some(end) if matches!(end.step, Step::Failed | Step::Unknown) => {
                SignedIn::Failed(end.message.unwrap_or_default())
            }
            _ if expired => SignedIn::Expired,
            _ => SignedIn::No,
        }
    }

    /// One try to sign in, for the owner. Never a second one beside it. It counts for the one EB MCP makes by itself as well (`revive`),
    /// so nothing tries again on its own right after it.
    pub fn sign_in_for_owner(&self, account_id: Uuid) -> Result<(), NotStarted> {
        if self.is_updating() || self.signins.state_of(account_id).0 {
            return Err(NotStarted::Busy);
        }
        self.start_sign_in(account_id)?;
        self.revived
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(account_id, Instant::now());
        Ok(())
    }

    /// Signs out for the owner, and stops a sign-in that runs: what that would still make is not taken in.
    pub fn sign_out_for_owner(&self, account_id: Uuid) {
        self.signins.cancel(account_id);
        self.sign_out(account_id, "uitgelogd in Gideon");
    }

    /// What was read in before on the account of this statement, for the lines it has. `went`: whether the import of a proposal did.
    pub fn read_before(
        &self,
        account: Uuid,
        statement: &crate::statement::Statement,
        went: crate::approvals::Went<'_>,
    ) -> Result<Arc<crate::statement::ReadBefore>, String> {
        let ledger = statement.account().map_or(0, |one| one.id);
        let known = self
            .imported
            .known((account, ledger), &statement.sha256, |one| {
                went(one.proposal, one.asked_at)
            });
        known.inspect_err(|why| log::error!("what was read in before cannot be read: {why}"))
    }

    /// Where what was read in is written down, and what waits says of it. Once, when the proposals are open.
    pub fn open_imported(&self, data: &std::path::Path) {
        self.imported.open_in(data);
        for proposal in self.approvals.list() {
            if proposal.statement.is_some() {
                // One that cannot be looked up says so at every call that is about it, and nothing of it goes.
                let _ = self.know_again(proposal.id);
            }
        }
    }

    /// The same for a statement that waits, which says it from then on.
    pub fn know_again(&self, id: u64) -> Result<(), String> {
        let known = |account, statement: &_, went: crate::approvals::Went<'_>| {
            self.read_before(account, statement, went)
        };
        self.approvals.know_again(id, known)
    }

    /// Changes the list of accounts, and ends what the list does not allow any more, whoever changed it: this program or another one that
    /// has the same file. The one way for whatever changes it here.
    pub fn change_accounts<T>(&self, change: impl FnOnce(&AccountStore) -> T) -> T {
        let done = change(&self.accounts);
        self.end_what_is_not_allowed();
        self.forget_removed();
        done
    }

    /// Takes over what another program wrote in the list. Every minute, and before something that has to be of this moment.
    pub fn read_accounts_again(&self) -> Result<(), String> {
        if self.accounts.read_again()? {
            log::info!("the list of accounts was changed by another program");
            let _ = self.events.send(AppEvent::SessionsChanged);
        }
        // Whether it was something else here says little: whatever changes the list in this program reads it too.
        self.end_what_is_not_allowed();
        self.forget_removed();
        Ok(())
    }

    /// What waits of a kind that is off now is refused, and so is all of an account that is gone; other sign-in details let it lapse.
    /// After the list, since `approve` in tools.rs reads that again once its proposal is up, so none slips through in between.
    fn end_what_is_not_allowed(&self) {
        // How what waits is asked is settled when the program starts (`take_up`).
        let ended =
            self.approvals
                .check_accounts(&self.accounts, self.headless(), &|_| false, now_ms());
        if ended > 0 {
            let _ = self.events.send(AppEvent::ApprovalsChanged);
        }
        let there: Vec<Uuid> = self.accounts.list().iter().map(|a| a.id).collect();
        let gone: Vec<Uuid> = {
            let sessions = self.sessions.read().unwrap();
            sessions
                .keys()
                .filter(|id| !there.contains(id))
                .copied()
                .collect()
        };
        for id in gone {
            self.sign_out(id, "account verwijderd");
        }
        // It is of whoever the account was, and what is read or sent with it would be of that company.
        for account in self.accounts.list() {
            let who = self.signed_in_as(account.id);
            if who.is_some_and(|who| who != crate::proposals::identity(&account)) {
                self.sign_out(account.id, "inloggegevens gewijzigd");
            }
        }
    }

    /// Starts a sign-in of this account for whoever is not in a window of EB MCP: an agent, the owner in Gideon, or EB MCP by itself. Not
    /// within a minute after one that failed, whoever made that.
    pub fn start_sign_in(&self, account_id: Uuid) -> Result<(), NotStarted> {
        let start = self.sign_in.get().ok_or(NotStarted::Nothing)?;
        if let Some(not_before) = self.signins.not_before(account_id) {
            return Err(NotStarted::TooSoon(not_before));
        }
        start(account_id);
        Ok(())
    }

    pub fn sessions(&self) -> Vec<SessionView> {
        let mut list: Vec<SessionView> = self
            .sessions
            .read()
            .unwrap()
            .values()
            .map(|s| SessionView {
                account_id: s.account_id,
                label: s.label.clone(),
                administration: s.administration.clone(),
                started_at: s.started_at,
                last_used_at: s.used_at,
                expired: s.expired,
            })
            .collect();
        list.sort_by_key(|s| s.started_at);
        list
    }

    /// Whose sign-in the session of this account is (`proposals::identity`), when there is one.
    pub fn signed_in_as(&self, account_id: Uuid) -> Option<String> {
        let sessions = self.sessions.read().unwrap();
        sessions.get(&account_id).map(|session| session.who.clone())
    }

    pub fn set_updating(&self, updating: bool) {
        self.updating.store(updating, Ordering::SeqCst);
    }

    pub fn is_updating(&self) -> bool {
        self.updating.load(Ordering::SeqCst)
    }

    pub fn session_count(&self) -> usize {
        self.sessions
            .read()
            .unwrap()
            .values()
            .filter(|s| !s.expired)
            .count()
    }

    /// Keeps a new session's cookies under `key`, before `add_session` names it.
    pub fn jar_put(&self, key: &str, cookies: Vec<(String, String)>) {
        self.jar.put(key, cookies);
    }

    /// Forgets them again, of a sign-in that was stopped.
    pub fn jar_drop(&self, key: &str) {
        self.jar.sign_out(key);
        self.jar.sign_out(&classic_key(key));
    }

    /// Called by the sign-in once e-Boekhouden accepted the account; its cookies are in the jar under `key`.
    /// `who`: whose sign-in it is (`proposals::identity`), by the account as it was when that began.
    pub fn add_session_of(&self, account_id: Uuid, who: String, label: &str, key: &str) {
        let session = Session {
            account_id,
            who,
            label: label.to_owned(),
            administration: None,
            key: key.to_owned(),
            started_at: now_ms(),
            last_used: Instant::now(),
            used_at: now_ms(),
            expired: false,
        };
        if let Some(old) = self.sessions.write().unwrap().insert(account_id, session)
            && old.key != key
        {
            self.jar.sign_out(&old.key);
            self.jar.sign_out(&classic_key(&old.key));
        }
        let _ = self.events.send(AppEvent::SessionsChanged);
    }

    /// The same of the account as it is in the list now.
    #[cfg(test)]
    pub fn add_session(&self, account_id: Uuid, label: &str, key: &str) {
        let account = self.accounts.get(account_id);
        let who = account.as_ref().map(crate::proposals::identity);
        self.add_session_of(account_id, who.unwrap_or_default(), label, key);
    }

    pub fn set_administration(&self, account_id: Uuid, administration: &str) {
        if let Some(s) = self.sessions.write().unwrap().get_mut(&account_id) {
            s.administration = Some(administration.to_owned());
        }
        self.change_accounts(|accounts| {
            if let Err(why) = accounts.set_administration(account_id, administration) {
                log::warn!("the name of the administration was not kept: {why}");
            }
        });
        let _ = self.events.send(AppEvent::SessionsChanged);
    }

    /// Forgets the session and its token. e-Boekhouden's API has no sign-out; the token ends there when it expires.
    /// `why` goes to the log, so a session that is gone can always be traced to what ended it.
    pub fn sign_out(&self, account_id: Uuid, why: &str) -> bool {
        self.signins.signed_out(account_id);
        let removed = self.sessions.write().unwrap().remove(&account_id);
        if let Some(session) = &removed {
            log::info!("uitgelogd {}: {why}", session.label);
            self.jar.sign_out(&session.key);
            self.jar.sign_out(&classic_key(&session.key));
            self.signins.turn(account_id);
            let _ = self.events.send(AppEvent::SessionsChanged);
        }
        removed.is_some()
    }

    pub fn sign_out_all(&self, why: &str) {
        let ids: Vec<Uuid> = self.sessions.read().unwrap().keys().copied().collect();
        for id in ids {
            self.sign_out(id, why);
        }
    }

    /// Forgets sessions no AI client used for `idle`.
    fn sign_out_idle(&self, idle: Duration) -> Vec<Uuid> {
        let stale: Vec<Uuid> = self
            .sessions
            .read()
            .unwrap()
            .values()
            .filter(|s| s.last_used.elapsed() >= idle)
            .map(|s| s.account_id)
            .collect();
        for id in &stale {
            self.sign_out(
                *id,
                &format!("{} minuten niet gebruikt", idle.as_secs() / 60),
            );
        }
        stale
    }

    /// Waits until this account has room for so many calls in its minute (`EbApi::room_for`).
    pub async fn room_for(&self, account_id: Uuid, calls: usize) {
        self.client.room_for(account_id, calls).await;
    }

    /// A GET on e-Boekhouden's API in the session of `account_id`, logged
    /// under the MCP call `parent` (if any) for `client`.
    pub async fn api_get(
        &self,
        account_id: Uuid,
        path: &str,
        query: &[(String, String)],
        parent: Option<u64>,
        client: &str,
    ) -> ApiCall {
        self.api_send(account_id, "GET", path, query, None, parent, client)
            .await
    }

    /// The cookies of an account's live session and its label, or the call that says it is not signed in.
    fn session_cookies(
        &self,
        account_id: Uuid,
        path: &str,
    ) -> Result<SessionCookies, Box<(ApiCall, String)>> {
        let session = self.sessions.read().unwrap().get(&account_id).cloned();
        let label = session
            .as_ref()
            .map(|s| s.label.clone())
            .unwrap_or_else(|| self.label_of(account_id));
        match session
            .filter(|s| !s.expired)
            .and_then(|s| Some((self.jar.cookies(&s.key).ok()?, s.key)))
        {
            Some((cookies, key)) => {
                self.note_use(account_id);
                Ok(SessionCookies {
                    cookies,
                    label,
                    key,
                })
            }
            None => Err(Box::new((self.not_signed_in(path, &[], &label), label))),
        }
    }

    fn log_call(
        &self,
        call: &ApiCall,
        account_id: Uuid,
        label: String,
        parent: Option<u64>,
        client: &str,
        had_session: bool,
    ) {
        self.log
            .add_eb(call, parent, client, Some((account_id, label)), had_session);
        let _ = self.events.send(AppEvent::LogChanged);
    }

    /// Opens a template editor session in the account's session (ebapi.rs, `editor_open`): the call and the session hash.
    pub async fn api_editor_open(
        &self,
        account_id: Uuid,
        path: &str,
        parent: Option<u64>,
        client: &str,
    ) -> (ApiCall, Option<String>) {
        match self.session_cookies(account_id, path) {
            Err(refused) => {
                let (call, label) = *refused;
                self.log_call(&call, account_id, label, parent, client, false);
                (call, None)
            }
            Ok(SessionCookies {
                cookies,
                label,
                key,
            }) => {
                let (call, hash) =
                    crate::ebapi::in_lane(account_id, self.client.editor_open(&cookies, path))
                        .await;
                if call.error.is_some() && matches!(call.status, 300..=399 | 401) {
                    self.mark_expired(account_id, &key);
                }
                self.log_call(&call, account_id, label, parent, client, true);
                (call, hash)
            }
        }
    }

    /// One call on the template editor's API in the account's session, logged like any other call.
    pub async fn api_editor(
        &self,
        account_id: Uuid,
        method: &'static str,
        path: &str,
        body: Option<&serde_json::Value>,
        parent: Option<u64>,
        client: &str,
    ) -> ApiCall {
        // The last part of an editor path is the session's hash: it never goes into the log.
        let shown = path.rsplit_once('/').map_or(path, |(head, _)| head);
        match self.session_cookies(account_id, shown) {
            Err(refused) => {
                let (call, label) = *refused;
                self.log_call(&call, account_id, label, parent, client, false);
                call
            }
            Ok(SessionCookies { cookies, label, .. }) => {
                let call = crate::ebapi::in_lane(
                    account_id,
                    self.client.editor(&cookies, method, path, body),
                )
                .await;
                self.log_call(&call, account_id, label, parent, client, true);
                call
            }
        }
    }

    /// A file from e-Boekhouden in the session of `account_id`, logged like any other call.
    pub async fn api_download(
        &self,
        account_id: Uuid,
        path: &str,
        parent: Option<u64>,
        client: &str,
    ) -> (ApiCall, Option<(Vec<u8>, Option<String>)>) {
        self.api_download_query(account_id, path, &[], parent, client)
            .await
    }

    /// A GET on one of e-Boekhouden's classic pages in the session of `account_id`: the session's cookies with
    /// those of the classic host. Logged like any call. `None` when there was no answer, or no session.
    pub async fn api_classic(
        &self,
        account_id: Uuid,
        page: &str,
        query: &[(String, String)],
        parent: Option<u64>,
        client: &str,
    ) -> (ApiCall, Option<crate::ebapi::ClassicPage>) {
        let path = format!("bh/{page}");
        let key = self
            .sessions
            .read()
            .unwrap()
            .get(&account_id)
            .filter(|s| !s.expired)
            .map(|s| s.key.clone());
        match self.session_cookies(account_id, &path) {
            Err(refused) => {
                let (call, label) = *refused;
                self.log_call(&call, account_id, label, parent, client, false);
                (call, None)
            }
            Ok(SessionCookies {
                mut cookies, label, ..
            }) => {
                if let Some(classic) = key.and_then(|k| self.jar.cookies(&classic_key(&k)).ok()) {
                    cookies.extend(classic);
                }
                let (call, answer) = crate::ebapi::in_lane(
                    account_id,
                    self.client.classic_get(page, query, &cookies),
                )
                .await;
                self.log_call(&call, account_id, label, parent, client, true);
                (call, answer)
            }
        }
    }

    /// As `api_download`, for a file that is asked for by a query (`?clId=`).
    pub async fn api_download_query(
        &self,
        account_id: Uuid,
        path: &str,
        query: &[(String, String)],
        parent: Option<u64>,
        client: &str,
    ) -> (ApiCall, Option<(Vec<u8>, Option<String>)>) {
        match self.session_cookies(account_id, path) {
            Err(refused) => {
                let (call, label) = *refused;
                self.log_call(&call, account_id, label, parent, client, false);
                (call, None)
            }
            Ok(SessionCookies {
                cookies,
                label,
                key,
            }) => {
                let (call, file) =
                    crate::ebapi::in_lane(account_id, self.client.download(&cookies, path, query))
                        .await;
                if matches!(call.status, 300..=399 | 401) {
                    self.mark_expired(account_id, &key);
                }
                self.log_call(&call, account_id, label, parent, client, true);
                (call, file)
            }
        }
    }

    /// A job on e-Boekhouden's hub in the session of `account_id`, logged like any other call.
    pub async fn api_hub(
        &self,
        account_id: Uuid,
        hub: &str,
        target: &str,
        argument: &serde_json::Value,
        parent: Option<u64>,
        client: &str,
    ) -> ApiCall {
        let session = self.sessions.read().unwrap().get(&account_id).cloned();
        let label = session
            .as_ref()
            .map(|s| s.label.clone())
            .unwrap_or_else(|| self.label_of(account_id));
        let path = format!("hub/{hub}");
        let cookies = session
            .filter(|s| !s.expired)
            .and_then(|s| Some((self.jar.cookies(&s.key).ok()?, s.key)));
        let (call, had_session) = match cookies {
            None => (self.not_signed_in(&path, &[], &label), false),
            Some((cookies, key)) => {
                self.note_use(account_id);
                let call = crate::ebapi::in_lane(
                    account_id,
                    self.client.hub(&cookies, hub, target, argument),
                )
                .await;
                if call.status == 401 {
                    self.mark_expired(account_id, &key);
                }
                (call, true)
            }
        };
        self.log.add_eb(
            &call,
            parent,
            client,
            Some((account_id, label)),
            had_session,
        );
        let _ = self.events.send(AppEvent::LogChanged);
        call
    }

    /// One call on e-Boekhouden's API in the session of `account_id`, logged: a GET, or a change (POST, PUT,
    /// DELETE). The caller has already decided that this account may make the change.
    #[allow(clippy::too_many_arguments)]
    pub async fn api_send(
        &self,
        account_id: Uuid,
        method: &'static str,
        path: &str,
        query: &[(String, String)],
        body: Option<&serde_json::Value>,
        parent: Option<u64>,
        client: &str,
    ) -> ApiCall {
        // A session e-Boekhouden dropped earlier: one sign-in before the call, so it does not fail on it.
        if self.is_expired(account_id) {
            self.revive(account_id).await;
        }
        let call = self
            .api_send_once(account_id, method, path, query, body, parent, client)
            .await;
        // e-Boekhouden dropped the session on this very call. A read is asked again after one sign-in; a change
        // is never sent twice by EB MCP, whatever the answer was.
        if method == "GET"
            && !crate::ebapi::is_a_change()
            && matches!(call.status, 300..=399 | 401)
            && self.revive(account_id).await
        {
            return self
                .api_send_once(account_id, method, path, query, body, parent, client)
                .await;
        }
        call
    }

    fn stands(&self, account_id: Uuid) -> bool {
        self.sessions
            .read()
            .unwrap()
            .get(&account_id)
            .is_some_and(|s| !s.expired)
    }

    fn is_expired(&self, account_id: Uuid) -> bool {
        self.sessions
            .read()
            .unwrap()
            .get(&account_id)
            .is_some_and(|s| s.expired)
    }

    /// Signs an account in again after e-Boekhouden dropped its session, so several AI workers go on working
    /// instead of each failing with "Niet ingelogd" (Sherin, 2026-12-07). `true` when the account is signed in
    /// again.
    ///
    /// Only for a session that expired: an account the user signed out, or that never signed in, stays theirs to
    /// start. One sign-in at a time per account (signin.rs refuses a second while one runs, and every call that
    /// comes meanwhile waits for that same one), and one try per `REVIVE_EVERY`.
    ///
    /// Also `true` when it stands already: the call that failed had the cookies of the session before this one.
    async fn revive(&self, account_id: Uuid) -> bool {
        if self.stands(account_id) {
            return true;
        }
        if !self.is_expired(account_id)
            || self.is_updating()
            || NO_SIGN_IN.try_with(|()| ()).is_ok()
        {
            return false;
        }
        // Listening starts first, so the end of a sign-in that is about to finish is heard.
        let ended = self.signins.end_of(account_id, REVIVE_WAIT);
        let running = self.signins.state_of(account_id).0;
        if !running {
            {
                let mut revived = self.revived.lock().unwrap_or_else(|e| e.into_inner());
                if revived
                    .get(&account_id)
                    .is_some_and(|at| at.elapsed() < REVIVE_EVERY)
                {
                    return false;
                }
                revived.insert(account_id, Instant::now());
            }
            log::info!(
                "sessie verlopen {}: EB MCP logt één keer zelf opnieuw in",
                self.label_of(account_id)
            );
            if self.start_sign_in(account_id).is_err() {
                return false;
            }
        }
        matches!(ended.await, Some(event) if event.step == crate::signin::Step::Done)
    }

    #[allow(clippy::too_many_arguments)]
    async fn api_send_once(
        &self,
        account_id: Uuid,
        method: &'static str,
        path: &str,
        query: &[(String, String)],
        body: Option<&serde_json::Value>,
        parent: Option<u64>,
        client: &str,
    ) -> ApiCall {
        let session = self.sessions.read().unwrap().get(&account_id).cloned();
        let label = session
            .as_ref()
            .map(|s| s.label.clone())
            .unwrap_or_else(|| self.label_of(account_id));
        let (call, had_session) = match session.filter(|s| !s.expired) {
            None => (self.not_signed_in(path, query, &label), false),
            Some(session) => match self.jar.cookies(&session.key) {
                Err(e) => {
                    let mut call = self.not_signed_in(path, query, &session.label);
                    call.error = Some(format!(
                        "De sessie van {} is niet te lezen: {e}",
                        session.label
                    ));
                    (call, false)
                }
                Ok(cookies) => {
                    self.note_use(account_id);
                    let call = crate::ebapi::in_lane(
                        account_id,
                        self.client.send(&cookies, method, path, query, body),
                    )
                    .await;
                    // Only these mean "not signed in". A 403 is a part this account may not see.
                    if matches!(call.status, 300..=399 | 401) {
                        self.mark_expired(account_id, &session.key);
                    }
                    (call, !cookies.is_empty())
                }
            },
        };
        self.log.add_eb(
            &call,
            parent,
            client,
            Some((account_id, label)),
            had_session,
        );
        let _ = self.events.send(AppEvent::LogChanged);
        call
    }

    /// Whether the user signed in on this account is an accountant: `isAccountant` in the answer to
    /// `POST auth`, the check e-Boekhouden's own app makes at startup. It changes nothing. Only that one
    /// field is kept and returned (`{"isAccountant": …}`): the rest of the answer describes the user and
    /// the session and has no business in the request log or a tool's answer.
    pub async fn api_accountant_flag(
        &self,
        account_id: Uuid,
        parent: Option<u64>,
        client: &str,
    ) -> Result<serde_json::Value, String> {
        let session = self.sessions.read().unwrap().get(&account_id).cloned();
        let label = session
            .as_ref()
            .map(|s| s.label.clone())
            .unwrap_or_else(|| self.label_of(account_id));
        let (mut call, had_session) = match session.filter(|s| !s.expired) {
            None => (self.not_signed_in("auth", &[], &label), false),
            Some(session) => match self.jar.cookies(&session.key) {
                Err(e) => {
                    let mut call = self.not_signed_in("auth", &[], &session.label);
                    call.error = Some(format!(
                        "De sessie van {} is niet te lezen: {e}",
                        session.label
                    ));
                    (call, false)
                }
                Ok(cookies) => {
                    self.note_use(account_id);
                    let call = crate::ebapi::in_lane(account_id, self.client.auth(&cookies)).await;
                    if matches!(call.status, 300..=399 | 401) {
                        self.mark_expired(account_id, &session.key);
                    }
                    (call, !cookies.is_empty())
                }
            },
        };
        let kept = call.json.as_ref().map(|auth| {
            let flag = auth
                .get("isAccountant")
                .or_else(|| auth.get("IsAccountant"))
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            serde_json::json!({ "isAccountant": flag })
        });
        call.json = kept.clone();
        self.log.add_eb(
            &call,
            parent,
            client,
            Some((account_id, label)),
            had_session,
        );
        let _ = self.events.send(AppEvent::LogChanged);
        match (call.ok(), kept) {
            (true, Some(kept)) => Ok(kept),
            _ => Err(call
                .error
                .unwrap_or_else(|| format!("e-Boekhouden gaf {} op auth", call.status))),
        }
    }

    /// Asks e-Boekhouden whether the session of `account_id` still stands (`POST auth`, the check its own app
    /// makes), for Blijf ingelogd: a session that is asked after does not lapse there for lack of use, and
    /// cookies the answer renews are kept. It does not count as use by an AI client. A session e-Boekhouden
    /// no longer knows is marked expired, and only that shows in Verzoeken: a line for every quiet check
    /// would push the AI calls out of the log.
    pub async fn keep_alive(&self, account_id: Uuid) -> KeepAlive {
        let session = self.sessions.read().unwrap().get(&account_id).cloned();
        let Some(session) = session.filter(|s| !s.expired) else {
            return KeepAlive::NoSession;
        };
        let Ok(cookies) = self.jar.cookies(&session.key) else {
            return KeepAlive::NoSession;
        };
        let (call, renewed) =
            crate::ebapi::in_lane(account_id, self.client.auth_keeping(&cookies)).await;
        if crate::ebapi::valid_session(&call) {
            // Signed out or signed in again while the check was under way: those cookies are not this
            // session's any more.
            let same = self
                .sessions
                .read()
                .unwrap()
                .get(&account_id)
                .is_some_and(|s| s.key == session.key && !s.expired);
            if same && renewed != cookies {
                self.jar.put(&session.key, renewed);
            }
            return KeepAlive::Alive;
        }
        // No answer, or a server error: nothing is known about the session, so it stays as it is.
        if call.status == 0 || call.status >= 500 {
            log::warn!(
                "ingelogd blijven {}: e-Boekhouden gaf geen bruikbaar antwoord (status {})",
                session.label,
                call.status
            );
            return KeepAlive::Unknown;
        }
        self.log.add_signin(
            &call,
            "EB MCP (ingelogd blijven)",
            (account_id, session.label.clone()),
        );
        let _ = self.events.send(AppEvent::LogChanged);
        self.mark_expired(account_id, &session.key);
        KeepAlive::Expired
    }

    /// `keep_alive` for every session that stands, one after the other; how many are still alive.
    pub async fn keep_alive_all(&self) -> usize {
        let ids: Vec<Uuid> = self
            .sessions
            .read()
            .unwrap()
            .values()
            .filter(|s| !s.expired)
            .map(|s| s.account_id)
            .collect();
        let mut alive = 0;
        for id in ids {
            if self.keep_alive(id).await == KeepAlive::Alive {
                alive += 1;
            }
        }
        alive
    }

    /// The accounts without a session that stands: never signed in, signed out, or expired.
    pub fn signed_out_accounts(&self) -> Vec<Uuid> {
        let sessions = self.sessions.read().unwrap();
        self.accounts
            .list()
            .into_iter()
            .map(|a| a.id)
            .filter(|id| sessions.get(id).is_none_or(|s| s.expired))
            .collect()
    }

    /// A sign-in attempt or one of its checks in Verzoeken, so they show next to the AI calls. They stay out
    /// of the Dashboard's statistics (reqlog.rs, `add_signin`).
    pub fn log_signin_call(&self, call: &ApiCall, account_id: Uuid, label: &str) {
        self.log
            .add_signin(call, "EB MCP (inloggen)", (account_id, label.to_owned()));
        let _ = self.events.send(AppEvent::LogChanged);
    }

    fn note_use(&self, account_id: Uuid) {
        if let Some(s) = self.sessions.write().unwrap().get_mut(&account_id) {
            s.last_used = Instant::now();
            s.used_at = now_ms();
        }
    }

    #[cfg(test)]
    pub(crate) fn expire_for_test(&self, account_id: Uuid) {
        let key = self.sessions.read().unwrap()[&account_id].key.clone();
        self.mark_expired(account_id, &key);
    }

    /// e-Boekhouden does not know the session with this key any more. A call can wait for its turn, so it can hear that when the account has
    /// signed in again: then nothing ended.
    fn mark_expired(&self, account_id: Uuid, key: &str) {
        let label = {
            let mut sessions = self.sessions.write().unwrap();
            let Some(s) = sessions.get_mut(&account_id) else {
                return;
            };
            if s.expired || s.key != key {
                return;
            }
            s.expired = true;
            self.signins.turn(account_id);
            // How long e-Boekhouden keeps one is not published. This says it each time.
            log::info!(
                "sessie verlopen {}: e-Boekhouden kent hem niet meer, {} minuten na het inloggen",
                s.label,
                now_ms().saturating_sub(s.started_at) / 60_000
            );
            s.label.clone()
        };
        let _ = self
            .events
            .send(AppEvent::SessionExpired { account_id, label });
        let _ = self.events.send(AppEvent::SessionsChanged);
    }

    fn not_signed_in(&self, path: &str, query: &[(String, String)], label: &str) -> ApiCall {
        not_signed_in(path, query, label, self.headless())
    }

    fn label_of(&self, account_id: Uuid) -> String {
        self.accounts
            .get(account_id)
            .map(|a| a.label)
            .unwrap_or_else(|| "dit account".into())
    }
}

tokio::task_local! {
    /// The running task may not sign in (`without_signing_in`).
    static NO_SIGN_IN: ();
}

/// Runs `run`, whose calls use the session that is there. When e-Boekhouden ended it, EB MCP does not open a new one for this.
pub async fn without_signing_in<T>(run: impl Future<Output = T>) -> T {
    NO_SIGN_IN.scope((), run).await
}

/// Where the jar keeps the classic host's cookies of the session under `key`.
pub fn classic_key(key: &str) -> String {
    format!("{key}#classic")
}

fn not_signed_in(path: &str, query: &[(String, String)], label: &str, headless: bool) -> ApiCall {
    ApiCall {
        method: "GET",
        path: path.to_owned(),
        query: query.to_vec(),
        status: 0,
        duration_ms: 0,
        bytes: 0,
        rows: None,
        json: None,
        went: false,
        unclear: false,
        no_turn: false,
        // On a server there is no menu-bar app to point at.
        error: Some(if headless {
            format!("Niet ingelogd bij {label}. Log in met de tool inloggen.")
        } else {
            format!(
                "Niet ingelogd bij {label}. Log in met de tool inloggen, of via EB MCP in de menubalk."
            )
        }),
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use std::sync::Mutex;

    /// Cookies per session key, and the sign-outs it was asked for.
    #[derive(Default)]
    pub struct FakeJar {
        pub cookies: Mutex<HashMap<String, Vec<(String, String)>>>,
        pub signed_out: Mutex<Vec<String>>,
    }

    impl CookieJar for FakeJar {
        fn cookies(&self, key: &str) -> Result<Vec<(String, String)>, String> {
            Ok(self
                .cookies
                .lock()
                .unwrap()
                .get(key)
                .cloned()
                .unwrap_or_default())
        }

        fn put(&self, key: &str, cookies: Vec<(String, String)>) {
            self.cookies.lock().unwrap().insert(key.to_owned(), cookies);
        }

        fn sign_out(&self, key: &str) {
            self.signed_out.lock().unwrap().push(key.to_owned());
        }
    }

    pub fn state_with(jar: Arc<FakeJar>, base: &str) -> AppState {
        let dir = std::env::temp_dir().join(format!("ebmcp-state-{}", Uuid::new_v4()));
        AppState::new(
            AccountStore::open(&dir).unwrap(),
            EbClient::new(base).unhurried(),
            jar,
        )
    }

    /// Waits until a proposal the user said yes to waits again, and gives it as it is now. Panics when its change
    /// ended instead.
    pub async fn waits_again(state: &AppState, id: u64) -> crate::approvals::Proposal {
        use crate::approvals::Status;
        for _ in 0..500 {
            let record = state.approvals.get(id).unwrap().record;
            match record.status {
                Status::Waiting => return record.proposal,
                Status::Running => tokio::time::sleep(Duration::from_millis(10)).await,
                _ => panic!("proposal {id} ended: {record:?}"),
            }
        }
        panic!("proposal {id} still runs");
    }

    /// As `waits_again`, and takes it back, so the same change can be asked anew.
    pub async fn stopped(state: &AppState, id: u64) -> crate::approvals::Proposal {
        let proposal = waits_again(state, id).await;
        assert!(proposal.stopped.is_some(), "{proposal:?}");
        state.approvals.withdraw(id, "test".into(), 9).unwrap();
        proposal
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[tokio::test]
    async fn calls_without_a_session_explain_how_to_sign_in() {
        let state = state_with(Arc::new(FakeJar::default()), "http://127.0.0.1:9/v1/api/");
        let call = state
            .api_get(Uuid::new_v4(), "relatie/gridtable", &[], None, "test")
            .await;
        let error = call.error.unwrap();
        assert!(error.starts_with("Niet ingelogd bij"));
        assert!(error.contains("menubalk"));
        assert_eq!(call.status, 0);
    }

    #[tokio::test]
    async fn on_the_gateway_the_sign_in_hint_names_no_menu_bar() {
        let state = state_with(Arc::new(FakeJar::default()), "http://127.0.0.1:9/v1/api/");
        // With or without Akkoord in de chat: a server has no menu bar.
        state.set_headless();
        let call = state
            .api_get(Uuid::new_v4(), "relatie/gridtable", &[], None, "test")
            .await;
        let error = call.error.unwrap();
        assert!(error.starts_with("Niet ingelogd bij"));
        assert!(!error.contains("menubalk"));
    }

    #[test]
    fn signing_out_forgets_the_session_and_its_cookies() {
        let jar = Arc::new(FakeJar::default());
        let state = state_with(jar.clone(), "http://127.0.0.1:9/v1/api/");
        let id = Uuid::new_v4();
        state.add_session(id, "Studio Noord", "eb-1");
        assert_eq!(state.session_count(), 1);
        assert!(state.sign_out(id, "test"));
        assert_eq!(state.session_count(), 0);
        // The classic host's cookies of that session go with it.
        assert_eq!(
            *jar.signed_out.lock().unwrap(),
            vec!["eb-1".to_owned(), "eb-1#classic".to_owned()]
        );
    }

    #[tokio::test]
    async fn signs_out_idle_sessions_only() {
        let jar = Arc::new(FakeJar::default());
        let state = state_with(jar.clone(), "http://127.0.0.1:9/v1/api/");
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        state.add_session(a, "A", "eb-a");
        state.add_session(b, "B", "eb-b");
        state
            .sessions
            .write()
            .unwrap()
            .get_mut(&a)
            .unwrap()
            .last_used = Instant::now() - Duration::from_secs(31 * 60);
        let holds = |id| state.holds(id).unwrap();
        // Nobody said yet what becomes of it: then it is not said that it is kept either.
        assert_eq!((holds(a).until, holds(a).kept), (None, false));
        // Kept: nothing of it ends here. It was asked after just now, so that is not done again.
        let mut asked = Some(Instant::now());
        state.look_after_sessions(Stays::Kept, &mut asked).await;
        assert_eq!((holds(a).until, holds(a).kept), (None, true));
        let half_hour = Stays::Idle(Duration::from_secs(30 * 60));
        state.set_stays(half_hour);
        let (now, minute) = (now_ms(), 60_000);
        // It is over already. The other one has its half hour, and never less than is said.
        assert!((now - minute..=now + minute).contains(&holds(a).until.unwrap()));
        let until = holds(b).until.unwrap();
        assert!((now + 28 * minute..=now + 30 * minute).contains(&until));
        assert_eq!((until % minute, holds(b).kept), (0, false));
        // The time of day of the last use goes on while the computer sleeps, and the idle time does not.
        assert!(holds(a).used_at > now - minute);
        state.look_after_sessions(half_hour, &mut asked).await;
        assert_eq!((state.holds(a), asked), (None, None));
        assert_eq!(
            state
                .sessions()
                .iter()
                .map(|s| s.account_id)
                .collect::<Vec<_>>(),
            vec![b]
        );
    }

    /// e-Boekhouden drops a session while workers read: EB MCP signs in once, the read that hit it is asked again,
    /// a change is not, and a second expiry soon after is left to the user.
    #[tokio::test]
    async fn an_expired_session_is_signed_in_again_once_and_a_read_is_repeated() {
        use crate::signin::{SigninEvent, Step};
        use axum::http::{HeaderMap, StatusCode};
        // The old session's cookie is refused; the new one is taken.
        let judge = |headers: HeaderMap| async move {
            let cookie = headers
                .get("cookie")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            if cookie.contains("nieuw") {
                (StatusCode::OK, "[1]")
            } else {
                (StatusCode::UNAUTHORIZED, "")
            }
        };
        let app = axum::Router::new()
            .route("/v1/api/lezen", axum::routing::get(judge))
            .route("/v1/api/boeken", axum::routing::post(judge));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let jar = Arc::new(FakeJar::default());
        jar.put("oud", vec![("auth-token".into(), "oud".into())]);
        let state = Arc::new(state_with(jar, &format!("http://{addr}/v1/api/")));
        let id = Uuid::new_v4();
        state.add_session(id, "A", "oud");

        // Stands in for the sign-in: it works while `works` is set, and counts how often it was started.
        let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let works = Arc::new(AtomicBool::new(true));
        let (weak, count, ok) = (Arc::downgrade(&state), started.clone(), works.clone());
        state.on_sign_in(move |id| {
            count.fetch_add(1, Ordering::SeqCst);
            let state = weak.upgrade().unwrap();
            let step = if ok.load(Ordering::SeqCst) {
                state.jar_put("nieuw", vec![("auth-token".into(), "nieuw".into())]);
                state.add_session(id, "A", "nieuw");
                Step::Done
            } else {
                Step::Failed
            };
            // After the caller listens, as a real sign-in ends some time after it started.
            tokio::spawn(async move {
                tokio::task::yield_now().await;
                state.signins.end_for_test(SigninEvent {
                    account_id: id,
                    step,
                    message: None,
                });
            });
        });

        // The read meets the dropped session, EB MCP signs in and asks again: the caller gets the answer.
        let call = state.api_get(id, "lezen", &[], None, "test").await;
        assert_eq!(call.status, 200, "{:?}", call.error);
        assert_eq!(started.load(Ordering::SeqCst), 1);
        assert!(!state.sessions()[0].expired);

        // A change that meets a dropped session is not sent a second time.
        state.jar_put("nieuw", vec![("auth-token".into(), "oud".into())]);
        let call = state
            .api_send(id, "POST", "boeken", &[], None, None, "test")
            .await;
        assert_eq!(call.status, 401);
        assert!(state.sessions()[0].expired);
        assert_eq!(
            started.load(Ordering::SeqCst),
            1,
            "no sign-in after a change"
        );

        // Expired again within ten minutes: no second sign-in by itself, the call says so.
        let call = state.api_get(id, "lezen", &[], None, "test").await;
        assert!(call.error.unwrap().starts_with("Niet ingelogd bij"));
        assert_eq!(started.load(Ordering::SeqCst), 1);

        // Nor is a change that e-Boekhouden takes as a GET, while a read of the same is.
        state.revived.lock().unwrap().clear();
        state.jar_put("oud", vec![("auth-token".into(), "oud".into())]);
        state.add_session(id, "A", "oud");
        let read = state.api_get(id, "lezen", &[], None, "test");
        let call = crate::ebapi::leaving_if(Arc::new(|| Ok(())), read).await;
        assert_eq!((call.status, call.went), (401, true));
        assert_eq!(started.load(Ordering::SeqCst), 1, "it is not sent again");
        state.revived.lock().unwrap().insert(id, Instant::now());

        // Later it may try again; a sign-in that fails leaves the call failing, without a loop.
        state.revived.lock().unwrap().clear();
        works.store(false, Ordering::SeqCst);
        let call = state.api_get(id, "lezen", &[], None, "test").await;
        assert!(call.error.unwrap().starts_with("Niet ingelogd bij"));
        assert_eq!(started.load(Ordering::SeqCst), 2);

        // An account the user signed out is theirs to sign in: nothing starts by itself.
        state.sign_out(id, "test");
        let call = state.api_get(id, "lezen", &[], None, "test").await;
        assert!(call.error.unwrap().starts_with("Niet ingelogd bij"));
        assert_eq!(started.load(Ordering::SeqCst), 2);
    }

    /// A call that waited for its turn hears that its session is gone when the account has signed in again: the new one stays, and
    /// the read is asked again in it, without another sign-in.
    #[tokio::test]
    async fn a_late_401_ends_nothing_of_a_newer_sign_in() {
        use axum::http::{HeaderMap, StatusCode};
        let here: Arc<OnceLock<std::sync::Weak<AppState>>> = Arc::default();
        let id = Uuid::new_v4();
        let of = here.clone();
        let read = move |headers: HeaderMap| {
            let of = of.clone();
            async move {
                let cookie = headers.get("cookie").and_then(|v| v.to_str().ok());
                if cookie.is_some_and(|cookie| cookie.contains("nieuw")) {
                    return (StatusCode::OK, "[1]");
                }
                let state = of.get().unwrap().upgrade().unwrap();
                state.jar_put("nieuw", vec![("auth-token".into(), "nieuw".into())]);
                state.add_session(id, "A", "nieuw");
                (StatusCode::UNAUTHORIZED, "")
            }
        };
        let app = axum::Router::new().route("/v1/api/lezen", axum::routing::get(read));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let jar = Arc::new(FakeJar::default());
        jar.put("oud", vec![("auth-token".into(), "oud".into())]);
        let state = Arc::new(state_with(jar, &format!("http://{addr}/v1/api/")));
        here.set(Arc::downgrade(&state)).unwrap();
        state.on_sign_in(|_| panic!("it is signed in"));
        state.add_session(id, "A", "oud");
        let call = state.api_get(id, "lezen", &[], None, "test").await;
        assert_eq!(call.status, 200, "{:?}", call.error);
        assert!(!state.sessions()[0].expired);
    }

    #[tokio::test]
    async fn a_403_leaves_the_session_alone_and_a_401_expires_it() {
        let app = axum::Router::new()
            .route(
                "/v1/api/geen-toegang",
                axum::routing::get(|| async { axum::http::StatusCode::FORBIDDEN }),
            )
            .route(
                "/v1/api/verlopen",
                axum::routing::get(|| async { axum::http::StatusCode::UNAUTHORIZED }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let jar = Arc::new(FakeJar::default());
        jar.put("eb-1", vec![("auth-token".into(), "jwt".into())]);
        let state = state_with(jar, &format!("http://{addr}/v1/api/"));
        let id = Uuid::new_v4();
        state.add_session(id, "A", "eb-1");
        let mut events = state.events.subscribe();

        let call = state.api_get(id, "geen-toegang", &[], None, "test").await;
        assert_eq!(call.status, 403);
        assert!(call.error.unwrap().starts_with("Geen toegang"));
        assert!(!state.sessions()[0].expired);
        assert_eq!(state.session_count(), 1);
        while let Ok(event) = events.try_recv() {
            assert!(
                !matches!(event, AppEvent::SessionExpired { .. }),
                "{event:?}"
            );
        }

        let call = state.api_get(id, "verlopen", &[], None, "test").await;
        assert_eq!(call.status, 401);
        assert!(state.sessions()[0].expired);
        assert_eq!(state.session_count(), 0);
    }

    /// e-Boekhouden's `POST auth` for three sessions, told apart by their token: one that stands and gets a
    /// renewed token, one it no longer knows, and one it answers with a server error.
    async fn auth_server() -> String {
        use axum::http::{HeaderMap, StatusCode, header};
        use axum::response::IntoResponse;
        let app = axum::Router::new().route(
            "/v1/api/auth",
            axum::routing::post(|headers: HeaderMap| async move {
                let cookie = headers
                    .get(header::COOKIE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                if cookie.contains("auth-token=goed") || cookie.contains("auth-token=vernieuwd") {
                    (
                        [(header::SET_COOKIE, "auth-token=vernieuwd; path=/")],
                        axum::Json(serde_json::json!({"valid": true})),
                    )
                        .into_response()
                } else if cookie.contains("auth-token=kapot") {
                    StatusCode::INTERNAL_SERVER_ERROR.into_response()
                } else {
                    axum::Json(serde_json::json!({"valid": false})).into_response()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}/v1/api/")
    }

    #[tokio::test]
    async fn keeping_alive_renews_what_stands_and_expires_only_what_e_boekhouden_dropped() {
        let jar = Arc::new(FakeJar::default());
        jar.put(
            "eb-goed",
            vec![
                ("auth-token".into(), "goed".into()),
                ("server".into(), "a".into()),
            ],
        );
        jar.put("eb-oud", vec![("auth-token".into(), "oud".into())]);
        jar.put("eb-kapot", vec![("auth-token".into(), "kapot".into())]);
        let state = state_with(jar.clone(), &auth_server().await);
        let (goed, oud, kapot) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        state.add_session(goed, "Goed", "eb-goed");
        state.add_session(oud, "Oud", "eb-oud");
        state.add_session(kapot, "Kapot", "eb-kapot");
        // Not used for longer than the idle time: the check must not count as use.
        let long_ago = Instant::now() - Duration::from_secs(31 * 60);
        state
            .sessions
            .write()
            .unwrap()
            .get_mut(&goed)
            .unwrap()
            .last_used = long_ago;
        let logged = state.log.len();

        // The session that stands: alive, and the token the answer set replaces the old one, the rest stays.
        assert_eq!(state.keep_alive(goed).await, KeepAlive::Alive);
        assert_eq!(
            jar.cookies("eb-goed").unwrap(),
            vec![
                ("server".to_owned(), "a".to_owned()),
                ("auth-token".to_owned(), "vernieuwd".to_owned())
            ]
        );
        assert_eq!(state.sessions.read().unwrap()[&goed].last_used, long_ago);
        assert_eq!(
            state.log.len(),
            logged,
            "a quiet check leaves no line in Verzoeken"
        );

        // A server error says nothing about the session: it stays, and nothing is logged in Verzoeken.
        assert_eq!(state.keep_alive(kapot).await, KeepAlive::Unknown);
        assert!(!state.sessions.read().unwrap()[&kapot].expired);
        assert_eq!(state.log.len(), logged);

        // The session e-Boekhouden dropped: expired, told to the windows, and shown in Verzoeken once.
        let mut events = state.events.subscribe();
        assert_eq!(state.keep_alive(oud).await, KeepAlive::Expired);
        assert!(state.sessions.read().unwrap()[&oud].expired);
        assert_eq!(
            jar.cookies("eb-oud").unwrap(),
            vec![("auth-token".to_owned(), "oud".to_owned())]
        );
        assert_eq!(state.log.len(), logged + 1);
        let mut told = false;
        while let Ok(event) = events.try_recv() {
            told |=
                matches!(event, AppEvent::SessionExpired { account_id, .. } if account_id == oud);
        }
        assert!(told);
        // An expired session, or an account without one, is not asked after again.
        assert_eq!(state.keep_alive(oud).await, KeepAlive::NoSession);
        assert_eq!(state.keep_alive(Uuid::new_v4()).await, KeepAlive::NoSession);
        assert_eq!(state.log.len(), logged + 1);

        // All at once: only the one that stands counts, and it is asked after with its renewed token.
        assert_eq!(state.keep_alive_all().await, 1);
    }

    #[test]
    fn alles_inloggen_takes_the_accounts_without_a_session_that_stands() {
        use crate::accounts::{AccountInput, Rights, Store};
        let state = state_with(Arc::new(FakeJar::default()), "http://127.0.0.1:9/v1/api/");
        let add = |label: &str| {
            state
                .accounts
                .add(AccountInput {
                    label: label.into(),
                    username: format!("{label}@example.test"),
                    store: Store::System,
                    op_ref: None,
                    op_title: None,
                    op_vault: None,
                    rights: Rights::OFF,
                })
                .unwrap()
                .id
        };
        let (signed_in, expired, never) = (add("In"), add("Verlopen"), add("Nooit"));
        state.add_session(signed_in, "In", "eb-1");
        state.add_session(expired, "Verlopen", "eb-2");
        state.expire_for_test(expired);
        let mut todo = state.signed_out_accounts();
        todo.sort();
        let mut expected = vec![expired, never];
        expected.sort();
        assert_eq!(todo, expected);
    }

    #[tokio::test]
    async fn no_connection_leaves_a_session_as_it_is() {
        let jar = Arc::new(FakeJar::default());
        jar.put("eb-1", vec![("auth-token".into(), "goed".into())]);
        // Nothing listens there.
        let state = state_with(jar.clone(), "http://127.0.0.1:9/v1/api/");
        let id = Uuid::new_v4();
        state.add_session(id, "A", "eb-1");
        assert_eq!(state.keep_alive(id).await, KeepAlive::Unknown);
        assert!(!state.sessions()[0].expired);
        assert_eq!(
            jar.cookies("eb-1").unwrap(),
            vec![("auth-token".to_owned(), "goed".to_owned())]
        );
    }

    #[test]
    fn a_new_sign_in_replaces_the_old_session() {
        let jar = Arc::new(FakeJar::default());
        let state = state_with(jar.clone(), "http://127.0.0.1:9/v1/api/");
        let id = Uuid::new_v4();
        state.add_session(id, "A", "eb-1");
        state.add_session(id, "A", "eb-2");
        // The old session goes with the classic host's cookies it had.
        assert_eq!(
            *jar.signed_out.lock().unwrap(),
            vec!["eb-1".to_owned(), "eb-1#classic".to_owned()]
        );
        assert_eq!(state.session_count(), 1);
    }
}
