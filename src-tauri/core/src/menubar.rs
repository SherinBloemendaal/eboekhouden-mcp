//! What the menu-bar icon shows, whatever draws it: one state of EB MCP, so a glance tells whether anyone is signed
//! in, an AI client is at work or something needs the user, with the count of changes that wait next to it and a
//! tooltip that names both. The shells draw the pictures (the Tauri app's `tray.rs`, the native macOS app).

use std::time::{Duration, Instant};

/// How long one frame of the three dots stands while an AI client is at work.
pub const FRAME: Duration = Duration::from_millis(400);
/// The dots stay at least this long, so a call that takes a moment does not make the icon flicker.
pub const BUSY_AT_LEAST: Duration = Duration::from_secs(1);
/// With nothing moving, the state is still read again this often: a sign-in that starts or ends sends no event of
/// the kind `watch` listens to.
pub const QUIET_CHECK: Duration = Duration::from_secs(2);

/// What the app knows that the icon can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Facts {
    /// The MCP server does not run (its port is taken, or its token could not be read).
    pub server_stopped: bool,
    /// A session that e-Boekhouden no longer knows.
    pub session_expired: bool,
    /// A sign-in runs.
    pub signing_in: bool,
    /// MCP calls that run right now.
    pub running_calls: usize,
    /// An update waits for the user (macOS: downloaded, waiting for the restart).
    pub update_waiting: bool,
    /// Accounts with a session that stands.
    pub signed_in: usize,
}

/// The state the icon shows. When several hold, the first in this order wins: what stops everything first, then what
/// needs the user, then what is going on, then how things stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Stopped,
    Attention,
    SigningIn,
    Busy,
    Update,
    SignedIn,
    SignedOut,
}

impl State {
    pub fn of(facts: &Facts) -> Self {
        if facts.server_stopped {
            Self::Stopped
        } else if facts.session_expired {
            Self::Attention
        } else if facts.signing_in {
            Self::SigningIn
        } else if facts.running_calls > 0 {
            Self::Busy
        } else if facts.update_waiting {
            Self::Update
        } else if facts.signed_in > 0 {
            Self::SignedIn
        } else {
            Self::SignedOut
        }
    }

    /// What the tooltip says about this state.
    pub fn dutch(self, facts: &Facts) -> String {
        match self {
            Self::Stopped => "de MCP-server draait niet".to_owned(),
            Self::Attention => "een sessie is verlopen".to_owned(),
            Self::SigningIn => "bezig met inloggen".to_owned(),
            Self::Busy => "een AI-client is bezig".to_owned(),
            Self::Update => "er staat een update klaar".to_owned(),
            Self::SignedIn if facts.signed_in == 1 => "1 account ingelogd".to_owned(),
            Self::SignedIn => format!("{} accounts ingelogd", facts.signed_in),
            Self::SignedOut => "niet ingelogd".to_owned(),
        }
    }
}

/// Keeps the dots up for a call that just ended (`BUSY_AT_LEAST`), so a short call does not make the icon flicker,
/// and counts the frames of the dots.
#[derive(Debug, Default)]
pub struct Smoother {
    busy_since: Option<Instant>,
    frame: usize,
}

impl Smoother {
    /// The state to show for these facts at `now`.
    pub fn state(&mut self, facts: &Facts, now: Instant) -> State {
        let mut state = State::of(facts);
        // A call that just ended keeps its dots for the rest of the second, unless something weightier came up.
        if matches!(state, State::Update | State::SignedIn | State::SignedOut)
            && self
                .busy_since
                .is_some_and(|since| now.duration_since(since) < BUSY_AT_LEAST)
        {
            state = State::Busy;
        }
        if state == State::Busy {
            self.busy_since.get_or_insert(now);
        } else {
            self.busy_since = None;
            self.frame = 0;
        }
        state
    }

    /// Which of the three frames of the dots is up.
    pub fn frame(&self) -> usize {
        self.frame
    }

    /// The pause before the state is read again without an event: a frame of the dots, or the quiet check.
    pub fn pause(state: State) -> Duration {
        if state == State::Busy {
            FRAME
        } else {
            QUIET_CHECK
        }
    }

    /// The pause ran out without an event: the next frame of the dots.
    pub fn tick(&mut self, state: State) {
        if state == State::Busy {
            self.frame = (self.frame + 1) % 3;
        }
    }
}

/// The count of changes that wait for the user: the title next to the icon (macOS). Nothing when none wait.
pub fn badge(waiting: usize) -> Option<String> {
    (waiting > 0).then(|| waiting.to_string())
}

/// The tooltip: the state, and the changes that wait when there are any.
pub fn tooltip(state: State, facts: &Facts, waiting: usize) -> String {
    let state = state.dutch(facts);
    match waiting {
        0 => format!("EB MCP: {state}"),
        1 => format!("EB MCP: 1 wijziging wacht op je akkoord, {state}"),
        n => format!("EB MCP: {n} wijzigingen wachten op je akkoord, {state}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weightiest_state_wins() {
        let all = Facts {
            server_stopped: true,
            session_expired: true,
            signing_in: true,
            running_calls: 2,
            update_waiting: true,
            signed_in: 1,
        };
        assert_eq!(State::of(&all), State::Stopped);
        let mut facts = Facts {
            server_stopped: false,
            ..all
        };
        assert_eq!(State::of(&facts), State::Attention);
        facts.session_expired = false;
        assert_eq!(State::of(&facts), State::SigningIn);
        facts.signing_in = false;
        assert_eq!(State::of(&facts), State::Busy);
        facts.running_calls = 0;
        assert_eq!(State::of(&facts), State::Update);
        facts.update_waiting = false;
        assert_eq!(State::of(&facts), State::SignedIn);
        facts.signed_in = 0;
        assert_eq!(State::of(&facts), State::SignedOut);
        assert_eq!(State::of(&Facts::default()), State::SignedOut);
    }

    #[test]
    fn a_short_call_keeps_its_dots_for_a_second() {
        let start = Instant::now();
        let mut smoother = Smoother::default();
        let busy = Facts {
            running_calls: 1,
            signed_in: 1,
            ..Facts::default()
        };
        let idle = Facts {
            signed_in: 1,
            ..Facts::default()
        };
        assert_eq!(smoother.state(&busy, start), State::Busy);
        smoother.tick(State::Busy);
        assert_eq!(smoother.frame(), 1);
        assert_eq!(
            smoother.state(&idle, start + Duration::from_millis(500)),
            State::Busy
        );
        assert_eq!(
            smoother.state(&idle, start + Duration::from_millis(1500)),
            State::SignedIn
        );
        assert_eq!(smoother.frame(), 0);
        // Something weightier than the dots shows at once.
        assert_eq!(
            smoother.state(&busy, start + Duration::from_secs(2)),
            State::Busy
        );
        let expired = Facts {
            session_expired: true,
            ..idle
        };
        assert_eq!(
            smoother.state(&expired, start + Duration::from_millis(2100)),
            State::Attention
        );
        assert_eq!(Smoother::pause(State::Busy), FRAME);
        assert_eq!(Smoother::pause(State::SignedIn), QUIET_CHECK);
    }

    #[test]
    fn the_count_stands_next_to_the_icon_only_when_changes_wait() {
        assert_eq!(badge(0), None);
        assert_eq!(badge(1).as_deref(), Some("1"));
        assert_eq!(badge(12).as_deref(), Some("12"));
    }

    #[test]
    fn the_tooltip_names_the_state_and_what_waits() {
        let none = Facts::default();
        assert_eq!(tooltip(State::SignedOut, &none, 0), "EB MCP: niet ingelogd");
        let two = Facts {
            signed_in: 2,
            ..none
        };
        assert_eq!(
            tooltip(State::SignedIn, &two, 0),
            "EB MCP: 2 accounts ingelogd"
        );
        let one = Facts {
            signed_in: 1,
            ..none
        };
        assert_eq!(
            tooltip(State::SignedIn, &one, 1),
            "EB MCP: 1 wijziging wacht op je akkoord, 1 account ingelogd"
        );
        assert_eq!(
            tooltip(State::Busy, &one, 12),
            "EB MCP: 12 wijzigingen wachten op je akkoord, een AI-client is bezig"
        );
        assert_eq!(
            tooltip(State::Stopped, &none, 0),
            "EB MCP: de MCP-server draait niet"
        );
    }
}
