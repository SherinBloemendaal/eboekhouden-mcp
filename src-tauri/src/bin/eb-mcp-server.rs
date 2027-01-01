//! `eb-mcp-server`: EB MCP without windows (see `server.rs` in eb-mcp-core), and the commands around it:
//!
//! - `serve` (also without any argument): the server itself, set up from the environment and, with
//!   `--env-file`, from a settings file (envfile.rs). What the environment sets goes before the file.
//! - `service on|off|status`: the server in the background, as a launch agent or a systemd user unit
//!   (background.rs).
//! - `account ...`: the account list, the rights per account and the passwords (admin.rs).
//! - `history ...`: what the app has buttons for, on a server that is off: a change with an unknown outcome that was looked
//!   at, and Leegmaken (admin.rs).
//! - `--version`.
//!
//! Anything else is refused with status 64, so a command this version does not have never starts a server by
//! accident. Nothing here prints the token or a password.

use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eb_mcp_core::accounts::{Kind, Level, Rights};
use eb_mcp_core::server::{self, Health};
use eb_mcp_core::{admin, background, envfile, kaart};

const USAGE: &str = "Gebruik:
  eb-mcp-server [serve] [--env-file <bestand>]     de server starten
  eb-mcp-server serve --owner-approval --env-file <bestand>
                                                   zo start root hem: alleen een akkoord van de eigenaar in Gideon telt
  eb-mcp-server serve --tool-prefix <begin>        wat een gateway voor de namen van de tools zet, zoals e_boekhouden__
                                                   (als dienst: EB_MCP_TOOL_PREFIX in het instellingenbestand)
  eb-mcp-server service on [--env-file <bestand>]  de server op de achtergrond zetten, of opnieuw starten
  eb-mcp-server service off                        de dienst stoppen en weghalen
  eb-mcp-server service status                     of de dienst draait, en welke versie antwoordt
  eb-mcp-server service socket on --user <naam>    de wachtende wijzigingen laten zien aan een app van een andere
                                                   gebruiker van deze computer (Gideon); akkoord geven kan daar
                                                   pas na eb-mcp-server yes on
  eb-mcp-server service socket renew               die app een nieuw geheim geven
  eb-mcp-server service socket off
  eb-mcp-server service socket status
  eb-mcp-server account list
  eb-mcp-server account add <naam> --username <gebruikersnaam> [--change <niveau>] [--delete <niveau>]
                                   [--send <niveau>] [--heavy <niveau>]
  eb-mcp-server account password <naam> [--username <gebruikersnaam>]
  eb-mcp-server account rights <naam> [--change <niveau>] [--delete <niveau>] [--send <niveau>] [--heavy <niveau>]
  eb-mcp-server account card <naam> on|off         bij een wijziging die akkoord vraagt eerst de kaart in de chat laten
                                                   zien en meteen daarna om akkoord vragen, alleen met
                                                   EB_MCP_CLIENT_APPROVAL, en in een app die kaarten toont
  eb-mcp-server account remove <naam>
  eb-mcp-server account import                     inloggegevens uit de instellingen overnemen in de opslag
  eb-mcp-server history open                       wijzigingen waarvan de uitkomst nog moet worden nagekeken
  eb-mcp-server history settle <nummer>            zo'n wijziging is nagekeken in e-Boekhouden
  eb-mcp-server history clear                      de geschiedenis van akkoorden leegmaken; dit kan niet terug
  eb-mcp-server requests clear                     de verzoeken leegmaken; dit kan niet terug
  eb-mcp-server resume                             weer verdergaan nadat EB MCP in Gideon is gestopt
  eb-mcp-server yes on                             ook in Gideon op de telefoon goedkeuren wat wacht, naast de vraag in de chat
  eb-mcp-server yes off
  eb-mcp-server yes status
  eb-mcp-server rights on                          in Gideon agents meer toestaan in een bedrijf, met een ja op de telefoon
  eb-mcp-server rights off
  eb-mcp-server rights status
  eb-mcp-server manage on                          in Gideon met het wachtwoord een bedrijf kunnen weghalen, en niets anders
  eb-mcp-server manage off
  eb-mcp-server manage status
  eb-mcp-server --version

Een niveau is off (uit), ask (vragen) of auto. Elke opdracht met service socket, account, history, requests, yes, rights of manage neemt ook
--env-file; zonder leest hij het instellingenbestand van de dienst. Voor history en requests moet de server uit staan. Een wachtwoord wordt gevraagd, of gelezen van de standaardinvoer.";

/// Which of the switches of a yes in Gideon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Bookings,
    Rights,
    Companies,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    On,
    Off,
    Status,
}

/// What the program was asked to do, from its arguments.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Serve {
        env_file: Option<PathBuf>,
        owner_approval: bool,
        /// Goes before `EB_MCP_TOOL_PREFIX`.
        tool_prefix: Option<String>,
    },
    Version,
    Help,
    ServiceOn {
        env_file: Option<PathBuf>,
    },
    ServiceOff,
    ServiceStatus,
    Socket {
        env_file: Option<PathBuf>,
        action: SocketAction,
    },
    Switch {
        env_file: Option<PathBuf>,
        which: Which,
        turn: Turn,
    },
    Resume {
        env_file: Option<PathBuf>,
    },
    Account {
        env_file: Option<PathBuf>,
        action: Action,
    },
    History {
        env_file: Option<PathBuf>,
        action: HistoryAction,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum SocketAction {
    On { user: String },
    Off,
    Renew,
    Status,
}

#[derive(Debug, PartialEq, Eq)]
enum HistoryAction {
    Open,
    Settle(u64),
    Clear,
    /// Not the history but the request log.
    ClearRequests,
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    List,
    Add {
        label: String,
        username: String,
        levels: Vec<(Kind, Level)>,
    },
    Password {
        label: String,
        username: Option<String>,
    },
    Rights {
        label: String,
        levels: Vec<(Kind, Level)>,
    },
    Card {
        label: String,
        on: bool,
    },
    Remove {
        label: String,
    },
    Import,
}

/// The one option without a value.
const OWNER_APPROVAL: &str = "owner-approval";

/// The options of a command line (`--name value` or `--name=value`), taken out one by one; what is left at
/// the end was not meant for the command.
struct Options(Vec<(String, String)>);

impl Options {
    fn take(&mut self, name: &str) -> Result<Option<String>, String> {
        let mut found = None;
        let mut rest = Vec::new();
        for (given, value) in self.0.drain(..) {
            if given != name {
                rest.push((given, value));
            } else if found.replace(value).is_some() {
                return Err(format!("--{name} staat er twee keer."));
            }
        }
        self.0 = rest;
        Ok(found)
    }

    fn env_file(&mut self) -> Result<Option<PathBuf>, String> {
        Ok(self.take("env-file")?.map(PathBuf::from))
    }

    fn levels(&mut self) -> Result<Vec<(Kind, Level)>, String> {
        let mut levels = Vec::new();
        for (name, kind) in [
            ("change", Kind::Change),
            ("delete", Kind::Delete),
            ("send", Kind::Send),
            ("heavy", Kind::Heavy),
        ] {
            if let Some(word) = self.take(name)? {
                levels.push((kind, admin::level(&word)?));
            }
        }
        Ok(levels)
    }

    fn done(self) -> Result<(), String> {
        match self.0.first() {
            None => Ok(()),
            Some((name, _)) => Err(format!("--{name} hoort niet bij deze opdracht.")),
        }
    }
}

fn parse(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let args: Vec<String> = args.collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--version" | "-V"] => return Ok(Command::Version),
        ["--help" | "-h" | "help"] => return Ok(Command::Help),
        _ => {}
    }
    let mut words = Vec::new();
    let mut options = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.strip_prefix("--") {
            Some(OWNER_APPROVAL) => options.push((OWNER_APPROVAL.to_owned(), String::new())),
            Some(option) if !option.is_empty() => match option.split_once('=') {
                Some((OWNER_APPROVAL, _)) => {
                    return Err(format!("--{OWNER_APPROVAL} heeft geen waarde."));
                }
                Some((name, value)) => options.push((name.to_owned(), value.to_owned())),
                None => {
                    let value = args
                        .next()
                        .ok_or_else(|| format!("--{option} mist een waarde."))?;
                    options.push((option.to_owned(), value));
                }
            },
            _ => words.push(arg),
        }
    }
    let mut options = Options(options);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let command = match words[..] {
        [] | ["serve"] => Command::Serve {
            env_file: options.env_file()?,
            owner_approval: options.take(OWNER_APPROVAL)?.is_some(),
            tool_prefix: options
                .take("tool-prefix")?
                .map(|text| kaart::tool_prefix(&text))
                .transpose()?,
        },
        ["service", "on"] => Command::ServiceOn {
            env_file: options.env_file()?,
        },
        ["service", "off"] => Command::ServiceOff,
        ["service", "status"] => Command::ServiceStatus,
        ["service", "socket", ref rest @ ..] => {
            let action = match *rest {
                ["on"] => SocketAction::On {
                    user: options
                        .take("user")?
                        .ok_or("service socket on vraagt --user <naam van de gebruiker>.")?,
                },
                ["off"] => SocketAction::Off,
                ["renew"] => SocketAction::Renew,
                ["status"] => SocketAction::Status,
                _ => {
                    return Err(
                        "Kies service socket on --user <naam>, off, renew of status.".into(),
                    );
                }
            };
            Command::Socket {
                env_file: options.env_file()?,
                action,
            }
        }
        ["service", ..] => {
            return Err("Kies service on, service off, service status of service socket.".into());
        }
        [which @ ("yes" | "rights" | "manage"), ref rest @ ..] => {
            let turn = match *rest {
                ["on"] => Turn::On,
                ["off"] => Turn::Off,
                ["status"] => Turn::Status,
                _ => return Err(format!("Kies {which} on, {which} off of {which} status.")),
            };
            Command::Switch {
                env_file: options.env_file()?,
                which: match which {
                    "yes" => Which::Bookings,
                    "rights" => Which::Rights,
                    _ => Which::Companies,
                },
                turn,
            }
        }
        ["resume"] => Command::Resume {
            env_file: options.env_file()?,
        },
        ["account", ref rest @ ..] => {
            let action = match *rest {
                ["list"] => Action::List,
                ["add", label] => Action::Add {
                    label: label.to_owned(),
                    username: options
                        .take("username")?
                        .ok_or("account add vraagt --username <gebruikersnaam>.")?,
                    levels: options.levels()?,
                },
                ["password", label] => Action::Password {
                    label: label.to_owned(),
                    username: options.take("username")?,
                },
                ["rights", label] => Action::Rights {
                    label: label.to_owned(),
                    levels: options.levels()?,
                },
                ["card", label, "on"] => Action::Card {
                    label: label.to_owned(),
                    on: true,
                },
                ["card", label, "off"] => Action::Card {
                    label: label.to_owned(),
                    on: false,
                },
                ["remove", label] => Action::Remove {
                    label: label.to_owned(),
                },
                ["import"] => Action::Import,
                _ => {
                    return Err(
                        "Kies account list, add <naam>, password <naam>, rights <naam>, card <naam> on of off, remove <naam> of import. Een naam met spaties staat tussen aanhalingstekens."
                            .into(),
                    );
                }
            };
            Command::Account {
                env_file: options.env_file()?,
                action,
            }
        }
        ["history", ref rest @ ..] => {
            let action = match *rest {
                ["open"] => HistoryAction::Open,
                ["settle", id] => HistoryAction::Settle(
                    id.parse()
                        .map_err(|_| format!("{id:?} is geen nummer van een voorstel."))?,
                ),
                ["clear"] => HistoryAction::Clear,
                _ => return Err("Kies history open, settle <nummer> of clear.".into()),
            };
            Command::History {
                env_file: options.env_file()?,
                action,
            }
        }
        ["requests", "clear"] => Command::History {
            env_file: options.env_file()?,
            action: HistoryAction::ClearRequests,
        },
        ["requests", ..] => return Err("Kies requests clear.".into()),
        [first, ..] => return Err(format!("eb-mcp-server kent {first:?} niet.")),
    };
    options.done()?;
    Ok(command)
}

/// The settings of a run: the process's environment, and the settings file behind it.
struct Settings {
    file: BTreeMap<String, String>,
}

impl Settings {
    fn load(env_file: Option<&Path>) -> Result<Self, String> {
        Ok(Self {
            file: match env_file {
                Some(path) => envfile::read(path)?,
                None => BTreeMap::new(),
            },
        })
    }

    /// A setting as this process has it: its environment first, then the file.
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name)
            .ok()
            .or_else(|| self.file.get(name).cloned())
    }

    /// A setting as the service will have it. A service manager starts the server with next to no
    /// environment, so only the file counts, and the user's folder.
    fn service_var(&self, name: &str) -> Option<String> {
        self.file
            .get(name)
            .cloned()
            .or_else(|| (name == "HOME").then(|| std::env::var(name).ok()).flatten())
    }
}

#[tokio::main]
async fn main() {
    let command = match parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("{message}\n\n{USAGE}");
            std::process::exit(64);
        }
    };
    let status = match command {
        Command::Version => {
            println!("eb-mcp-server {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Command::Help => {
            println!("{USAGE}");
            0
        }
        Command::Serve {
            env_file,
            owner_approval,
            tool_prefix,
        } => serve(env_file, owner_approval, tool_prefix).await,
        Command::ServiceOn { env_file } => report(service_on(env_file).await),
        Command::ServiceOff => report(service_off()),
        Command::ServiceStatus => report(service_status().await),
        Command::Socket { env_file, action } => report(socket(env_file, action).await),
        Command::Switch {
            env_file,
            which,
            turn,
        } => report(switch(env_file, which, turn)),
        Command::Resume { env_file } => report(resume(env_file)),
        Command::Account { env_file, action } => report(account(env_file, action)),
        Command::History { env_file, action } => report(history(env_file, action)),
    };
    std::process::exit(status);
}

/// The exit status of a command that printed its own answer, or its error with status 1.
fn report(outcome: Result<i32, String>) -> i32 {
    outcome.unwrap_or_else(|message| {
        eprintln!("{message}");
        1
    })
}

async fn serve(
    env_file: Option<PathBuf>,
    owner_approval: bool,
    tool_prefix: Option<String>,
) -> i32 {
    let _ = log::set_logger(&server::StderrLog);
    log::set_max_level(log::LevelFilter::Info);
    let found = Settings::load(env_file.as_deref())
        .and_then(|settings| server::Config::from(|name| settings.var(name)));
    let (mut config, accounts) = match found {
        Ok(found) => found,
        Err(e) => {
            log::error!("{e}");
            return 2;
        }
    };
    if let Some(prefix) = tool_prefix {
        config.tool_prefix = prefix;
    }
    if owner_approval && let Err(e) = server::approved_by_owner(&mut config, env_file.as_deref()) {
        log::error!("{e} De server start niet: akkoord van de eigenaar zou hier niets beschermen.");
        return 2;
    }
    if let Err(e) = server::run(config, accounts).await {
        log::error!("{e}");
        return 1;
    }
    0
}

/// The settings file as the service names it: its full path, followed through its links.
fn full_path(env_file: &Path) -> Result<PathBuf, String> {
    std::fs::canonicalize(env_file).map_err(|e| {
        format!(
            "Het instellingenbestand {} is er niet: {e}",
            env_file.display()
        )
    })
}

/// How long `service on` waits for the server it started to answer.
const ANSWER_TRIES: u32 = 30;
const ANSWER_PAUSE: Duration = Duration::from_millis(500);

async fn service_on(env_file: Option<PathBuf>) -> Result<i32, String> {
    let existing = background::installed()?;
    // Without a file named, the one the service already runs with: `service on` after an update just
    // starts the new program.
    let env_file = match env_file {
        Some(file) => Some(file),
        None => existing
            .and_then(|service| service.runs)
            .and_then(|runs| runs.env_file),
    };
    let env_file = env_file.as_deref().map(full_path).transpose()?;
    let settings = Settings::load(env_file.as_deref())?;
    // Checked as the service will read them: a service that cannot start would be started again and again.
    let (config, accounts) = match server::Config::from(|name| settings.service_var(name)) {
        Ok(found) => found,
        Err(e) => {
            eprintln!("De dienst is niet aangezet: {e}.");
            eprintln!(
                "{}",
                match env_file {
                    Some(_) =>
                        "De dienst leest alleen het instellingenbestand, niet de omgeving van deze terminal.",
                    None =>
                        "Geef de instellingen mee: eb-mcp-server service on --env-file <bestand>",
                }
            );
            return Ok(2);
        }
    };
    if let Some(file) = &env_file
        && envfile::readable_by_others(file)
    {
        eprintln!(
            "Let op: anderen op deze computer kunnen {} lezen, en daar staat het token in. Maak het alleen voor jou leesbaar: chmod 600 {}",
            file.display(),
            file.display()
        );
    }
    let credentials = eb_mcp_core::creds::ServerCredentials {
        passwords: server::password_store(&config.data, config.passwords),
        environment: config.credentials,
    };
    let missing = admin::without_credentials(&accounts, &credentials);
    let exe = std::env::current_exe()
        .map_err(|e| format!("Het pad van dit programma is niet te vinden: {e}"))?;
    let file = background::enable(&exe, env_file.as_deref())?;
    println!("De dienst staat aan: {}", file.display());
    println!("Datamap: {}", config.data.display());
    if !missing.is_empty() {
        println!(
            "Zonder inloggegevens: {}. Geef ze met: eb-mcp-server account password <naam>",
            missing.join(", ")
        );
    }
    let mut health = Health::Silent;
    for _ in 0..ANSWER_TRIES {
        health = server::ask_health(config.listen).await;
        if matches!(health, Health::Version(_)) {
            break;
        }
        tokio::time::sleep(ANSWER_PAUSE).await;
    }
    let address = server::local_address(config.listen);
    let log = background::log_hint();
    match health {
        Health::Version(version) if version == env!("CARGO_PKG_VERSION") => {
            println!(
                "eb-mcp-server {version} antwoordt op http://{address}{}",
                eb_mcp_core::mcp::PATH
            );
            Ok(0)
        }
        Health::Version(version) => {
            eprintln!(
                "Op {address} antwoordt eb-mcp-server {version}, niet dit programma ({}): daar draait nog een andere server, dus de dienst krijgt de poort niet. Stop die eerst. Log van de dienst: {log}",
                env!("CARGO_PKG_VERSION")
            );
            Ok(1)
        }
        Health::Other(status) => {
            eprintln!(
                "Op {address} antwoordt iets anders dan deze dienst (HTTP {status}): een container of een versie voor 0.9.1 houdt de poort bezet, dus de dienst krijgt hem niet. Stop die eerst. Log van de dienst: {log}"
            );
            Ok(1)
        }
        Health::Silent => {
            eprintln!("De dienst antwoordt nog niet op {address}. Kijk waarom in: {log}");
            Ok(1)
        }
    }
}

fn service_off() -> Result<i32, String> {
    if background::disable()? {
        println!("De dienst is gestopt en weggehaald. De instellingen en de datamap staan er nog.");
    } else {
        println!("Er was geen dienst.");
    }
    Ok(0)
}

async fn service_status() -> Result<i32, String> {
    let service = background::installed()?;
    let runs = service.as_ref().and_then(|service| service.runs.clone());
    let running = service.as_ref().is_some_and(|service| service.running);
    println!(
        "Dienst:        {}",
        match &service {
            None => "niet aangezet (eb-mcp-server service on --env-file <bestand>)",
            Some(service) if service.running => "draait",
            Some(_) => "aangezet, maar draait niet",
        }
    );
    if let Some(service) = &service {
        println!("Bestand:       {}", service.file.display());
    }
    if let Some(runs) = &runs {
        println!("Programma:     {}", runs.program.display());
    }
    let env_file = runs.and_then(|runs| runs.env_file);
    println!(
        "Instellingen:  {}",
        env_file
            .as_ref()
            .map_or("(geen bestand)".to_owned(), |file| file
                .display()
                .to_string())
    );
    let settings = Settings::load(env_file.as_deref())?;
    // The address the service binds when there is one, else the one this terminal's settings name.
    let listen = match service {
        Some(_) => server::listen_address(&|name: &str| settings.service_var(name))?,
        None => server::listen_address(&|name: &str| settings.var(name))?,
    };
    let address = server::local_address(listen);
    println!("Adres:         http://{address}{}", eb_mcp_core::mcp::PATH);
    let health = server::ask_health(listen).await;
    println!(
        "Antwoord:      {}",
        match &health {
            Health::Version(version) => format!("eb-mcp-server {version}"),
            Health::Other(status) => format!(
                "iets anders dan eb-mcp-server 0.9.1 of nieuwer (HTTP {status}): een oudere versie, een container daarvan of een ander programma"
            ),
            Health::Silent => "niets".to_owned(),
        }
    );
    println!("Dit programma: eb-mcp-server {}", env!("CARGO_PKG_VERSION"));
    println!("Log:           {}", background::log_hint());
    Ok(match health {
        Health::Version(_) if running => 0,
        _ => 1,
    })
}

/// The password for `label`: asked twice without showing it when a person types, else one line of the
/// standard input.
fn read_password(label: &str) -> Result<String, String> {
    if std::io::stdin().is_terminal() {
        let ask = |prompt: String| {
            rpassword::prompt_password(prompt)
                .map_err(|e| format!("Het wachtwoord is niet te lezen: {e}"))
        };
        let first = ask(format!("Wachtwoord van {label} bij e-Boekhouden: "))?;
        let second = ask("Nog een keer: ".to_owned())?;
        if first != second {
            return Err("De twee wachtwoorden zijn niet gelijk. Er is niets gewijzigd.".into());
        }
        return Ok(first);
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| format!("Het wachtwoord is niet te lezen van de standaardinvoer: {e}"))?;
    Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

/// The settings a command works with: those of the file named, or of the one the service runs with.
fn settings_of(
    env_file: Option<PathBuf>,
    service: Option<&background::Service>,
) -> Result<Settings, String> {
    let env_file = match env_file {
        Some(file) => Some(full_path(&file)?),
        None => service
            .and_then(|service| service.runs.as_ref())
            .and_then(|runs| runs.env_file.clone()),
    };
    Settings::load(env_file.as_deref())
}

/// The data folder a command works in. What root writes there the server of another user could not read, so root gives the command as that
/// user.
fn data_of(var: &impl Fn(&str) -> Option<String>) -> Result<PathBuf, String> {
    let data = server::data_folder(var)?;
    if envfile::of_another(&data) {
        return Err(format!(
            "De datamap {} is van een andere gebruiker. Geef deze opdracht als die gebruiker: /usr/bin/sudo -u <gebruiker> <het hele pad van eb-mcp-server> ...",
            data.display()
        ));
    }
    Ok(data)
}

const BOOKINGS_OFF: &str = "De extra mogelijkheid om boekingen in Gideon goed te keuren staat uit. Goedkeuren via --owner-approval en andere acties in Gideon blijven apart geregeld.";

/// What can be done with a yes in Gideon (owner/switch.rs). Also while the server runs: it looks at the disk each time.
fn switch(env_file: Option<PathBuf>, which: Which, turn: Turn) -> Result<i32, String> {
    use eb_mcp_core::owner::{door, switch};
    let service = background::installed().ok().flatten();
    let settings = settings_of(env_file, service.as_ref())?;
    let data = data_of(&|name: &str| settings.var(name))?;
    let (switch, name) = match which {
        Which::Bookings => (&switch::BOOKINGS, "yes"),
        Which::Rights => (&switch::RIGHTS, "rights"),
        Which::Companies => (&switch::COMPANIES, "manage"),
    };
    match (turn, which) {
        (Turn::On, Which::Bookings) => {
            switch.on(&data)?;
            println!(
                "Aan: de eigenaar kan wat wacht nu ook in Gideon goedkeuren, op de telefoon. De vraag in de chat blijft: het eerste antwoord telt. Meer rechten en een bedrijf weghalen gaan hier niet mee open."
            );
            println!(
                "Zet dit pas aan als de app van Gideon op de telefoon boekingen laat zien. Wat te lang is voor een vraag in de chat wacht dan op Gideon."
            );
            if !matches!(door::door(&data), Ok(Some(_))) {
                println!(
                    "De socket voor Gideon staat nog uit, dus Gideon ziet hier niets van: eb-mcp-server service socket on --user <gebruiker van Gideon>."
                );
            }
        }
        (Turn::On, Which::Rights) => {
            switch.on(&data)?;
            println!(
                "Aan: in Gideon kan de eigenaar agents meer toestaan in een bedrijf, met een ja op de telefoon. Met zo'n ja kan boeken of verwijderen ook zonder vraag gaan, als hij dat kiest. Versturen en ingrijpend vragen altijd akkoord."
            );
        }
        (Turn::On, Which::Companies) => {
            switch.on(&data)?;
            println!(
                "Aan: in Gideon kan de eigenaar met het wachtwoord van Gideon een bedrijf weghalen uit EB MCP. Boekingen en meer rechten gaan hier niet mee open."
            );
        }
        (Turn::Off, Which::Bookings) => {
            switch.off(&data)?;
            println!("{BOOKINGS_OFF}");
        }
        (Turn::Off, Which::Rights) => {
            switch.off(&data)?;
            println!(
                "Uit: in Gideon kan een recht alleen omlaag. Wat agents nu mogen blijft zoals het is."
            );
        }
        (Turn::Off, Which::Companies) => {
            switch.off(&data)?;
            println!("Uit: in Gideon kan niemand een bedrijf weghalen uit EB MCP.");
        }
        (Turn::Status, _) => {
            let stands = switch.status(&data)?;
            match (&stands.why_not, stands.is_on) {
                (_, false) => println!("Uit. eb-mcp-server {name} on zet het aan."),
                (None, true) => println!("Aan."),
                (Some(why), true) => println!("Aan, maar het werkt niet: {why}"),
            }
            say_a_stop(&data, which, stands.why_not.is_none());
            return Ok(i32::from(!stands.is_on || stands.why_not.is_some()));
        }
    }
    let can_check = switch.status(&data)?.why_not.is_none();
    say_a_stop(&data, which, can_check);
    Ok(0)
}

/// A stop is there whether the switch is on or not. `ends_in_gideon`: a yes can be checked, so the phone ends it.
fn say_a_stop(data: &std::path::Path, which: Which, ends_in_gideon: bool) {
    use eb_mcp_core::yes::{Stopped, stopped};
    let is = stopped(data);
    if which != Which::Bookings || !is.holds() {
        return;
    }
    // One that is damaged, or cannot be read, is for this command alone.
    let ends = match ends_in_gideon && matches!(is, Stopped::At(_)) {
        true => "In Gideon kun je weer laten verdergaan, of hier met eb-mcp-server resume.",
        false => "Weer verdergaan kan alleen hier: eb-mcp-server resume.",
    };
    println!("Let op: EB MCP is gestopt, ook voor de vraag in de chat. {ends}");
}

/// Also while the server runs: it looks at the disk each time.
fn resume(env_file: Option<PathBuf>) -> Result<i32, String> {
    let service = background::installed().ok().flatten();
    let settings = settings_of(env_file, service.as_ref())?;
    let data = data_of(&|name: &str| settings.var(name))?;
    println!("{}", admin::resume(&data)?);
    Ok(0)
}

fn history(env_file: Option<PathBuf>, action: HistoryAction) -> Result<i32, String> {
    let service = background::installed().ok().flatten();
    let settings = settings_of(env_file, service.as_ref())?;
    let data = data_of(&|name: &str| settings.var(name))?;
    println!(
        "{}",
        match action {
            HistoryAction::Open => admin::history_open(&data)?,
            HistoryAction::Settle(id) => admin::history_settle(&data, id)?,
            HistoryAction::Clear => admin::history_clear(&data)?,
            HistoryAction::ClearRequests => admin::requests_clear(&data)?,
        }
    );
    Ok(0)
}

/// The socket for an app of the owner that runs as another user (owner/door.rs). The server sees within seconds what is set here.
async fn socket(env_file: Option<PathBuf>, action: SocketAction) -> Result<i32, String> {
    use eb_mcp_core::owner::door::{self, Door};
    let service = background::installed().ok().flatten();
    let settings = settings_of(env_file, service.as_ref())?;
    let data = data_of(&|name: &str| settings.var(name))?;
    let is_off = "De socket staat uit: eb-mcp-server service socket on --user <naam> zet hem aan.";
    match action {
        SocketAction::On { user } => {
            let new = Door::of(&user, Path::new(door::FOLDER))?;
            door::on(&data, &new)?;
            println!(
                "De socket staat aan voor {user}: {}",
                new.socket().display()
            );
            println!(
                "Het geheim staat in {}, en alleen {user} kan het lezen.",
                new.secret_file().display()
            );
            println!(
                "Een app van {user} kan daarmee zien wat er wacht, het weigeren en het terugsturen. Akkoord geven kan er pas na eb-mcp-server yes on."
            );
        }
        SocketAction::Off => {
            let left = door::off(&data)?;
            println!("De socket staat uit.");
            if let Some(left) = left {
                eprintln!("{left}");
            }
        }
        SocketAction::Renew => {
            let door = door::door(&data)?.ok_or(is_off)?;
            door.renew()?;
            println!("Er is een nieuw geheim. Het vorige werkt niet meer.");
        }
        SocketAction::Status => {
            let Some(door) = door::door(&data)? else {
                println!("{is_off}");
                return Ok(1);
            };
            println!("Gebruiker:     {}", door.user);
            println!("Socket:        {}", door.socket().display());
            let open = door.is_open().await;
            match &open {
                Ok(()) => println!("Antwoord:      open"),
                Err(why) => println!("Antwoord:      dicht. {why}"),
            }
            return Ok(i32::from(open.is_err()));
        }
    }
    Ok(0)
}

fn account(env_file: Option<PathBuf>, action: Action) -> Result<i32, String> {
    let service = background::installed().ok().flatten();
    let settings = settings_of(env_file, service.as_ref())?;
    let var = |name: &str| settings.var(name);
    let data = data_of(&var)?;
    let accounts = server::open_accounts(&data)?;
    let kept = server::Passwords::from(&var)?;
    let passwords = server::password_store(&data, kept);
    let environment = server::credentials_given(&accounts, &var);
    let kept_in = kept.name();
    // Whether a server that runs has to read the list again.
    let mut list_changed = true;
    let said = match action {
        Action::List => {
            list_changed = false;
            admin::list(&accounts, passwords.as_ref(), &environment, kept_in)
        }
        Action::Add {
            label,
            username,
            levels,
        } => {
            let rights = admin::with_levels(Rights::OFF, &levels)?;
            let password = read_password(&label)?;
            admin::add(
                &accounts,
                passwords.as_ref(),
                &label,
                &username,
                &password,
                rights,
                kept_in,
            )?
        }
        Action::Password { label, username } => {
            // Found first, so a wrong name is said before the password is asked.
            let found = admin::find(&accounts, &label)?;
            // The password itself is read at each sign-in; only a new username changes the list.
            list_changed =
                username.is_some() || found.store != eb_mcp_core::accounts::Store::System;
            let password = read_password(&found.label)?;
            admin::set_password(
                &accounts,
                passwords.as_ref(),
                &label,
                username.as_deref(),
                &password,
                kept_in,
            )?
        }
        Action::Rights { label, levels } => {
            list_changed = !levels.is_empty();
            admin::set_rights(&accounts, &label, &levels)?
        }
        Action::Card { label, on } => {
            list_changed = true;
            admin::set_card(&accounts, &label, on)?
        }
        Action::Remove { label } => admin::remove(&accounts, passwords.as_ref(), &label)?,
        Action::Import => admin::import(&accounts, passwords.as_ref(), &environment, kept_in)?,
    };
    println!("{said}");
    if !list_changed {
        return Ok(0);
    }
    // A server that runs reads the list again within a minute. One of before 0.11 holds the list as it read it, and writes that back.
    match service {
        Some(service) if service.running => match service.runs {
            Some(runs) => {
                background::enable(&runs.program, runs.env_file.as_deref())?;
                println!("De dienst is opnieuw gestart en leest de nieuwe lijst.");
            }
            None => println!(
                "Een server die al draait leest de lijst binnen een minuut. Is hij van voor versie 0.11, start hem dan nu opnieuw (eb-mcp-server service on)."
            ),
        },
        _ => println!(
            "Een server die op deze lijst draait leest haar binnen een minuut. Is hij van voor versie 0.11, start hem dan nu opnieuw: die schrijft anders zijn eigen versie terug."
        ),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(|a| (*a).to_owned()))
    }

    #[test]
    fn serves_without_arguments_and_refuses_what_it_does_not_know() {
        let serve = |env_file: Option<&str>, owner_approval| {
            Ok(Command::Serve {
                env_file: env_file.map(PathBuf::from),
                owner_approval,
                tool_prefix: None,
            })
        };
        assert_eq!(of(&[]), serve(None, false));
        assert_eq!(
            of(&["serve", "--tool-prefix", "e_boekhouden__"]),
            Ok(Command::Serve {
                env_file: None,
                owner_approval: false,
                tool_prefix: Some("e_boekhouden__".into()),
            })
        );
        // It has no value, and stands for nothing but serving.
        for args in [
            ["serve", "--owner-approval", "--env-file", "/etc/eb"],
            ["serve", "--env-file", "/etc/eb", "--owner-approval"],
        ] {
            assert_eq!(of(&args), serve(Some("/etc/eb"), true));
        }
        for none in [
            &["service", "on", "--owner-approval"][..],
            &["account", "list", "--owner-approval"],
            &["serve", "--owner-approval", "--owner-approval"],
            &["serve", "--owner-approval=ja"],
            &["serve", "--owner-approval", "ja"],
            &["serve", "--tool-prefix", "e boekhouden"],
            &["serve", "--tool-prefix"],
            &["service", "on", "--tool-prefix", "e_boekhouden__"],
        ] {
            assert!(of(none).is_err(), "{none:?}");
        }
        assert_eq!(
            of(&["serve", "--env-file", "/etc/eb"]),
            serve(Some("/etc/eb"), false)
        );
        assert_eq!(of(&["--env-file=/etc/eb"]), serve(Some("/etc/eb"), false));
        assert_eq!(of(&["--version"]), Ok(Command::Version));
        assert_eq!(of(&["-V"]), Ok(Command::Version));
        assert_eq!(of(&["help"]), Ok(Command::Help));
        assert!(of(&["start"]).unwrap_err().contains("\"start\""));
        assert!(of(&["--version", "x"]).is_err());
        assert!(
            of(&["serve", "--port", "1"])
                .unwrap_err()
                .contains("--port")
        );
        assert!(
            of(&["serve", "--env-file"])
                .unwrap_err()
                .contains("mist een waarde")
        );
        assert!(
            of(&["--env-file", "a", "--env-file", "b"])
                .unwrap_err()
                .contains("twee keer")
        );
    }

    #[test]
    fn reads_the_service_commands() {
        assert_eq!(
            of(&["service", "on"]),
            Ok(Command::ServiceOn { env_file: None })
        );
        assert_eq!(
            of(&["service", "on", "--env-file", "env"]),
            Ok(Command::ServiceOn {
                env_file: Some("env".into())
            })
        );
        assert_eq!(of(&["service", "off"]), Ok(Command::ServiceOff));
        assert_eq!(of(&["service", "status"]), Ok(Command::ServiceStatus));
        assert!(of(&["service"]).is_err());
        assert!(of(&["service", "restart"]).is_err());
        let socket = |action| {
            Ok(Command::Socket {
                env_file: None,
                action,
            })
        };
        let user = "_gideon".to_owned();
        assert_eq!(
            of(&["service", "socket", "on", "--user", "_gideon"]),
            socket(SocketAction::On { user })
        );
        assert_eq!(
            of(&["service", "socket", "renew"]),
            socket(SocketAction::Renew)
        );
        assert!(of(&["service", "socket", "on"]).is_err(), "for whom");
        for (name, which) in [
            ("yes", Which::Bookings),
            ("rights", Which::Rights),
            ("manage", Which::Companies),
        ] {
            for (word, turn) in [
                ("on", Turn::On),
                ("off", Turn::Off),
                ("status", Turn::Status),
            ] {
                assert_eq!(
                    of(&[name, word, "--env-file", "env"]),
                    Ok(Command::Switch {
                        env_file: Some("env".into()),
                        which,
                        turn,
                    })
                );
            }
        }
        for wrong in [
            &["yes"][..],
            &["yes", "ja"],
            &["yes", "on", "off"],
            &["yes", "on", "--owner-approval"],
            &["rights"],
            &["rights", "on", "off"],
            &["manage"],
            &["manage", "ja"],
            &["manage", "on", "off"],
            &["manage", "on", "--owner-approval"],
        ] {
            assert!(of(wrong).is_err(), "{wrong:?}");
        }
        assert!(of(&["service", "socket"]).is_err());
        assert!(of(&["service", "socket", "off", "--user", "_gideon"]).is_err());
        assert!(of(&["service", "off", "--env-file", "env"]).is_err());
    }

    /// What it says of a yes in Gideon is how that is turned on.
    #[test]
    fn the_help_says_how_gideon_can_approve() {
        assert!(BOOKINGS_OFF.contains("boekingen") && BOOKINGS_OFF.contains("--owner-approval"));
        assert!(USAGE.contains("pas na eb-mcp-server yes on"));
        let socket = USAGE.split("service socket on").nth(1).unwrap();
        assert!(!socket.contains("--owner-approval"), "that one is for root");
    }

    #[test]
    fn reads_the_history_commands() {
        let history = |action, env_file: Option<&str>| {
            Ok(Command::History {
                env_file: env_file.map(PathBuf::from),
                action,
            })
        };
        assert_eq!(of(&["history", "open"]), history(HistoryAction::Open, None));
        assert_eq!(
            of(&["history", "settle", "12", "--env-file", "env"]),
            history(HistoryAction::Settle(12), Some("env"))
        );
        assert_eq!(
            of(&["history", "clear"]),
            history(HistoryAction::Clear, None)
        );
        assert_eq!(
            of(&["requests", "clear"]),
            history(HistoryAction::ClearRequests, None)
        );
        for wrong in [
            &["requests"][..],
            &["requests", "open"],
            &["history"],
            &["history", "settle"],
            &["history", "settle", "alles"],
            &["history", "clear", "12"],
        ] {
            assert!(of(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn reads_the_account_commands() {
        assert_eq!(
            of(&["account", "list"]),
            Ok(Command::Account {
                env_file: None,
                action: Action::List
            })
        );
        assert_eq!(
            of(&[
                "account",
                "add",
                "Test B.V.",
                "--username",
                "a@b.nl",
                "--change",
                "auto",
                "--send",
                "vragen",
                "--env-file",
                "env"
            ]),
            Ok(Command::Account {
                env_file: Some("env".into()),
                action: Action::Add {
                    label: "Test B.V.".into(),
                    username: "a@b.nl".into(),
                    levels: vec![(Kind::Change, Level::Auto), (Kind::Send, Level::Ask)],
                }
            })
        );
        assert!(
            of(&["account", "add", "Test"])
                .unwrap_err()
                .contains("--username")
        );
        assert!(
            of(&[
                "account",
                "add",
                "Test",
                "--username",
                "a",
                "--change",
                "ja"
            ])
            .is_err()
        );
        assert_eq!(
            of(&["account", "password", "Test"]),
            Ok(Command::Account {
                env_file: None,
                action: Action::Password {
                    label: "Test".into(),
                    username: None
                }
            })
        );
        assert_eq!(
            of(&["account", "rights", "Test", "--delete=off"]),
            Ok(Command::Account {
                env_file: None,
                action: Action::Rights {
                    label: "Test".into(),
                    levels: vec![(Kind::Delete, Level::Off)],
                }
            })
        );
        assert_eq!(
            of(&["account", "remove", "Test"]),
            Ok(Command::Account {
                env_file: None,
                action: Action::Remove {
                    label: "Test".into()
                }
            })
        );
        assert_eq!(
            of(&["account", "card", "Test", "on"]),
            Ok(Command::Account {
                env_file: None,
                action: Action::Card {
                    label: "Test".into(),
                    on: true
                }
            })
        );
        assert!(of(&["account", "card", "Test"]).is_err());
        assert!(of(&["account", "card", "Test", "aan"]).is_err());
        assert!(of(&["account", "remove", "Test", "--username", "a"]).is_err());
        assert!(of(&["account", "remove", "Twee", "Woorden"]).is_err());
        assert!(of(&["account"]).is_err());
    }

    /// The service reads the file only: a token that is just in this terminal must not make the check pass.
    #[test]
    fn the_service_sees_the_file_and_not_this_terminals_environment() {
        let settings = Settings {
            file: [("EB_MCP_LISTEN".to_owned(), "127.0.0.1:1".to_owned())].into(),
        };
        assert_eq!(
            settings.service_var("EB_MCP_LISTEN").as_deref(),
            Some("127.0.0.1:1")
        );
        assert_eq!(settings.service_var("PATH"), None);
        assert_eq!(settings.var("PATH"), std::env::var("PATH").ok());
        assert_eq!(settings.service_var("HOME"), std::env::var("HOME").ok());
    }
}
