//! The menu-bar app: Tauri's windows, tray, menus, notifications and updates around the core's `Service`
//! (eb-mcp-core), which does the work of every command. Only in builds with the `app` feature (the default);
//! `eb-mcp-server` runs the core without it.

use crate::{
    approvals, connect, creds, glass, mcp, reqlog, settings, signin, state, statement, tray,
    updates,
};

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eb_mcp_core::links;
use eb_mcp_core::service::{self, AccountView, ServerInfo, Service};
use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, State, WindowEvent,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use uuid::Uuid;

use crate::accounts::{Account, AccountInput};
use crate::settings::Settings;
use crate::signin::Signins;

const PANEL: &str = "panel";
pub(crate) const MAIN: &str = "main";

type Shared<'a, T> = State<'a, Arc<T>>;

/// Events go to EB MCP's two windows, the main window and the tray panel.
pub(crate) fn to_our_windows<S: Serialize + Clone>(app: &AppHandle, event: &str, payload: S) {
    for label in [MAIN, PANEL] {
        let _ = app.emit_to(label, event, payload.clone());
    }
}

#[tauri::command]
fn server_info(service: Shared<'_, Service>) -> ServerInfo {
    service.server_info()
}

/// The notice of this start, if any; the UI shows it once it has loaded.
#[tauri::command]
fn startup_notice(service: Shared<'_, Service>) -> Option<String> {
    service.startup_notice()
}

#[tauri::command]
fn accounts_list(service: Shared<'_, Service>) -> Vec<AccountView> {
    service.accounts_list()
}

/// What the service hears from the windows: a sign-in as they follow it (each step to every window, the focus
/// back after 1Password's prompt or Touch ID, the panel closed at the end when the user has moved on), and
/// proposals that came up.
struct Windows(AppHandle);

impl signin::SigninView for Windows {
    fn step(&self, event: &signin::SigninEvent) {
        to_our_windows(&self.0, "signin", event.clone());
    }

    fn after_prompt(&self) {
        refocus_after_prompt(&self.0);
    }

    fn ended(&self) {
        // The panel stayed open for this sign-in; if the user has moved on meanwhile, it closes now.
        hide_unfocused_panel(&self.0);
    }
}

impl service::Shell for Windows {
    /// A notification, unless one of EB MCP's windows has the focus: then the user sees the proposal already. A
    /// click opens the main window at Akkoord, on the proposal when there is one.
    fn approvals_arrived(&self, fresh: &[approvals::Proposal]) {
        if any_window_focused(&self.0) {
            return;
        }
        let Some(routes) = self.0.try_state::<Arc<Mutex<NotificationRoutes>>>() else {
            return;
        };
        let id = routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .add(notification_route(fresh));
        notify_waiting(&self.0, fresh, id);
    }
}

/// The Login items in 1Password for the account picker; never a password.
#[tauri::command]
async fn op_items(
    app: AppHandle,
    service: Shared<'_, Service>,
) -> Result<Vec<creds::OpItem>, creds::OpListError> {
    let items = service.op_items().await;
    refocus_after_prompt(&app);
    items
}

/// 1Password's consent prompt and Touch ID take the focus. Without a Dock icon EB MCP then
/// sits behind other apps and looks gone, so the open main window comes back to the front.
/// The panel stays open during a sign-in (see the panel's focus handler in `run`); when it is
/// open, it was where the user started, so it gets the focus last.
pub(crate) fn refocus_main(app: &AppHandle) {
    if let Some(main) = app.get_webview_window(MAIN)
        && main.is_visible().unwrap_or(false)
    {
        let _ = main.unminimize();
        let _ = main.set_focus();
    }
    if let Some(panel) = app.get_webview_window(PANEL)
        && panel.is_visible().unwrap_or(false)
    {
        let _ = panel.set_focus();
    }
}

/// Brings EB MCP back after a prompt of 1Password or Touch ID, unless the user has gone on to another app
/// meanwhile: then the window stays where it is, and whatever they are typing in keeps the focus.
pub(crate) fn refocus_after_prompt(app: &AppHandle) {
    if stays_behind(front_app().as_deref()) {
        return;
    }
    refocus_main(app);
}

/// Whether the app in front is one the user went to on their own: not EB MCP itself, not 1Password and not
/// one of macOS's own agents that ask for Touch ID or a password. An unknown front app counts as ours.
fn stays_behind(front: Option<&str>) -> bool {
    front.is_some_and(|id| {
        let id = id.to_ascii_lowercase();
        id != "dev.sherin.ebmcp"
            && !id.starts_with("com.1password.")
            && !id.starts_with("com.agilebits.")
            && id != "com.apple.securityagent"
            && id != "com.apple.localauthentication.uiagent"
            && id != "com.apple.coreservices.uiagent"
    })
}

/// The bundle identifier of the app that has the keyboard now.
#[cfg(target_os = "macos")]
fn front_app() -> Option<String> {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
    let class = AnyClass::get(c"NSWorkspace")?;
    // SAFETY: plain getters of AppKit that return an object or nil, and may be called from any thread.
    unsafe {
        let workspace: Option<Retained<AnyObject>> = msg_send![class, sharedWorkspace];
        let front: Option<Retained<AnyObject>> = msg_send![&*workspace?, frontmostApplication];
        let id: Option<Retained<NSString>> = msg_send![&*front?, bundleIdentifier];
        id.map(|id| id.to_string())
    }
}

/// Elsewhere the window comes back as before: Windows Hello and 1Password leave EB MCP behind them.
#[cfg(not(target_os = "macos"))]
fn front_app() -> Option<String> {
    None
}

/// The panel does not hide on focus loss while a sign-in runs (its focus handler in `run`). When the
/// last sign-in ends and the panel is open without the focus, nothing would close it any more, so it
/// hides here, as a menu the user has left.
pub(crate) fn hide_unfocused_panel(app: &AppHandle) {
    if app
        .try_state::<Arc<Signins>>()
        .is_some_and(|signins| signins.any_running())
    {
        return;
    }
    if let Some(panel) = app.get_webview_window(PANEL)
        && panel.is_visible().unwrap_or(false)
        && !panel.is_focused().unwrap_or(true)
    {
        let _ = panel.hide();
    }
}

/// The user left the open panel (it lost the focus, or they clicked outside EB MCP): it hides, as a menu does. Not
/// during a sign-in, which takes the focus itself; `hide_unfocused_panel` closes it when that sign-in ends. The moment
/// is kept, so the tray click that caused it does not open the panel again (`PANEL_REOPEN_GUARD`).
fn hide_left_panel(app: &AppHandle) {
    let Some(panel) = app.get_webview_window(PANEL) else {
        return;
    };
    if app
        .try_state::<Arc<Signins>>()
        .is_some_and(|signins| signins.any_running())
        || !panel.is_visible().unwrap_or(false)
    {
        return;
    }
    let _ = panel.hide();
    if let Some(hidden) = app.try_state::<PanelHidden>() {
        *hidden.0.lock().unwrap() = Some(Instant::now());
    }
}

/// Mouse clicks outside EB MCP, which macOS reports to an app that asks for them.
#[cfg(target_os = "macos")]
mod outside_clicks {
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};

    /// `NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown`.
    const MOUSE_DOWN: u64 = (1 << 1) | (1 << 3) | (1 << 25);

    /// Calls `on_click`, on the main thread, for every mouse button pressed in another app, on the desktop or in the
    /// menu bar, for as long as the app runs. Clicks in EB MCP's own windows and on its own menu-bar icon are not
    /// reported: a global monitor only sees events meant for others. Mouse events need no permission from the user.
    pub fn watch(on_click: impl Fn() + 'static) {
        let Some(events) = AnyClass::get(c"NSEvent") else {
            return;
        };
        let handler = RcBlock::new(move |_event: NonNull<AnyObject>| on_click());
        // SAFETY: +addGlobalMonitorForEventsMatchingMask:handler: takes an NSEventMask (an unsigned 64-bit integer)
        // and a block that gets the NSEvent and returns nothing; AppKit copies the block. It returns the monitor
        // object, or nil.
        let monitor: Option<Retained<AnyObject>> = unsafe {
            msg_send![events, addGlobalMonitorForEventsMatchingMask: MOUSE_DOWN, handler: &*handler]
        };
        match monitor {
            // Never removed: the panel can open at any moment until the app quits.
            Some(monitor) => std::mem::forget(monitor),
            None => log::warn!(
                "no monitor for clicks outside EB MCP; the panel closes on focus loss only"
            ),
        }
    }
}

/// Saving checks the account right away by signing in once through e-Boekhouden's API (signin.rs).
#[tauri::command]
fn account_add(
    service: Shared<'_, Service>,
    input: AccountInput,
    password: Option<String>,
) -> Result<Account, String> {
    service.account_add(input, password)
}

/// `before` is what the window had when it opened: only what is another than that is changed. A new password is optional: empty keeps the
/// one in the store.
#[tauri::command]
fn account_update(
    service: Shared<'_, Service>,
    id: Uuid,
    before: AccountInput,
    input: AccountInput,
    password: Option<String>,
) -> Result<Account, String> {
    service.account_update(id, before, input, password)
}

#[tauri::command]
fn account_remove(service: Shared<'_, Service>, id: Uuid) -> Result<(), String> {
    service.account_remove(id)
}

/// The changes AI clients asked for that wait for the user's approval, oldest first.
#[tauri::command]
fn approvals_list(service: Shared<'_, Service>) -> Vec<approvals::Proposal> {
    service.approvals_list()
}

/// The user's answer to one of them.
#[tauri::command]
fn approval_decide(
    service: Shared<'_, Service>,
    id: u64,
    approve: bool,
    revision: Option<u64>,
) -> Result<(), String> {
    service.approval_decide(id, approve, revision)
}

/// Akkoord, "Terug naar de AI-client": a waiting proposal goes back with a remark.
#[tauri::command]
fn approval_return(service: Shared<'_, Service>, id: u64, remark: String) -> Result<(), String> {
    service.approval_return(id, &remark)
}

/// Akkoord, the sheet "Afschrift controleren".
#[tauri::command]
fn approval_statement(service: Shared<'_, Service>, id: u64) -> Result<statement::View, String> {
    service.approval_statement(id)
}

/// One change on that sheet.
#[tauri::command]
fn approval_statement_edit(
    service: Shared<'_, Service>,
    id: u64,
    edit: statement::Edit,
) -> Result<statement::View, String> {
    service.approval_statement_edit(id, edit)
}

/// One answer for several proposals: exactly the ids the user saw, and the revision of each in the same order.
#[tauri::command]
fn approvals_decide_all(
    service: Shared<'_, Service>,
    ids: Vec<u64>,
    revisions: Option<Vec<u64>>,
    approve: bool,
) -> approvals::DecideAll {
    let revisions = revisions.unwrap_or_default();
    let shown: Vec<(u64, Option<u64>)> = ids
        .iter()
        .enumerate()
        .map(|(at, id)| (*id, revisions.get(at).copied()))
        .collect();
    service.approvals_decide_all(&shown, approve)
}

/// What AI clients changed or asked to change, newest first, without the technical data.
#[tauri::command]
fn approvals_history(service: Shared<'_, Service>, limit: Option<usize>) -> Vec<approvals::Record> {
    service.approvals_history(limit)
}

/// Akkoord: the file a waiting proposal sends along, for its preview.
#[tauri::command]
fn approval_file(service: Shared<'_, Service>, id: u64) -> Result<approvals::FilePreview, String> {
    service.approval_file(id)
}

/// Akkoord: opens the file of a waiting proposal in its own app (Voorvertoning, the PDF reader), or shows it in
/// Finder or Explorer with `reveal`. Which files may be opened is the service's to say.
#[tauri::command]
fn approval_file_open(
    app: AppHandle,
    service: Shared<'_, Service>,
    id: u64,
    reveal: bool,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = service.approval_file_path(id, reveal)?;
    if reveal {
        app.opener().reveal_item_in_dir(&path)
    } else {
        app.opener().open_path(path.to_string_lossy(), None::<&str>)
    }
    .map_err(|e| e.to_string())
}

/// One proposal with its technical data: the tool's arguments, the request body and the result.
#[tauri::command]
fn approval_get(service: Shared<'_, Service>, id: u64) -> Result<approvals::Detail, String> {
    service.approval_get(id)
}

/// The whole approval history with its technical data, as one gzip file. Returns its absolute path.
#[tauri::command]
async fn approvals_export(service: Shared<'_, Service>) -> Result<String, String> {
    let path = service.approvals_export().await?;
    Ok(path.to_string_lossy().into_owned())
}

/// Leegmaken: the history of approvals, on the disk as well. How many went.
#[tauri::command]
async fn approvals_clear(service: Shared<'_, Service>) -> Result<usize, String> {
    service.approvals_clear().await
}

/// The user looked in e-Boekhouden what became of a change with an unknown outcome.
#[tauri::command]
fn approval_settle(service: Shared<'_, Service>, id: u64) -> Result<(), String> {
    service.approval_settle(id)
}

/// What the user has to know before old contents go for the first time; nothing once that began.
#[tauri::command]
fn forgetting_notice(service: Shared<'_, Service>) -> Option<String> {
    service.forgetting_notice()
}

#[tauri::command]
fn signin_start(service: Shared<'_, Service>, id: Uuid) {
    service.sign_in(id);
}

/// Alles inloggen: starts a sign-in for every account without a session that stands.
#[tauri::command]
fn signin_all(service: Shared<'_, Service>) -> Vec<Uuid> {
    service.sign_in_all()
}

/// Instellingen › Diagnose: the last sign-ins, step by step, without passwords, codes or cookies.
#[tauri::command]
fn signin_traces(service: Shared<'_, Service>) -> Vec<signin::Trace> {
    service.signin_traces()
}

/// Opens the folder with EB MCP's log files in Finder or Explorer.
#[tauri::command]
fn open_log_dir(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dir = app.path().app_log_dir().map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn signin_cancel(service: Shared<'_, Service>, id: Uuid) {
    service.signin_cancel(id);
}

#[tauri::command]
fn signin_code(service: Shared<'_, Service>, id: Uuid, code: String) -> Result<(), String> {
    service.signin_code(id, code)
}

#[tauri::command]
fn sign_out(service: Shared<'_, Service>, id: Uuid) {
    service.sign_out(id);
}

#[tauri::command]
fn sign_out_all(service: Shared<'_, Service>) {
    service.sign_out_all();
}

/// The request log, newest first and without bodies.
#[tauri::command]
fn log_list(service: Shared<'_, Service>) -> Vec<reqlog::Entry> {
    service.log_list()
}

/// One entry with its request and response, already masked.
#[tauri::command]
fn log_get(service: Shared<'_, Service>, id: u64) -> Option<reqlog::Entry> {
    service.log_get(id)
}

/// Leegmaken empties the log on disk too.
#[tauri::command]
async fn log_clear(service: Shared<'_, Service>) -> Result<(), String> {
    service.log_clear().await
}

/// The main window's page with the proposals (src/router.ts).
const APPROVALS_ROUTE: &str = "/akkoord";

/// Where each notification of this run leads, by the id it was shown with, so a click on an older one opens
/// its own proposal and not that of the newest. Only the last few are kept; a click the system reports
/// without its notification, or on one that is no longer kept, leads to the Akkoord page with all that wait.
#[derive(Default)]
struct NotificationRoutes {
    next: i32,
    routes: std::collections::VecDeque<(i32, String)>,
}

impl NotificationRoutes {
    const KEPT: usize = 32;

    /// Keeps the route of a notification that is about to show and gives the id to show it with.
    fn add(&mut self, route: String) -> i32 {
        self.next = self.next.checked_add(1).unwrap_or(1);
        if self.routes.len() == Self::KEPT {
            self.routes.pop_front();
        }
        self.routes.push_back((self.next, route));
        self.next
    }

    /// The route of the notification with this id.
    fn route(&self, id: Option<i32>) -> String {
        id.and_then(|id| self.routes.iter().find(|(kept, _)| *kept == id))
            .map_or_else(|| APPROVALS_ROUTE.to_owned(), |(_, route)| route.clone())
    }
}

/// Where a click on the notification for `fresh` leads: the proposal itself when there is one, else the
/// Akkoord page with all that wait.
fn notification_route(fresh: &[approvals::Proposal]) -> String {
    match fresh {
        [one] => format!("{APPROVALS_ROUTE}?open={}", one.id),
        _ => APPROVALS_ROUTE.to_owned(),
    }
}

/// Whether one of EB MCP's windows has the focus: then the user sees the proposal in the app already.
fn any_window_focused(app: &AppHandle) -> bool {
    [MAIN, PANEL].into_iter().any(|label| {
        app.get_webview_window(label)
            .is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false))
    })
}

/// A system notification for proposals that came up. When notifications are not allowed or not available,
/// nothing happens: the count in the menu bar and the app itself show what waits.
fn notify_waiting(app: &AppHandle, fresh: &[approvals::Proposal], id: i32) {
    use tauri::plugin::PermissionState;
    use tauri_plugin_notification::NotificationExt;
    let notification = app.notification();
    let allowed = match notification.permission_state() {
        Ok(PermissionState::Granted) => true,
        Ok(PermissionState::Prompt | PermissionState::PromptWithRationale) => matches!(
            notification.request_permission(),
            Ok(PermissionState::Granted)
        ),
        Ok(PermissionState::Denied) | Err(_) => false,
    };
    if !allowed {
        log::info!("no notification for a waiting change: notifications are not allowed");
        return;
    }
    let (title, body) = service::notification_text(fresh);
    if let Err(e) = notification.builder().id(id).title(title).body(body).show() {
        log::info!("no notification for a waiting change: {e}");
    }
}

/// A debug export of the request log for a bug report. Returns its absolute path.
#[tauri::command]
async fn log_export(service: Shared<'_, Service>) -> Result<String, String> {
    let path = service.log_export().await?;
    Ok(path.to_string_lossy().into_owned())
}

/// Shows an export from `log_export` or `approvals_export` in Finder or Explorer. Only those files: any other
/// path is refused.
#[tauri::command]
fn log_export_reveal(
    app: AppHandle,
    service: Shared<'_, Service>,
    path: String,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = service.export_path(&path)?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| format!("Het exportbestand kon niet worden getoond: {e}"))
}

#[tauri::command]
fn stats(service: Shared<'_, Service>, since: Option<u64>) -> reqlog::StatsView {
    service.stats(since)
}

/// The full token, only when the user asks to see or copy it.
#[tauri::command]
fn token_reveal(service: Shared<'_, Service>) -> String {
    service.token_reveal()
}

/// A new token; linked clients then need their file written again.
#[tauri::command]
fn token_renew(service: Shared<'_, Service>) -> Result<String, String> {
    service.token_renew()
}

#[tauri::command]
fn clients_status(service: Shared<'_, Service>) -> Vec<connect::ClientStatus> {
    service.clients_status()
}

#[tauri::command]
fn connect_preview(
    service: Shared<'_, Service>,
    client: connect::Client,
) -> Result<connect::Preview, String> {
    service.connect_preview(client)
}

#[tauri::command]
fn connect_link(service: Shared<'_, Service>, client: connect::Client) -> Result<(), String> {
    service.connect_link(client)
}

#[tauri::command]
fn connect_unlink(service: Shared<'_, Service>, client: connect::Client) -> Result<(), String> {
    service.connect_unlink(client)
}

/// Settings to paste into any other MCP client that speaks HTTP. Contains the token: only on request.
#[tauri::command]
fn other_client_settings(service: Shared<'_, Service>) -> String {
    service.other_client_settings()
}

/// Before restarting into an update: refuse new tool calls, wait for the running ones, then sign every session
/// out. `false` puts things back when the user chose to wait.
#[tauri::command]
async fn prepare_update_restart(service: Shared<'_, Service>, ready: bool) -> Result<(), String> {
    service.prepare_update_restart(ready).await;
    Ok(())
}

#[tauri::command]
fn running_calls(service: Shared<'_, Service>) -> usize {
    service.running_calls()
}

/// The page knows whether an update waits for the user (updates.ts); the menu-bar icon shows it.
#[tauri::command]
fn tray_update_waiting(
    waiting: bool,
    state: Shared<'_, tray::UpdateWaiting>,
    service: Shared<'_, Service>,
) {
    state.set(waiting);
    // Any event makes the icon read the state again.
    service.poke();
}

#[tauri::command]
fn settings_get(service: Shared<'_, Service>) -> Settings {
    service.settings_get()
}

#[tauri::command]
fn settings_set(
    app: AppHandle,
    service: Shared<'_, Service>,
    value: Settings,
) -> Result<(), String> {
    let (appearance, dock) = (value.appearance, value.show_in_dock);
    let before = service.settings_set(value)?;
    // Only what changed: setting the Dock policy deactivates the app and brings the window back
    // (apply_dock), which should not happen when only the idle time changed.
    if appearance != before.appearance {
        apply_appearance(&app, appearance);
    }
    if dock != before.show_in_dock {
        apply_dock(&app, dock);
    }
    Ok(())
}

/// macOS: with the Dock icon EB MCP is a regular app (Dock, Cmd+Tab); without it only the menu-bar
/// icon shows. Either way it keeps running in the background when its window is closed.
fn apply_dock(app: &AppHandle, show: bool) {
    #[cfg(target_os = "macos")]
    {
        let policy = if show {
            tauri::ActivationPolicy::Regular
        } else {
            tauri::ActivationPolicy::Accessory
        };
        let _ = app.set_activation_policy(policy);
        // Changing the policy deactivates the app and sends the window behind the others, which looks like
        // it closed. Once macOS has applied it, the window that was open comes back to the front.
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _ = handle.show();
            refocus_main(&handle);
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, show);
}

/// Started by the login item: stay in the menu bar instead of opening the window.
const AUTOSTART_ARG: &str = "--autostart";

#[tauri::command]
fn autostart_get(app: AppHandle) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn autostart_set(app: AppHandle, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    if enabled {
        manager.enable()
    } else {
        manager.disable()
    }
    .map_err(|e| format!("Openen bij inloggen lukte niet: {e}"))?;
    manager.is_enabled().map_err(|e| e.to_string())
}

/// Sets EB MCP's windows (main and panel) to light, dark or the system's choice; the pages
/// follow through prefers-color-scheme.
fn apply_appearance(app: &AppHandle, appearance: settings::Appearance) {
    let theme = match appearance {
        settings::Appearance::System => None,
        settings::Appearance::Light => Some(tauri::Theme::Light),
        settings::Appearance::Dark => Some(tauri::Theme::Dark),
    };
    for label in [MAIN, PANEL] {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.set_theme(theme);
        }
    }
}

/// For a sign-in that stopped at a step EB MCP does not know: the user goes on in their own browser.
#[tauri::command]
fn open_eboekhouden(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(links::LOGIN_URL, None::<&str>)
        .map_err(|e| e.to_string())
}

/// The 1Password CLI's install guide, for the picker when `op` is missing.
#[tauri::command]
fn open_op_install(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(links::OP_CLI_INSTALL, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_main(app: AppHandle, route: Option<String>) {
    if let Some(panel) = app.get_webview_window(PANEL) {
        let _ = panel.hide();
    }
    if let Some(main) = app.get_webview_window(MAIN) {
        let _ = main.show();
        let _ = main.set_focus();
        if let Some(route) = route {
            let _ = main.eval(format!(
                "window.location.hash = {}",
                serde_json::to_string(&route).unwrap_or_default()
            ));
        }
    }
}

/// Quitting signs every session out at e-Boekhouden first.
#[tauri::command]
async fn quit(app: AppHandle, service: Shared<'_, Service>) -> Result<(), String> {
    quit_now(&app, service.inner()).await;
    Ok(())
}

/// Signs every session out and saves the request log, then quits.
async fn quit_now(app: &AppHandle, service: &Arc<Service>) {
    service.shut_down().await;
    app.exit(0);
}

/// Sent to the main window when Stop EB MCP (Cmd+Q) is chosen while AI calls still run; it asks first.
#[cfg(target_os = "macos")]
const QUIT_REQUESTED: &str = "quit-requested";

/// The macOS menu bar, as every Mac app has it, with the app's own parts in it: the pages under Weergave
/// (Cmd+1 to Cmd+5), the accounts' actions under Archief, the usual Edit menu (copy and paste in fields need
/// it), a Window menu and Help. Every item does what a button in the app does; none is the only way to it.
#[cfg(target_os = "macos")]
fn build_menu(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
    let sep = || PredefinedMenuItem::separator(app);
    let item =
        |id: &str, text: &str, keys: Option<&str>| MenuItem::with_id(app, id, text, true, keys);
    let about = AboutMetadata {
        name: Some("EB MCP".into()),
        comments: Some("e-Boekhouden MCP: je boekhouding voor AI-clients.".into()),
        website: Some(WEBSITE.into()),
        ..Default::default()
    };
    let app_menu = Submenu::with_items(
        app,
        "EB MCP",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("Over EB MCP"), Some(about))?,
            &item(MENU_UPDATES, "Zoek naar updates…", None)?,
            &sep()?,
            &item(MENU_SETTINGS, "Instellingen…", Some("CmdOrCtrl+,"))?,
            &sep()?,
            &PredefinedMenuItem::services(app, Some("Voorzieningen"))?,
            &sep()?,
            &PredefinedMenuItem::hide(app, Some("Verberg EB MCP"))?,
            &PredefinedMenuItem::hide_others(app, Some("Verberg andere"))?,
            &PredefinedMenuItem::show_all(app, Some("Toon alles"))?,
            &sep()?,
            &item(MENU_QUIT, "Stop EB MCP", Some("CmdOrCtrl+Q"))?,
        ],
    )?;
    let file_menu = Submenu::with_items(
        app,
        "Archief",
        true,
        &[
            &item(MENU_ADD_ACCOUNT, "Account toevoegen…", Some("CmdOrCtrl+N"))?,
            &sep()?,
            &item(
                MENU_SIGN_IN_ALL,
                "Alles inloggen",
                Some("CmdOrCtrl+Shift+I"),
            )?,
            &item(
                MENU_SIGN_OUT_ALL,
                "Alles uitloggen",
                Some("CmdOrCtrl+Shift+U"),
            )?,
            &sep()?,
            &item(MENU_OPEN_EB, "Open e-Boekhouden", Some("CmdOrCtrl+Shift+O"))?,
            &sep()?,
            &item(MENU_SETTINGS_FILE, "Instellingen…", None)?,
            &item(MENU_UPDATES_FILE, "Zoek naar updates…", None)?,
            &sep()?,
            &PredefinedMenuItem::close_window(app, Some("Sluit venster"))?,
        ],
    )?;
    let edit_menu = Submenu::with_items(
        app,
        "Wijzig",
        true,
        &[
            &PredefinedMenuItem::undo(app, Some("Herstel"))?,
            &PredefinedMenuItem::redo(app, Some("Opnieuw"))?,
            &sep()?,
            &PredefinedMenuItem::cut(app, Some("Knip"))?,
            &PredefinedMenuItem::copy(app, Some("Kopieer"))?,
            &PredefinedMenuItem::paste(app, Some("Plak"))?,
            &PredefinedMenuItem::select_all(app, Some("Selecteer alles"))?,
        ],
    )?;
    let pages: Vec<MenuItem<tauri::Wry>> = MENU_PAGES
        .iter()
        .enumerate()
        .map(|(i, (id, text, _))| item(id, text, Some(&format!("CmdOrCtrl+{}", i + 1))))
        .collect::<tauri::Result<_>>()?;
    let view_menu = Submenu::with_id(app, "view", "Weergave", true)?;
    for page in &pages {
        view_menu.append(page)?;
    }
    view_menu.append_items(&[
        &sep()?,
        &item(
            MENU_SIDEBAR,
            "Zijbalk tonen of verbergen",
            Some("Ctrl+Cmd+S"),
        )?,
        &sep()?,
        &PredefinedMenuItem::fullscreen(app, Some("Schermvullende weergave"))?,
    ])?;
    let window_menu = Submenu::with_items(
        app,
        "Venster",
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some("Minimaliseer"))?,
            &PredefinedMenuItem::maximize(app, Some("Zoom"))?,
            &sep()?,
            &item(MENU_MAIN_WINDOW, "EB MCP", Some("CmdOrCtrl+0"))?,
            &sep()?,
            &PredefinedMenuItem::bring_all_to_front(app, Some("Alles op voorgrond"))?,
        ],
    )?;
    let help_menu = Submenu::with_items(
        app,
        "Help",
        true,
        &[
            &item(MENU_HELP_SITE, "Website van EB MCP", None)?,
            &item(MENU_HELP_SOURCE, "EB MCP op GitHub", None)?,
            &sep()?,
            &item(MENU_HELP_CONNECT, "Een AI-client koppelen…", None)?,
            &item(MENU_HELP_DIAGNOSE, "Diagnose van het inloggen…", None)?,
            &sep()?,
            &item(MENU_HELP_ISSUE, "Meld een probleem…", None)?,
        ],
    )?;
    // macOS adds its own items to these two: the open windows under Venster, the search field under Help.
    window_menu.set_as_windows_menu_for_nsapp()?;
    help_menu.set_as_help_menu_for_nsapp()?;
    app.set_menu(Menu::with_items(
        app,
        &[
            &app_menu,
            &file_menu,
            &edit_menu,
            &view_menu,
            &window_menu,
            &help_menu,
        ],
    )?)?;
    app.on_menu_event(|app, event| {
        let id = event.id().as_ref();
        let open_url = |url: &str| {
            use tauri_plugin_opener::OpenerExt;
            let _ = app.opener().open_url(url, None::<&str>);
        };
        match menu_action(id) {
            MenuAction::Page(route) => open_main(app.clone(), Some(route.into())),
            MenuAction::MainWindow => open_main(app.clone(), None),
            MenuAction::Updates => updates::check_for_updates_natively(app.clone()),
            MenuAction::SignInAll => {
                // On the Accounts page, where each sign-in shows how it goes.
                open_main(app.clone(), Some("/accounts".into()));
                app.state::<Arc<Service>>().sign_in_all();
            }
            MenuAction::SignOutAll => {
                app.state::<Arc<Service>>()
                    .state
                    .sign_out_all("Alles uitloggen gekozen (menu)");
            }
            MenuAction::ToggleSidebar => {
                open_main(app.clone(), None);
                let _ = app.emit_to(MAIN, MENU_EVENT, MENU_SIDEBAR);
            }
            MenuAction::Url(url) => open_url(url),
            MenuAction::Quit => {
                let service = app.state::<Arc<Service>>();
                let state = &service.state;
                // Calls that still run would fail, and changes that wait for approval would lapse: ask first.
                if state.log.running() > 0 || state.approvals.count() > 0 {
                    open_main(app.clone(), None);
                    let _ = app.emit_to(MAIN, QUIT_REQUESTED, state.log.running());
                } else {
                    let (app, service) = (app.clone(), Arc::clone(&service));
                    tauri::async_runtime::spawn(async move { quit_now(&app, &service).await });
                }
            }
            MenuAction::None => {}
        }
    });
    Ok(())
}

/// What a menu item does. Apart from the menu itself so it can be checked without a running app.
#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq, Eq)]
enum MenuAction {
    /// Shows the main window on this route.
    Page(&'static str),
    MainWindow,
    Updates,
    SignInAll,
    SignOutAll,
    ToggleSidebar,
    /// Opens this address in the browser.
    Url(&'static str),
    Quit,
    None,
}

#[cfg(target_os = "macos")]
fn menu_action(id: &str) -> MenuAction {
    if let Some((_, _, route)) = MENU_PAGES.iter().find(|(page, _, _)| *page == id) {
        return MenuAction::Page(route);
    }
    match id {
        MENU_SETTINGS | MENU_SETTINGS_FILE | MENU_HELP_DIAGNOSE => {
            MenuAction::Page("/instellingen")
        }
        // The page opens its Account toevoegen sheet for this query (AccountsView).
        MENU_ADD_ACCOUNT => MenuAction::Page("/accounts?nieuw=1"),
        MENU_HELP_CONNECT => MenuAction::Page("/koppelen"),
        MENU_MAIN_WINDOW => MenuAction::MainWindow,
        MENU_UPDATES | MENU_UPDATES_FILE => MenuAction::Updates,
        MENU_SIGN_IN_ALL => MenuAction::SignInAll,
        MENU_SIGN_OUT_ALL => MenuAction::SignOutAll,
        MENU_SIDEBAR => MenuAction::ToggleSidebar,
        MENU_OPEN_EB => MenuAction::Url(links::LOGIN_URL),
        MENU_HELP_SITE => MenuAction::Url(WEBSITE),
        MENU_HELP_SOURCE => MenuAction::Url(SOURCE),
        MENU_HELP_ISSUE => MenuAction::Url(ISSUES),
        MENU_QUIT => MenuAction::Quit,
        _ => MenuAction::None,
    }
}

/// The pages under Weergave, in the sidebar's order: menu id, name and route. Cmd+1 is the first.
#[cfg(target_os = "macos")]
const MENU_PAGES: [(&str, &str, &str); 5] = [
    ("page-dashboard", "Dashboard", "/dashboard"),
    ("page-accounts", "Accounts", "/accounts"),
    ("page-akkoord", "Akkoord", "/akkoord"),
    ("page-verzoeken", "Verzoeken", "/verzoeken"),
    ("page-koppelen", "Koppelen", "/koppelen"),
];
#[cfg(target_os = "macos")]
use links::{ISSUES, SOURCE, WEBSITE};
/// Sent to the main window for a menu item the page itself has to carry out; the payload is the item's id.
#[cfg(target_os = "macos")]
const MENU_EVENT: &str = "menu";
#[cfg(target_os = "macos")]
const MENU_SETTINGS: &str = "settings";
#[cfg(target_os = "macos")]
const MENU_SETTINGS_FILE: &str = "settings-file";
#[cfg(target_os = "macos")]
const MENU_UPDATES: &str = "check-updates";
#[cfg(target_os = "macos")]
const MENU_UPDATES_FILE: &str = "check-updates-file";
#[cfg(target_os = "macos")]
const MENU_QUIT: &str = "quit";
#[cfg(target_os = "macos")]
const MENU_ADD_ACCOUNT: &str = "add-account";
#[cfg(target_os = "macos")]
const MENU_SIGN_IN_ALL: &str = "sign-in-all";
#[cfg(target_os = "macos")]
const MENU_SIGN_OUT_ALL: &str = "sign-out-all";
#[cfg(target_os = "macos")]
const MENU_OPEN_EB: &str = "open-eboekhouden";
#[cfg(target_os = "macos")]
const MENU_SIDEBAR: &str = "toggle-sidebar";
#[cfg(target_os = "macos")]
const MENU_MAIN_WINDOW: &str = "main-window";
#[cfg(target_os = "macos")]
const MENU_HELP_SITE: &str = "help-site";
#[cfg(target_os = "macos")]
const MENU_HELP_SOURCE: &str = "help-source";
#[cfg(target_os = "macos")]
const MENU_HELP_CONNECT: &str = "help-connect";
#[cfg(target_os = "macos")]
const MENU_HELP_DIAGNOSE: &str = "help-diagnose";
#[cfg(target_os = "macos")]
const MENU_HELP_ISSUE: &str = "help-issue";

/// The panel takes the height of its content (PanelView measures it), between limits that keep it
/// on screen. On Windows it opens above the tray, so the bottom edge stays where it is.
#[tauri::command]
fn panel_fit(app: AppHandle, height: f64) {
    let Some(panel) = app.get_webview_window(PANEL) else {
        return;
    };
    let height = height.clamp(PANEL_MIN_HEIGHT, PANEL_MAX_HEIGHT);
    let scale = panel.scale_factor().unwrap_or(1.0);
    let before = panel.outer_size().ok();
    if before.is_some_and(|s| (s.height as f64 - height * scale).abs() < 1.0) {
        return;
    }
    let _ = panel.set_size(tauri::LogicalSize::new(PANEL_WIDTH, height));
    if cfg!(target_os = "windows")
        && let (Some(before), Ok(pos), Ok(after)) =
            (before, panel.outer_position(), panel.outer_size())
    {
        let shift = before.height as i32 - after.height as i32;
        let _ = panel.set_position(PhysicalPosition::new(pos.x, pos.y + shift));
    }
}

const PANEL_WIDTH: f64 = 336.0;
const PANEL_MIN_HEIGHT: f64 = 160.0;
const PANEL_MAX_HEIGHT: f64 = 640.0;
/// Room kept between the panel and the edges of the screen's work area, in logical pixels.
const PANEL_SCREEN_MARGIN: f64 = 8.0;

/// When the panel last hid because it lost the focus. A click on the tray icon takes the focus
/// from the open panel before the click's mouse-up arrives, so that click would open it again.
#[derive(Default)]
struct PanelHidden(Mutex<Option<Instant>>);

/// A tray click this soon after the panel hid on focus loss is the click that hid it.
const PANEL_REOPEN_GUARD: Duration = Duration::from_millis(250);

/// Keeps a span (`start`, `len`) inside an area (`area_start`, `area_len`) with `margin` to spare
/// on both sides. An area too small for it gets the span at its start.
fn clamp_span(start: f64, len: f64, area_start: f64, area_len: f64, margin: f64) -> f64 {
    let (min, max) = (area_start + margin, area_start + area_len - margin - len);
    if max < min {
        min
    } else {
        start.clamp(min, max)
    }
}

/// The work area (without menu bar, Dock or taskbar) of the screen holding a point, in physical
/// pixels: (x, y, width, height).
fn work_area_at(app: &AppHandle, x: f64, y: f64) -> Option<(f64, f64, f64, f64)> {
    let monitor = app.monitor_from_point(x, y).ok().flatten().or_else(|| {
        app.available_monitors().ok()?.into_iter().find(|m| {
            let (pos, size) = (m.position(), m.size());
            x >= f64::from(pos.x)
                && x < f64::from(pos.x) + f64::from(size.width)
                && y >= f64::from(pos.y)
                && y < f64::from(pos.y) + f64::from(size.height)
        })
    })?;
    let area = monitor.work_area();
    Some((
        f64::from(area.position.x),
        f64::from(area.position.y),
        f64::from(area.size.width),
        f64::from(area.size.height),
    ))
}

fn toggle_panel(app: &AppHandle, rect: tauri::Rect) {
    let Some(panel) = app.get_webview_window(PANEL) else {
        return;
    };
    if panel.is_visible().unwrap_or(false) {
        let _ = panel.hide();
        return;
    }
    if let Some(hidden) = app.try_state::<PanelHidden>()
        && hidden
            .0
            .lock()
            .unwrap()
            .take()
            .is_some_and(|at| at.elapsed() < PANEL_REOPEN_GUARD)
    {
        return;
    }
    let scale = panel.scale_factor().unwrap_or(1.0);
    let (pos, size) = (
        rect.position.to_physical::<f64>(scale),
        rect.size.to_physical::<f64>(scale),
    );
    let width = panel
        .outer_size()
        .map(|s| s.width as f64)
        .unwrap_or(336.0 * scale);
    let height = panel
        .outer_size()
        .map(|s| s.height as f64)
        .unwrap_or(540.0 * scale);
    // Centred under the icon on macOS; on Windows the tray sits at the bottom, so open above it.
    let mut x = pos.x + size.width / 2.0 - width / 2.0;
    let mut y = if cfg!(target_os = "windows") {
        pos.y - height - 8.0 * scale
    } else {
        pos.y + size.height + 6.0 * scale
    };
    // An icon near the edge of the screen would put part of the panel off it. On macOS the panel
    // hangs from the menu bar, so only its x moves; the Windows tray can sit on any edge.
    if let Some((area_x, area_y, area_width, area_height)) =
        work_area_at(app, pos.x + size.width / 2.0, pos.y + size.height / 2.0)
    {
        let margin = PANEL_SCREEN_MARGIN * scale;
        x = clamp_span(x, width, area_x, area_width, margin);
        if cfg!(target_os = "windows") {
            y = clamp_span(y, height, area_y, area_height, margin);
        }
    }
    let _ = panel.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    let _ = panel.show();
    let _ = panel.set_focus();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // First, so a second start hands over before anything else sets up: it shows the running
        // app's window and quits.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            open_main(app.clone(), None);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_ARG]),
        ))
        .manage(updates::UpdateListener::default())
        .manage(PanelHidden::default())
        // A new page in the main window does not listen for Sparkle's relaunch question until it says so (updates.rs).
        .on_page_load(|webview, payload| {
            if webview.label() == MAIN && payload.event() == tauri::webview::PageLoadEvent::Started
            {
                webview.state::<updates::UpdateListener>().page_loading();
                // The page that loads reports its own glass shapes; the old page's go.
                if let Some(main) = webview.app_handle().get_webview_window(MAIN) {
                    glass::page_loading(&main);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            server_info,
            panel_fit,
            autostart_get,
            autostart_set,
            accounts_list,
            account_add,
            account_update,
            account_remove,
            signin_start,
            signin_cancel,
            signin_code,
            sign_out,
            sign_out_all,
            settings_get,
            settings_set,
            open_eboekhouden,
            op_items,
            signin_traces,
            signin_all,
            approvals_list,
            approval_decide,
            approval_return,
            approval_statement,
            approval_statement_edit,
            approvals_decide_all,
            approvals_history,
            approval_get,
            approval_file,
            approval_file_open,
            approvals_export,
            approvals_clear,
            approval_settle,
            forgetting_notice,
            open_log_dir,
            open_op_install,
            log_list,
            log_get,
            log_clear,
            log_export,
            log_export_reveal,
            stats,
            token_reveal,
            token_renew,
            clients_status,
            connect_preview,
            connect_link,
            connect_unlink,
            other_client_settings,
            prepare_update_restart,
            running_calls,
            tray_update_waiting,
            startup_notice,
            updates::update_channel,
            updates::check_for_updates_natively,
            updates::update_listening,
            updates::update_relaunch,
            open_main,
            glass::set_glass,
            quit
        ])
        .setup(|app| {
            // macOS updates through Sparkle; Windows through Tauri's updater, only in builds that carry its
            // configuration (release builds, scripts/release-config.mjs).
            #[cfg(target_os = "macos")]
            updates::setup(app);
            #[cfg(not(target_os = "macos"))]
            if app.config().plugins.0.contains_key("updater") {
                app.handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())?;
            }

            let dir = app.path().app_config_dir()?;
            app.manage(Arc::new(Mutex::new(NotificationRoutes::default())));
            // The core opens the stores, starts the MCP server and the loops that save, keep sessions alive and
            // gather new proposals (eb_mcp_core::service). What only windows do stays here.
            let service = Service::start(
                service::Config {
                    dir,
                    downloads: app.path().download_dir().ok(),
                    port: mcp::PORT,
                },
                Arc::new(Windows(app.handle().clone())),
                tauri::async_runtime::handle().inner().clone(),
            )
            .map_err(std::io::Error::other)?;
            let settings = service.settings.clone();
            apply_appearance(app.handle(), settings.get().appearance);
            apply_dock(app.handle(), settings.get().show_in_dock);
            #[cfg(target_os = "macos")]
            build_menu(app)?;
            // macOS 26: real Liquid Glass behind the sidebar card (glass.rs), set up before the window first shows.
            glass::setup(app);
            // The main window starts hidden (tauri.conf.json), so a start by the login item stays
            // in the menu bar without a window flashing up; any other start shows it.
            if !std::env::args().any(|a| a == AUTOSTART_ARG)
                && let Some(main) = app.get_webview_window(MAIN)
            {
                let _ = main.show();
                let _ = main.set_focus();
            }
            let app_state = service.state.clone();
            app.manage(service.clone());
            app.manage(app_state.signins.clone());

            // A click on a notification of a waiting change opens the main window at Akkoord, on the proposal
            // when that notification was about one. An older notification still leads to its own proposal.
            {
                use tauri_plugin_notification::NotificationExt;
                let handle = app.handle().clone();
                let _ = app.notification().on_action(move |performed| {
                    let route = handle
                        .state::<Arc<Mutex<NotificationRoutes>>>()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .route(performed.notification().map(|n| n.id()));
                    open_main(handle.clone(), Some(route));
                });
            }

            // Forward state changes to every window. The app never takes the focus for them: the user answers
            // when it suits them, also when an AI client waits in its call.
            let mut events = app_state.events.subscribe();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let event = match events.recv().await {
                        Ok(event) => event,
                        // Events were dropped while this loop was busy: one of them may have been about
                        // the queue, so the windows catch up as if it was.
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            state::AppEvent::ApprovalsChanged
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    };
                    to_our_windows(&handle, "state", event);
                }
            });

            // macOS: a template image the menu bar colours itself, one per state of the app (tray.rs).
            TrayIconBuilder::with_id(tray::TRAY_ID)
                .icon(tray::first_icon()?)
                .icon_as_template(cfg!(target_os = "macos"))
                .tooltip("EB MCP")
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        rect,
                        ..
                    } = event
                    {
                        toggle_panel(tray.app_handle(), rect);
                    }
                })
                .build(app)?;

            // The icon follows the state of the app from here on: who is signed in, a call that runs, what needs
            // the user.
            let update_waiting = Arc::new(tray::UpdateWaiting::default());
            app.manage(update_waiting.clone());
            let tray_service = service.clone();
            tray::watch(app.handle().clone(), app_state.clone(), move || {
                tray_service.menubar_facts(update_waiting.get())
            });

            // The panel closes when it loses the focus, like a menu. Not during a sign-in: Touch ID
            // and 1Password's prompt take the focus, and the panel shows how the sign-in goes.
            if let Some(panel) = app.get_webview_window(PANEL) {
                let handle = app.handle().clone();
                panel.on_window_event(move |event| {
                    if let WindowEvent::Focused(false) = event {
                        hide_left_panel(&handle);
                    }
                });
            }
            // macOS does not always hand the focus to an app that is not in front (activation is a request since
            // macOS 14), and a panel that never had the focus never loses it. So a click anywhere outside EB MCP
            // closes the panel too, whether it had the focus or not.
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                outside_clicks::watch(move || hide_left_panel(&handle));
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window keeps the app (and the server) running in the menu bar.
            if window.label() == MAIN
                && let WindowEvent::CloseRequested { api, .. } = event
            {
                api.prevent_close();
                let _ = window.hide();
            }
            // A click in the main window leaves the panel too, also when the panel never had the focus to lose.
            if window.label() == MAIN
                && let WindowEvent::Focused(true) = event
            {
                hide_left_panel(window.app_handle());
            }
            if let WindowEvent::ThemeChanged(_) = event {
                glass::theme_changed(window.app_handle(), window.label());
            }
            // Gone for good (the app quits): its glass views are forgotten without touching the window.
            if let WindowEvent::Destroyed = event {
                glass::window_destroyed(window.app_handle(), window.label());
            }
        })
        .build(tauri::generate_context!())
        .expect("EB MCP kon niet starten")
        .run(|app, event| match event {
            // Any other way out (an updater's relaunch, the system ending the app): the request log
            // is saved once more when it changed since the last save.
            tauri::RunEvent::Exit => {
                if let Some(service) = app.try_state::<Arc<Service>>() {
                    service.save_at_exit();
                }
            }
            // A click on the Dock icon (when it shows) opens the window again.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } => open_main(app.clone(), None),
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal(id: u64, title: &str) -> approvals::Proposal {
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
            title: title.into(),
            lines: Vec::new(),
            danger: false,
            asked_at: 1,
            file: None,
            statement: None,
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn every_menu_item_leads_somewhere_and_the_pages_follow_the_sidebar() {
        // The pages in the sidebar's order, each on its own route.
        let routes: Vec<&str> = MENU_PAGES.iter().map(|(_, _, route)| *route).collect();
        assert_eq!(
            routes,
            [
                "/dashboard",
                "/accounts",
                "/akkoord",
                "/verzoeken",
                "/koppelen"
            ]
        );
        for (id, _, route) in MENU_PAGES {
            assert_eq!(menu_action(id), MenuAction::Page(route));
        }
        // Every item of our own has an action, and no two share an id.
        let ours = [
            MENU_SETTINGS,
            MENU_SETTINGS_FILE,
            MENU_UPDATES,
            MENU_UPDATES_FILE,
            MENU_QUIT,
            MENU_ADD_ACCOUNT,
            MENU_SIGN_IN_ALL,
            MENU_SIGN_OUT_ALL,
            MENU_OPEN_EB,
            MENU_SIDEBAR,
            MENU_MAIN_WINDOW,
            MENU_HELP_SITE,
            MENU_HELP_SOURCE,
            MENU_HELP_CONNECT,
            MENU_HELP_DIAGNOSE,
            MENU_HELP_ISSUE,
        ];
        let mut ids: Vec<&str> = ours
            .iter()
            .copied()
            .chain(MENU_PAGES.iter().map(|(id, _, _)| *id))
            .collect();
        for id in &ids {
            assert_ne!(menu_action(id), MenuAction::None, "{id}");
        }
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
        // What matters most: the right thing behind the items that act.
        assert_eq!(menu_action(MENU_SIGN_IN_ALL), MenuAction::SignInAll);
        assert_eq!(menu_action(MENU_SIGN_OUT_ALL), MenuAction::SignOutAll);
        assert_eq!(menu_action(MENU_QUIT), MenuAction::Quit);
        assert_eq!(
            menu_action(MENU_ADD_ACCOUNT),
            MenuAction::Page("/accounts?nieuw=1")
        );
        assert_eq!(
            menu_action(MENU_OPEN_EB),
            MenuAction::Url(signin::LOGIN_URL)
        );
        // Only our own site, the project and e-Boekhouden's sign-in page are ever opened.
        for id in ours {
            if let MenuAction::Url(url) = menu_action(id) {
                assert!(
                    url.starts_with("https://sherin.dev/")
                        || url.starts_with("https://github.com/SherinBloemendaal/eboekhouden-mcp")
                        || url == signin::LOGIN_URL,
                    "{url}"
                );
            }
        }
        // An id the menu does not know (a predefined item) does nothing here.
        assert_eq!(menu_action("copy"), MenuAction::None);
    }

    #[test]
    fn the_window_does_not_come_forward_over_an_app_the_user_went_to() {
        assert!(stays_behind(Some("com.apple.Safari")));
        assert!(stays_behind(Some("com.anthropic.claudefordesktop")));
        for ours in [
            "dev.sherin.ebmcp",
            "com.1password.1password",
            "com.apple.SecurityAgent",
            "com.apple.LocalAuthentication.UIAgent",
        ] {
            assert!(!stays_behind(Some(ours)), "{ours}");
        }
        assert!(!stays_behind(None));
    }

    #[test]
    fn a_click_on_a_notification_opens_its_own_proposal() {
        let one = [proposal(8, "Derde")];
        let many: Vec<_> = (10..15).map(|n| proposal(n, &format!("Nr {n}"))).collect();
        // A click opens the one proposal, or the page with all of them.
        assert_eq!(notification_route(&one), "/akkoord?open=8");
        assert_eq!(notification_route(&many), "/akkoord");
        // Each notification keeps its own route: a click on an older one opens its own proposal.
        let mut routes = NotificationRoutes::default();
        let first = routes.add("/akkoord?open=8".into());
        let second = routes.add("/akkoord?open=9".into());
        assert_ne!(first, second);
        assert_eq!(routes.route(Some(first)), "/akkoord?open=8");
        assert_eq!(routes.route(Some(second)), "/akkoord?open=9");
        // A click without its notification, or on one long gone, opens the page with all that wait.
        assert_eq!(routes.route(None), "/akkoord");
        assert_eq!(routes.route(Some(999)), "/akkoord");
        for n in 0..NotificationRoutes::KEPT {
            routes.add(format!("/akkoord?open={}", 100 + n));
        }
        assert_eq!(routes.route(Some(first)), "/akkoord");
        assert_eq!(routes.routes.len(), NotificationRoutes::KEPT);
    }

    #[test]
    fn the_panel_stays_on_the_screen() {
        // A 2560 px wide work area starting at 0, 672 px panel, 16 px margin.
        let clamp = |x| clamp_span(x, 672.0, 0.0, 2560.0, 16.0);
        assert_eq!(clamp(1000.0), 1000.0, "room enough: unchanged");
        assert_eq!(clamp(2300.0), 2560.0 - 16.0 - 672.0, "near the right edge");
        assert_eq!(clamp(-40.0), 16.0, "near the left edge");
        // A second screen to the left of the main one has a negative origin.
        assert_eq!(clamp_span(-100.0, 672.0, -1920.0, 1920.0, 16.0), -688.0);
        // An area narrower than the panel keeps its start.
        assert_eq!(clamp_span(50.0, 672.0, 0.0, 600.0, 16.0), 16.0);
    }
}
