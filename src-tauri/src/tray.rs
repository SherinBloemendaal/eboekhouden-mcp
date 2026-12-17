//! What the menu-bar icon shows: one picture per state of EB MCP, so a glance tells whether anyone is signed in, an
//! AI client is at work or something needs the user.
//!
//! On macOS the pictures are template images (`icons/tray*.svg`, rendered by `scripts/build-icons.sh`): one colour,
//! which the menu bar tints itself, so the states differ in shape and never in colour. Windows has no template
//! images and keeps the coloured app icon; there, as everywhere, the tooltip names the state.
//!
//! `watch` follows the app's events and draws the icon again whenever the state changed. Which state wins, the
//! count of changes that wait next to the icon and the tooltip are the core's (`eb_mcp_core::menubar`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use eb_mcp_core::menubar::{Facts, Smoother, State, badge, tooltip};
use tauri::AppHandle;

use crate::state::AppState;

pub const TRAY_ID: &str = "eb-mcp";

/// The template image of this state. `frame` picks the frame of the three dots while busy.
#[cfg(target_os = "macos")]
fn image(state: State, frame: usize) -> &'static [u8] {
    match state {
        State::Stopped => include_bytes!("../icons/tray-gestopt@2x.png"),
        State::Attention => include_bytes!("../icons/tray-aandacht@2x.png"),
        State::SigningIn => include_bytes!("../icons/tray-inloggen@2x.png"),
        State::Busy => match frame % 3 {
            0 => include_bytes!("../icons/tray-bezig-1@2x.png"),
            1 => include_bytes!("../icons/tray-bezig-2@2x.png"),
            _ => include_bytes!("../icons/tray-bezig-3@2x.png"),
        },
        State::Update => include_bytes!("../icons/tray-update@2x.png"),
        State::SignedIn => include_bytes!("../icons/tray-ingelogd@2x.png"),
        State::SignedOut => include_bytes!("../icons/tray@2x.png"),
    }
}

/// The icon the menu bar starts with, before the first state is read.
pub fn first_icon() -> tauri::Result<tauri::image::Image<'static>> {
    #[cfg(target_os = "macos")]
    let bytes: &[u8] = include_bytes!("../icons/tray@2x.png");
    // Windows has no template icons and the taskbar can be light or dark, so it gets the coloured app icon.
    #[cfg(not(target_os = "macos"))]
    let bytes: &[u8] = include_bytes!("../icons/32x32.png");
    tauri::image::Image::from_bytes(bytes)
}

/// What the page told the app about an update that waits (`tray_update_waiting`): only the page knows.
#[derive(Default)]
pub struct UpdateWaiting(AtomicBool);

impl UpdateWaiting {
    pub fn set(&self, waiting: bool) {
        self.0.store(waiting, Ordering::Relaxed);
    }

    pub fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// What stands in the menu bar right now, so it is only drawn again when it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    state: State,
    frame: usize,
    title: Option<String>,
    tooltip: String,
}

fn draw(app: &AppHandle, shown: &Shown, icon_changed: bool) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        if icon_changed {
            match tauri::image::Image::from_bytes(image(shown.state, shown.frame)) {
                Ok(image) => {
                    let _ = tray.set_icon(Some(image));
                    // A new image is not a template by itself: without this the menu bar would not tint it.
                    let _ = tray.set_icon_as_template(true);
                }
                Err(e) => log::warn!("menu-bar icon not drawn: {e}"),
            }
        }
        let _ = tray.set_title(shown.title.clone());
    }
    #[cfg(not(target_os = "macos"))]
    let _ = icon_changed;
    let _ = tray.set_tooltip(Some(shown.tooltip.clone()));
}

/// Follows the app for as long as it runs and keeps the menu-bar icon in step. `facts` reads what the app knows.
pub fn watch(app: AppHandle, app_state: Arc<AppState>, facts: impl Fn() -> Facts + Send + 'static) {
    let mut events = app_state.events.subscribe();
    tauri::async_runtime::spawn(async move {
        let mut shown: Option<Shown> = None;
        let mut smoother = Smoother::default();
        loop {
            let now = facts();
            let state = smoother.state(&now, Instant::now());
            let frame = smoother.frame();
            let waiting = app_state.approvals.count();
            let next = Shown {
                state,
                frame,
                title: badge(waiting),
                tooltip: tooltip(state, &now, waiting),
            };
            if shown.as_ref() != Some(&next) {
                let icon_changed = shown
                    .as_ref()
                    .is_none_or(|was| was.state != next.state || was.frame != next.frame);
                let (handle, drawing) = (app.clone(), next.clone());
                // The menu bar is AppKit's: it is only touched on the main thread.
                let _ = app.run_on_main_thread(move || draw(&handle, &drawing, icon_changed));
                shown = Some(next);
            }
            match tokio::time::timeout(Smoother::pause(state), events.recv()).await {
                // The pause ran out: the next frame of the dots, or the quiet check.
                Err(_) => smoother.tick(state),
                Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => break,
                // An event, or events that were dropped: read the state again.
                Ok(_) => {}
            }
        }
    });
}

// The pictures are only read as images on macOS, so elsewhere this module would be an empty one with an unused import.
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn every_state_has_a_picture_that_reads_as_an_image() {
        let states = [
            State::Stopped,
            State::Attention,
            State::SigningIn,
            State::Busy,
            State::Update,
            State::SignedIn,
            State::SignedOut,
        ];
        for state in states {
            for frame in 0..3 {
                let image = tauri::image::Image::from_bytes(image(state, frame)).unwrap();
                assert_eq!((image.width(), image.height()), (36, 36), "{state:?}");
            }
        }
        // The three frames of the dots differ, or nothing would move.
        assert_ne!(image(State::Busy, 0), image(State::Busy, 1));
        assert_ne!(image(State::Busy, 1), image(State::Busy, 2));
    }
}
