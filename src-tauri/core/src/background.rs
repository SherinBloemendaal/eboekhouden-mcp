//! `eb-mcp-server` in the background: a per-user launch agent on macOS and a per-user systemd unit on Linux,
//! which start the server at login and again whenever it stops (`eb-mcp-server service on|off|status`). Made
//! after hando's `launchd.rs` and `systemd.rs`.
//!
//! The service runs `eb-mcp-server serve`, with `--env-file` and the settings file when one was given. The
//! file is read by the server itself at each start (envfile.rs), so a change in it counts after a restart and
//! the service's own file never holds a setting, a token or a password.
//!
//! On a Mac the agent runs in the user's own session, so it starts when that user logs in (a Mac that must
//! serve after a restart logs in by itself) and reaches that user's Keychain. On Linux the user needs
//! lingering (`loginctl enable-linger`) for the unit to start at boot without a login.
//!
//! No test touches the real launchd or systemd: the files are made and read back as text, and the order of
//! stopping and starting runs against a stand-in (`Launchd`).

use std::path::{Path, PathBuf};
use std::time::Duration;

/// The launch agent's label, and the name of its file in `~/Library/LaunchAgents`.
pub const LABEL: &str = "dev.sherin.ebmcp.server";

/// The systemd unit, in `systemd/user` of the user's config folder.
pub const UNIT: &str = "eb-mcp-server.service";

/// The argument that names the settings file.
pub const ENV_FILE_FLAG: &str = "--env-file";

/// What the service runs after the program itself: `serve`, with the settings file when there is one.
pub fn arguments(env_file: Option<&Path>) -> Vec<String> {
    let mut arguments = vec!["serve".to_owned()];
    if let Some(file) = env_file {
        arguments.push(ENV_FILE_FLAG.to_owned());
        arguments.push(file.to_string_lossy().into_owned());
    }
    arguments
}

/// What a service file says it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runs {
    pub program: PathBuf,
    pub env_file: Option<PathBuf>,
}

fn runs(words: Vec<String>) -> Option<Runs> {
    let mut words = words.into_iter();
    let program = PathBuf::from(words.next()?);
    let mut env_file = None;
    while let Some(word) = words.next() {
        if word == ENV_FILE_FLAG {
            env_file = words.next().map(PathBuf::from);
        }
    }
    Some(Runs { program, env_file })
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unxml(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The launch agent's file: start `exe` with `arguments` at login and keep it running. What the server
/// writes (its log lines, on standard error) goes to `log`.
pub fn agent_text(exe: &Path, env_file: Option<&Path>, log: &Path) -> String {
    let mut words = format!("    <string>{}</string>\n", xml(&exe.to_string_lossy()));
    for argument in arguments(env_file) {
        words.push_str(&format!("    <string>{}</string>\n", xml(&argument)));
    }
    let log = xml(&log.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
{words}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>ProcessType</key>
  <string>Standard</string>
  <key>StandardOutPath</key>
  <string>{log}</string>
  <key>StandardErrorPath</key>
  <string>{log}</string>
</dict>
</plist>
"#
    )
}

/// What a launch agent's file made by `agent_text` runs; `None` for a file that is not one.
pub fn agent_runs(text: &str) -> Option<Runs> {
    let (_, rest) = text.split_once("<key>ProgramArguments</key>")?;
    let (list, _) = rest.split_once("</array>")?;
    let words = list
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("<string>")?
                .strip_suffix("</string>")
                .map(unxml)
        })
        .collect();
    runs(words)
}

/// A value as systemd reads it inside double quotes.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            // A lone percent sign would be read as a specifier.
            '%' => out.push_str("%%"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The words of a line made of `quoted` values with spaces between them.
fn unquoted_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut word = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    Some('n') => word.push('\n'),
                    Some(other) => word.push(other),
                    None => {}
                },
                '%' => {
                    if chars.peek() == Some(&'%') {
                        chars.next();
                    }
                    word.push('%');
                }
                c => word.push(c),
            }
        }
        words.push(word);
    }
    words
}

/// The unit's file: start `exe` with `arguments` at login and keep it running. Its log lines go to the
/// journal (`journalctl --user -u eb-mcp-server`).
pub fn unit_text(exe: &Path, env_file: Option<&Path>) -> String {
    let mut start = quoted(&exe.to_string_lossy());
    for argument in arguments(env_file) {
        start.push(' ');
        start.push_str(&quoted(&argument));
    }
    format!(
        "[Unit]\nDescription=EB MCP: e-Boekhouden as an MCP server\nAfter=network-online.target\n\n[Service]\nExecStart={start}\nRestart=always\nRestartSec=2\n\n[Install]\nWantedBy=default.target\n"
    )
}

/// What a unit made by `unit_text` runs; `None` for a file that is not one.
pub fn unit_runs(text: &str) -> Option<Runs> {
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix("ExecStart="))?;
    runs(unquoted_words(line))
}

/// How often launchd is asked whether a job it was told to stop is gone, and how long in between.
const GONE_TRIES: u32 = 100;
const GONE_POLL: Duration = Duration::from_millis(100);

/// How often a start is tried, and how long in between.
const START_TRIES: u32 = 5;
const START_PAUSE: Duration = Duration::from_millis(500);

/// What launchd is asked while the agent is stopped or started. A test stands in for it, so no test touches
/// the real launchd.
pub trait Launchd {
    /// Whether launchd still has the job, whatever file it was loaded from.
    fn loaded(&self) -> bool;
    /// Ask launchd to stop the job and forget it. launchd answers before the job is gone.
    fn bootout(&self);
    /// Load the agent's file, which starts it. What launchctl said when it would not.
    fn bootstrap(&self) -> Result<(), String>;
    fn pause(&self, time: Duration);
}

/// Wait until launchd has forgotten the job. Whether it did in time.
fn wait_until_gone(launchd: &impl Launchd) -> bool {
    for _ in 0..GONE_TRIES {
        if !launchd.loaded() {
            return true;
        }
        launchd.pause(GONE_POLL);
    }
    !launchd.loaded()
}

/// Stop the job and wait until launchd has forgotten it. `launchctl bootout` answers while the job is still
/// on its way out, and whoever goes on too soon finds it in the way.
pub fn stop(launchd: &impl Launchd) -> Result<(), String> {
    launchd.bootout();
    if wait_until_gone(launchd) {
        return Ok(());
    }
    Err(format!(
        "launchd heeft de dienst niet binnen {} seconden gestopt. Hij draait misschien nog: geef dezelfde opdracht opnieuw.",
        (GONE_POLL * GONE_TRIES).as_secs()
    ))
}

/// Start the agent from its file. `running` says that it runs already: it is stopped first and started only
/// when launchd has really forgotten it, because launchd refuses to load a job it still has ("Bootstrap
/// failed: 5: Input/output error"). Right after a stop launchd may refuse once more for a moment, so the
/// start is tried a few times before it has failed. A start that failed says that nothing runs now.
///
/// `launchctl kickstart -k` would start it again without this gap, but launchd keeps the job as it read it
/// the first time: a new path to the program or another settings file would not count. Stopping and loading
/// again always runs what the file says, and the server stops at once when asked, so the gap is short.
pub fn start(launchd: &impl Launchd, running: bool) -> Result<(), String> {
    if running {
        stop(launchd)?;
    }
    let mut said = String::new();
    for attempt in 0..START_TRIES {
        if attempt > 0 {
            launchd.pause(START_PAUSE);
        }
        match launchd.bootstrap() {
            Ok(()) => return Ok(()),
            Err(text) => said = text,
        }
    }
    Err(format!(
        "launchctl kon de dienst niet starten: {said}. Hij draait nu niet: geef dezelfde opdracht opnieuw."
    ))
}

/// The service as it is on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// The launch agent's or the unit's file.
    pub file: PathBuf,
    /// What the file says it runs; `None` for a file this program did not write.
    pub runs: Option<Runs>,
    /// Whether the service manager runs it now.
    pub running: bool,
}

/// The service on this computer; `None` when there is none.
pub fn installed() -> Result<Option<Service>, String> {
    let file = platform::file()?;
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{} is niet te lezen: {e}", file.display())),
    };
    let running = platform::running(&file);
    match text {
        Some(text) => Ok(Some(Service {
            runs: platform::runs(&text),
            file,
            running,
        })),
        // A job the service manager still has although its file is gone.
        None if running => Ok(Some(Service {
            file,
            runs: None,
            running,
        })),
        None => Ok(None),
    }
}

/// Write the service for `exe` and start it. One that runs already is stopped first, whatever program it
/// pointed at, so this program takes over. Returns the service's file.
pub fn enable(exe: &Path, env_file: Option<&Path>) -> Result<PathBuf, String> {
    platform::enable(exe, env_file)
}

/// Stop and remove the service, and wait until the service manager has forgotten it. Returns whether there
/// was one.
pub fn disable() -> Result<bool, String> {
    platform::disable()
}

/// Where the service's log lines go, in words a person can act on.
pub fn log_hint() -> String {
    platform::log_hint()
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            "HOME is niet gezet, dus de map van de gebruiker is niet te vinden".to_owned()
        })
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    use std::process::Command;

    pub fn file() -> Result<PathBuf, String> {
        Ok(home()?
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{LABEL}.plist")))
    }

    fn log_file() -> Result<PathBuf, String> {
        Ok(home()?
            .join("Library")
            .join("Logs")
            .join("eb-mcp-server.log"))
    }

    pub fn log_hint() -> String {
        log_file().map_or_else(|e| e, |file| file.display().to_string())
    }

    pub fn runs(text: &str) -> Option<Runs> {
        agent_runs(text)
    }

    /// `gui/<uid>`: the domain of the user's own agents.
    fn domain() -> Result<String, String> {
        let uid = std::fs::metadata(home()?)
            .map_err(|e| format!("de map van de gebruiker is niet te lezen: {e}"))?
            .uid();
        Ok(format!("gui/{uid}"))
    }

    fn launchctl(args: &[&str]) -> Result<std::process::Output, String> {
        Command::new("/bin/launchctl")
            .args(args)
            .output()
            .map_err(|e| format!("launchctl start niet: {e}"))
    }

    /// The real launchd, asked about the agent through `launchctl`.
    struct Launchctl {
        domain: String,
        /// `gui/<uid>/<label>`: the job in that domain.
        job: String,
        file: PathBuf,
    }

    impl Launchctl {
        fn of(file: &Path) -> Result<Self, String> {
            let domain = domain()?;
            Ok(Self {
                job: format!("{domain}/{LABEL}"),
                domain,
                file: file.to_path_buf(),
            })
        }
    }

    impl Launchd for Launchctl {
        fn loaded(&self) -> bool {
            launchctl(&["print", &self.job]).is_ok_and(|printed| printed.status.success())
        }

        fn bootout(&self) {
            // What it answers does not matter: whether the job is gone is asked after it.
            let _ = launchctl(&["bootout", &self.job]);
        }

        fn bootstrap(&self) -> Result<(), String> {
            let file = self.file.to_string_lossy();
            match launchctl(&["bootstrap", &self.domain, &file]) {
                Ok(started) if started.status.success() => Ok(()),
                // The first line says what went wrong. On a newer macOS a second one advises to run it as
                // root, which is no help for an agent of the user's own.
                Ok(started) => Err(String::from_utf8_lossy(&started.stderr)
                    .lines()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                    .unwrap_or("het zei niet waarom")
                    .trim_end_matches('.')
                    .to_owned()),
                Err(error) => Err(error),
            }
        }

        fn pause(&self, time: Duration) {
            std::thread::sleep(time);
        }
    }

    /// Whether launchd runs the agent of this home. One with the same label that was loaded from another
    /// home's file is not ours: a run with another `HOME` must not report it, and must never stop it.
    pub fn running(file: &Path) -> bool {
        let Ok(domain) = domain() else {
            return false;
        };
        let Ok(printed) = launchctl(&["print", &format!("{domain}/{LABEL}")]) else {
            return false;
        };
        if !printed.status.success() {
            return false;
        }
        let ours = format!("path = {}", file.display());
        String::from_utf8_lossy(&printed.stdout)
            .lines()
            .any(|line| line.trim() == ours)
    }

    pub fn enable(exe: &Path, env_file: Option<&Path>) -> Result<PathBuf, String> {
        let file = file()?;
        let log = log_file()?;
        for folder in [file.parent(), log.parent()].into_iter().flatten() {
            std::fs::create_dir_all(folder)
                .map_err(|e| format!("{} is niet te maken: {e}", folder.display()))?;
        }
        let launchd = Launchctl::of(&file)?;
        let running = running(&file);
        // The file is written before anything stops, so a file that cannot be written leaves the service
        // that runs alone, and nothing but launchd is waited for while the server is down.
        std::fs::write(&file, agent_text(exe, env_file, &log))
            .map_err(|e| format!("{} is niet te schrijven: {e}", file.display()))?;
        start(&launchd, running)?;
        Ok(file)
    }

    pub fn disable() -> Result<bool, String> {
        let file = file()?;
        let was_running = running(&file);
        // The file goes first: launchd then cannot start the agent at the next login, also when it is slow
        // to stop the one that runs.
        let existed = file.is_file();
        if existed {
            std::fs::remove_file(&file)
                .map_err(|e| format!("{} is niet te verwijderen: {e}", file.display()))?;
        }
        if was_running {
            stop(&Launchctl::of(&file)?)?;
        }
        Ok(existed || was_running)
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::process::{Command, Stdio};

    pub fn file() -> Result<PathBuf, String> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|config| config.is_absolute());
        let config = match config {
            Some(config) => config,
            None => home()?.join(".config"),
        };
        Ok(config.join("systemd").join("user").join(UNIT))
    }

    pub fn log_hint() -> String {
        "journalctl --user -u eb-mcp-server".to_owned()
    }

    pub fn runs(text: &str) -> Option<Runs> {
        unit_runs(text)
    }

    fn systemctl(args: &[&str]) -> Result<std::process::Output, String> {
        Command::new("systemctl")
            .arg("--user")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("systemctl start niet: {e}"))
    }

    /// Whether this user has a systemd of their own to run the unit.
    fn available() -> Result<(), String> {
        if systemctl(&["show-environment"]).is_ok_and(|out| out.status.success()) {
            return Ok(());
        }
        Err("De dienst vraagt systemd voor deze gebruiker, en dat antwoordt niet. Start eb-mcp-server zelf, bijvoorbeeld vanuit je eigen servicemanager.".to_owned())
    }

    pub fn running(_file: &Path) -> bool {
        systemctl(&["is-active", "--quiet", UNIT]).is_ok_and(|out| out.status.success())
    }

    pub fn enable(exe: &Path, env_file: Option<&Path>) -> Result<PathBuf, String> {
        available()?;
        let file = file()?;
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|e| format!("{} is niet te maken: {e}", folder.display()))?;
        }
        std::fs::write(&file, unit_text(exe, env_file))
            .map_err(|e| format!("{} is niet te schrijven: {e}", file.display()))?;
        systemctl(&["daemon-reload"])?;
        systemctl(&["enable", UNIT])?;
        // `restart` stops a unit that runs and waits for it before it starts the new one.
        let started = systemctl(&["restart", UNIT])?;
        if !started.status.success() {
            return Err(format!(
                "systemctl kon de dienst niet starten: {}",
                String::from_utf8_lossy(&started.stderr).trim()
            ));
        }
        Ok(file)
    }

    pub fn disable() -> Result<bool, String> {
        let file = file()?;
        let was_running = running(&file);
        let existed = file.is_file();
        if existed || was_running {
            systemctl(&["disable", "--now", UNIT])?;
        }
        if existed {
            std::fs::remove_file(&file)
                .map_err(|e| format!("{} is niet te verwijderen: {e}", file.display()))?;
            systemctl(&["daemon-reload"])?;
        }
        Ok(existed || was_running)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::*;

    const UNSUPPORTED: &str = "Op dit systeem zet eb-mcp-server zichzelf niet als dienst. Start het programma vanuit je eigen servicemanager.";

    pub fn file() -> Result<PathBuf, String> {
        // Asked for, so the lookup of the user's folder is the same on every system.
        home().and(Err(UNSUPPORTED.to_owned()))
    }

    pub fn log_hint() -> String {
        UNSUPPORTED.to_owned()
    }

    pub fn runs(_text: &str) -> Option<Runs> {
        None
    }

    pub fn running(_file: &Path) -> bool {
        false
    }

    pub fn enable(_exe: &Path, _env_file: Option<&Path>) -> Result<PathBuf, String> {
        Err(UNSUPPORTED.to_owned())
    }

    pub fn disable() -> Result<bool, String> {
        Err(UNSUPPORTED.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn the_agent_runs_serve_with_the_settings_file_and_reads_back() {
        let exe = Path::new("/opt/a&b/eb-mcp-server");
        let env = Path::new("/Users/me/.eb-mcp/en<v>");
        let text = agent_text(exe, Some(env), Path::new("/Users/me/Library/Logs/x.log"));
        assert!(text.contains("<string>dev.sherin.ebmcp.server</string>"));
        assert!(text.contains(
            "    <string>/opt/a&amp;b/eb-mcp-server</string>\n    <string>serve</string>\n    <string>--env-file</string>\n    <string>/Users/me/.eb-mcp/en&lt;v&gt;</string>\n  </array>"
        ));
        assert!(text.contains("<key>RunAtLoad</key>\n  <true/>"));
        assert!(text.contains("<key>KeepAlive</key>\n  <true/>"));
        assert!(text.contains(
            "<key>StandardErrorPath</key>\n  <string>/Users/me/Library/Logs/x.log</string>"
        ));
        assert_eq!(
            agent_runs(&text),
            Some(Runs {
                program: exe.to_path_buf(),
                env_file: Some(env.to_path_buf()),
            })
        );
    }

    #[test]
    fn an_agent_without_a_settings_file_runs_serve_alone() {
        let text = agent_text(Path::new("/bin/eb"), None, Path::new("/tmp/log"));
        assert!(
            text.contains("    <string>/bin/eb</string>\n    <string>serve</string>\n  </array>")
        );
        assert_eq!(
            agent_runs(&text),
            Some(Runs {
                program: PathBuf::from("/bin/eb"),
                env_file: None,
            })
        );
        assert_eq!(agent_runs("<plist></plist>"), None);
    }

    /// Neither file ever holds a setting: the server reads them from the settings file itself.
    #[test]
    fn the_service_files_name_the_settings_file_and_hold_no_setting() {
        let env = Path::new("/home/me/.eb-mcp/env");
        for text in [
            agent_text(Path::new("/bin/eb"), Some(env), Path::new("/tmp/log")),
            unit_text(Path::new("/bin/eb"), Some(env)),
        ] {
            assert!(!text.contains("EB_MCP_"), "{text}");
            assert!(!text.contains("Environment"), "{text}");
        }
    }

    #[test]
    fn the_unit_runs_serve_and_reads_back_what_it_escaped() {
        let exe = Path::new("/opt/my tools/eb-mcp-server");
        let env = Path::new("/srv/100% \"mine\"/a\\b");
        let unit = unit_text(exe, Some(env));
        assert!(unit.contains(
            "ExecStart=\"/opt/my tools/eb-mcp-server\" \"serve\" \"--env-file\" \"/srv/100%% \\\"mine\\\"/a\\\\b\"\n"
        ));
        assert!(unit.contains("Restart=always"));
        assert!(unit.contains("WantedBy=default.target"));
        assert_eq!(
            unit_runs(&unit),
            Some(Runs {
                program: exe.to_path_buf(),
                env_file: Some(env.to_path_buf()),
            })
        );
        assert_eq!(
            unit_runs(&unit_text(exe, None)),
            Some(Runs {
                program: exe.to_path_buf(),
                env_file: None,
            })
        );
        assert_eq!(unit_runs("[Unit]\n"), None);
    }

    /// A launchd that keeps a stopped job for a number of questions, and refuses to load a job a number of
    /// times. It writes down what it was asked.
    #[derive(Default)]
    struct Fake {
        loaded: Cell<bool>,
        /// How many more times `loaded` is asked before a stopped job is gone.
        lingers: Cell<u32>,
        stopping: Cell<bool>,
        /// How many more times a load is refused although nothing is in the way.
        refuses: Cell<u32>,
        asked: RefCell<Vec<&'static str>>,
        paused: Cell<Duration>,
    }

    impl Fake {
        fn running(lingers: u32) -> Self {
            let fake = Self::default();
            fake.loaded.set(true);
            fake.lingers.set(lingers);
            fake
        }

        fn asked(&self, what: &str) -> usize {
            self.asked.borrow().iter().filter(|a| **a == what).count()
        }
    }

    impl Launchd for Fake {
        fn loaded(&self) -> bool {
            if self.loaded.get() && self.stopping.get() {
                match self.lingers.get() {
                    0 => {
                        self.loaded.set(false);
                        self.stopping.set(false);
                    }
                    left => self.lingers.set(left - 1),
                }
            }
            self.loaded.get()
        }

        fn bootout(&self) {
            self.asked.borrow_mut().push("bootout");
            self.stopping.set(self.loaded.get());
        }

        fn bootstrap(&self) -> Result<(), String> {
            self.asked.borrow_mut().push("bootstrap");
            // As launchd does: a job it still has is in the way of loading it again.
            if self.loaded.get() {
                return Err("Bootstrap failed: 5: Input/output error".to_owned());
            }
            match self.refuses.get() {
                0 => {
                    self.loaded.set(true);
                    Ok(())
                }
                left => {
                    self.refuses.set(left - 1);
                    Err("Bootstrap failed: 5: Input/output error".to_owned())
                }
            }
        }

        fn pause(&self, time: Duration) {
            self.paused.set(self.paused.get() + time);
        }
    }

    #[test]
    fn a_service_that_does_not_run_is_started_without_a_stop() {
        let launchd = Fake::default();
        start(&launchd, false).unwrap();
        assert_eq!(*launchd.asked.borrow(), ["bootstrap"]);
        assert!(launchd.loaded.get());
    }

    /// The fault hando had: the old job was still on its way out when the new one was loaded.
    #[test]
    fn a_running_service_is_started_only_once_launchd_has_forgotten_the_old_one() {
        let launchd = Fake::running(7);
        start(&launchd, true).unwrap();
        assert_eq!(*launchd.asked.borrow(), ["bootout", "bootstrap"]);
        assert!(launchd.loaded.get());
        assert_eq!(launchd.paused.get(), GONE_POLL * 7);
    }

    #[test]
    fn a_start_launchd_refuses_for_a_moment_is_tried_again() {
        let launchd = Fake::running(0);
        launchd.refuses.set(2);
        start(&launchd, true).unwrap();
        assert_eq!(launchd.asked("bootstrap"), 3);
        assert_eq!(launchd.paused.get(), START_PAUSE * 2);
    }

    #[test]
    fn a_service_launchd_does_not_stop_is_not_started_on_top_of_it() {
        let launchd = Fake::running(u32::MAX);
        let error = start(&launchd, true).unwrap_err();
        assert!(error.contains("niet binnen 10 seconden gestopt"), "{error}");
        assert_eq!(launchd.asked("bootstrap"), 0);
    }

    #[test]
    fn a_start_that_keeps_failing_says_what_launchctl_said_and_that_nothing_runs() {
        let launchd = Fake::default();
        launchd.refuses.set(u32::MAX);
        let error = start(&launchd, false).unwrap_err();
        assert_eq!(launchd.asked("bootstrap"), START_TRIES as usize);
        assert!(error.contains("Bootstrap failed: 5"), "{error}");
        assert!(error.contains("Hij draait nu niet"), "{error}");
    }

    #[test]
    fn a_stop_waits_until_the_job_is_gone() {
        let launchd = Fake::running(3);
        stop(&launchd).unwrap();
        assert!(!launchd.loaded.get());
        assert_eq!(launchd.asked("bootout"), 1);
    }
}
