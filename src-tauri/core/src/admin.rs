//! Managing the accounts of `eb-mcp-server` from the command line (`eb-mcp-server account ...`): the list in
//! `accounts.json`, each account's rights, and its password in the server's own store
//! (`server::password_store`). The app has its Accounts window for this; a server has none.
//!
//! Every function works on the stores it is given and answers with the text for the person at the command
//! line, so the tests run against a folder of their own and a store in memory. Nothing here prints or keeps
//! a password anywhere but in the store.
//!
//! A server that runs read the list when it started: a new account, a removed one and changed rights count
//! after a restart. A password is read at each sign-in, so a new one counts at once.

use std::collections::HashMap;

use uuid::Uuid;

use crate::accounts::{Account, AccountInput, AccountStore, Kind, Level, Rights, Store};
use crate::approvals::{self, Approvals, Record};
use crate::creds::{self, ServerCredentials};
use crate::secrets::SecretStore;

/// Ends a stop, also one that cannot be read: that one only the administrator undoes. What was agreed to before it stays worth nothing.
pub fn resume(data: &std::path::Path) -> Result<String, String> {
    use crate::yes::{Stopped, lift, stopped};
    let there = stopped(data);
    if there == Stopped::No {
        return Ok("EB MCP is niet gestopt.".into());
    }
    match lift(data, there) {
        Ok(true) => {
            Ok("EB MCP gaat weer verder. Een akkoord van voor het stoppen telt niet meer.".into())
        }
        Ok(false) => Err("Er werd net iets aan het stoppen gewijzigd. Probeer het opnieuw.".into()),
        Err(why) => Err(format!("Het stoppen is niet op te heffen: {why}")),
    }
}

/// The history of approvals in `data`, with the folder for this program alone. A server that runs has it, and has to stop first.
fn history(data: &std::path::Path) -> Result<Approvals, String> {
    if !approvals::history_file(data).exists() {
        return Err(format!(
            "In {} staat geen geschiedenis van akkoorden.",
            data.display()
        ));
    }
    opened(data)
}

fn opened(data: &std::path::Path) -> Result<Approvals, String> {
    use crate::proposals::NotOpen;
    let history = Approvals::default();
    history.open_in(data).map_err(|why| match why {
        NotOpen::InUse => {
            "De server draait en gebruikt deze map. Zet hem eerst uit (eb-mcp-server service off), en daarna weer aan.".to_owned()
        }
        NotOpen::Failed(why) => why,
    })?;
    Ok(history)
}

/// The changes nobody knows the outcome of, and that nobody said to have looked at: those keep their contents.
pub fn history_open(data: &std::path::Path) -> Result<String, String> {
    let lines: Vec<String> = history(data)?
        .history(None)
        .into_iter()
        .filter(Record::to_settle)
        .map(|record| {
            let proposal = record.proposal;
            format!(
                "{}  {}  {}  {}",
                proposal.id,
                approvals::moment(proposal.asked_at),
                proposal.account,
                proposal.title
            )
        })
        .collect();
    if lines.is_empty() {
        return Ok("Er is niets onbekend dat nog moet worden nagekeken.".into());
    }
    Ok(format!(
        "Van deze wijzigingen is niet bekend of ze zijn uitgevoerd. Kijk in e-Boekhouden, en meld ze daarna af met: eb-mcp-server history settle <nummer>\n{}",
        lines.join("\n")
    ))
}

/// The user looked what became of one of those.
pub fn history_settle(data: &std::path::Path, id: u64) -> Result<String, String> {
    let history = history(data)?;
    history.settle(id, crate::state::now_ms())?;
    history.save()?;
    Ok(format!(
        "Voorstel {id} is nagekeken. Vanaf nu telt de bewaartijd van zijn inhoud."
    ))
}

/// Leegmaken from the command line.
pub fn history_clear(data: &std::path::Path) -> Result<String, String> {
    let gone = history(data)?.clear()?;
    Ok(format!(
        "{gone} wijzigingen zijn uit de geschiedenis gehaald. Wat wacht of onbekend is, blijft staan. In de verzoeken staan de teksten nog, tot hun bewaartijd voorbij is; ook die leeg je met: eb-mcp-server requests clear. Exports en back-ups ruimt EB MCP niet op."
    ))
}

/// Leegmaken of the request log from the command line.
pub fn requests_clear(data: &std::path::Path) -> Result<String, String> {
    let file = crate::logstore::log_file(data);
    if !file.exists() {
        return Err(format!("In {} staan geen verzoeken.", data.display()));
    }
    // Its lock says that no server runs here.
    let history = opened(data)?;
    let log = crate::reqlog::RequestLog::default();
    log.open_with(file, &history.waiting_log_ids());
    let gone = log.len();
    if log.clear().is_err() {
        return Err("De verzoeken konden niet worden geschreven, dus ze staan er nog. Kijk of de datamap vol is of niet te beschrijven.".into());
    }
    Ok(format!(
        "{gone} verzoeken zijn verwijderd. De tellingen blijven staan. Exports en back-ups ruimt EB MCP niet op."
    ))
}

/// The level a word at the command line means: the words of `accounts.json`, and the Dutch ones.
pub fn level(word: &str) -> Result<Level, String> {
    match word.trim().to_ascii_lowercase().as_str() {
        "off" | "uit" => Ok(Level::Off),
        "ask" | "vragen" => Ok(Level::Ask),
        "auto" => Ok(Level::Auto),
        other => Err(format!(
            "{other:?} is geen niveau. Kies uit off (uit), ask (vragen) of auto."
        )),
    }
}

fn level_word(level: Level) -> &'static str {
    match level {
        Level::Off => "uit",
        Level::Ask => "vragen",
        Level::Auto => "auto",
    }
}

/// `rights` with `changes` applied. A kind that leaves e-Boekhouden or reaches far never goes without
/// approval (`Kind::most`), also not from the command line.
pub fn with_levels(mut rights: Rights, changes: &[(Kind, Level)]) -> Result<Rights, String> {
    for &(kind, level) in changes {
        if level == Level::Auto && kind.most() != Level::Auto {
            return Err(format!(
                "{} kan niet op auto: dat gaat nooit zonder akkoord. Kies off of ask.",
                kind.name()
            ));
        }
        *rights.of(kind) = level;
    }
    Ok(rights)
}

fn rights_line(rights: Rights) -> String {
    Kind::ALL
        .iter()
        .map(|&kind| format!("{} {}", kind.name(), level_word(rights.level(kind))))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The account `name` means: its label, whatever the case, or its id.
pub fn find(accounts: &AccountStore, name: &str) -> Result<Account, String> {
    let name = name.trim();
    let list = accounts.list();
    list.iter()
        .find(|a| a.label.eq_ignore_ascii_case(name) || a.id.to_string() == name)
        .cloned()
        .ok_or_else(|| match list.len() {
            0 => format!("Er is geen account {name:?}: de lijst is nog leeg."),
            _ => format!(
                "Er is geen account {name:?}. Kies uit: {}.",
                list.iter()
                    .map(|a| a.label.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
}

/// The accounts, each with its rights and where its credentials come from. Never a password.
pub fn list(
    accounts: &AccountStore,
    passwords: &dyn SecretStore,
    environment: &HashMap<Uuid, (String, String)>,
    kept_in: &str,
) -> String {
    let all = accounts.list();
    if all.is_empty() {
        return "Er staan nog geen accounts in de lijst. Voeg er een toe met: eb-mcp-server account add <naam> --username <gebruikersnaam>".to_owned();
    }
    let mut out = String::new();
    for account in all {
        let (username, credentials) = match environment.get(&account.id) {
            Some((username, _)) => (username.clone(), "in de omgeving".to_owned()),
            None => {
                let kept = !account.username.trim().is_empty()
                    && passwords
                        .get(&creds::password_key(account.id))
                        .ok()
                        .flatten()
                        .is_some_and(|password| !password.is_empty());
                (
                    account.username.clone(),
                    if kept {
                        format!("wachtwoord in {kept_in}")
                    } else {
                        "ontbreken: geef ze met account password".to_owned()
                    },
                )
            }
        };
        out.push_str(&format!(
            "{}\n  gebruikersnaam  {}\n  administratie   {}\n  rechten         {}\n  akkoord         {}\n  inloggegevens   {}\n  id              {}\n",
            account.label,
            if username.is_empty() { "(geen)" } else { &username },
            account.administration.as_deref().unwrap_or("(nog niet ingelogd)"),
            rights_line(account.rights),
            card_line(account.card_first),
            credentials,
            account.id,
        ));
    }
    out.trim_end().to_owned()
}

/// Adds an account that signs in with `username` and `password`, with `rights` (read-only unless given).
pub fn add(
    accounts: &AccountStore,
    passwords: &dyn SecretStore,
    label: &str,
    username: &str,
    password: &str,
    rights: Rights,
    kept_in: &str,
) -> Result<String, String> {
    if password.is_empty() {
        return Err("Het wachtwoord is leeg.".into());
    }
    let label = label.trim();
    if accounts
        .list()
        .iter()
        .any(|a| a.label.eq_ignore_ascii_case(label))
    {
        return Err(format!("Er is al een account {label:?}."));
    }
    let account = accounts.add(AccountInput {
        label: label.to_owned(),
        username: username.to_owned(),
        store: Store::System,
        op_ref: None,
        op_title: None,
        op_vault: None,
        rights,
    })?;
    if let Err(e) = passwords.set(&creds::password_key(account.id), password) {
        // An account without its password would only fail at sign-in: it is taken off the list again.
        let _ = accounts.remove(account.id);
        return Err(format!(
            "Het wachtwoord is niet te bewaren in {kept_in}: {e}. Het account is niet toegevoegd."
        ));
    }
    Ok(format!(
        "{} is toegevoegd, met het wachtwoord in {kept_in}. Rechten: {}.",
        account.label,
        rights_line(account.rights)
    ))
}

/// Keeps `password` for the account, and its username when one is given. An account the app made for
/// 1Password signs in with a username and this password from then on: a server cannot ask 1Password.
pub fn set_password(
    accounts: &AccountStore,
    passwords: &dyn SecretStore,
    name: &str,
    username: Option<&str>,
    password: &str,
    kept_in: &str,
) -> Result<String, String> {
    if password.is_empty() {
        return Err("Het wachtwoord is leeg.".into());
    }
    let account = find(accounts, name)?;
    let username = username.map(str::trim).filter(|u| !u.is_empty());
    let known = match account.store {
        Store::System => !account.username.trim().is_empty(),
        // For 1Password the name in the list is the one read at the last check, for display only.
        Store::OnePassword => false,
    };
    if username.is_none() && !known {
        return Err(format!(
            "{} heeft nog geen gebruikersnaam om mee in te loggen: geef hem mee met --username.",
            account.label
        ));
    }
    if username.is_some() || account.store != Store::System {
        accounts.use_password(account.id, username)?;
    }
    passwords
        .set(&creds::password_key(account.id), password)
        .map_err(|e| format!("Het wachtwoord is niet te bewaren in {kept_in}: {e}"))?;
    Ok(format!(
        "Het wachtwoord van {} staat in {kept_in}. Het telt bij de volgende keer inloggen.",
        account.label
    ))
}

/// Whether a change that asks is first shown as a card in the chat for this account (`Account::card_first`).
pub fn set_card(accounts: &AccountStore, name: &str, on: bool) -> Result<String, String> {
    let account = accounts.set_card_first(find(accounts, name)?.id, on)?;
    Ok(format!("{}: {}.", account.label, card_line(on)))
}

fn card_line(on: bool) -> &'static str {
    match on {
        true => {
            "eerst de kaart in de chat, en meteen daarna de vraag om akkoord (in een app die geen kaarten toont komt de vraag meteen)"
        }
        false => "de vraag om akkoord komt meteen",
    }
}

/// Sets the levels in `changes` for the account and leaves its other rights as they were.
pub fn set_rights(
    accounts: &AccountStore,
    name: &str,
    changes: &[(Kind, Level)],
) -> Result<String, String> {
    let account = find(accounts, name)?;
    if changes.is_empty() {
        return Ok(format!(
            "Rechten van {}: {}.",
            account.label,
            rights_line(account.rights)
        ));
    }
    // Refuses what is never without approval.
    with_levels(account.rights, changes)?;
    let updated = accounts.name_levels(account.id, changes)?;
    Ok(format!(
        "Rechten van {}: {}.",
        updated.label,
        rights_line(updated.rights)
    ))
}

/// Takes the account off the list and its password out of the store.
pub fn remove(
    accounts: &AccountStore,
    passwords: &dyn SecretStore,
    name: &str,
) -> Result<String, String> {
    let account = find(accounts, name)?;
    accounts.remove(account.id)?;
    let forgotten = passwords.delete(&creds::password_key(account.id));
    Ok(match forgotten {
        Ok(()) => format!("{} is verwijderd, met zijn wachtwoord.", account.label),
        Err(e) => format!(
            "{} is verwijderd. Zijn wachtwoord kon niet uit de opslag worden gehaald: {e}",
            account.label
        ),
    })
}

/// Moves the usernames and passwords the settings hold (`EB_MCP_ACCOUNT_<id>_USERNAME` and `_PASSWORD`) to
/// the account list and the store, for the step away from passwords in the environment. Says which accounts
/// it moved and which variables can go from the settings after it, by name only.
pub fn import(
    accounts: &AccountStore,
    passwords: &dyn SecretStore,
    environment: &HashMap<Uuid, (String, String)>,
    kept_in: &str,
) -> Result<String, String> {
    let mut moved = Vec::new();
    let mut variables = Vec::new();
    for account in accounts.list() {
        let Some((username, password)) = environment.get(&account.id) else {
            continue;
        };
        set_password(
            accounts,
            passwords,
            &account.id.to_string(),
            Some(username),
            password,
            kept_in,
        )?;
        moved.push(account.label.clone());
        variables.push(creds::env_name(account.id, "USERNAME"));
        variables.push(creds::env_name(account.id, "PASSWORD"));
    }
    if moved.is_empty() {
        return Ok(
            "De instellingen noemen van geen enkel account een gebruikersnaam en wachtwoord: er is niets overgenomen."
                .to_owned(),
        );
    }
    Ok(format!(
        "Overgenomen in {kept_in}: {}.\nZolang deze variabelen in de instellingen staan, gaan ze voor. Haal ze daar weg:\n  {}",
        moved.join(", "),
        variables.join("\n  ")
    ))
}

/// The accounts a sign-in would find no credentials for, by label.
pub fn without_credentials(
    accounts: &AccountStore,
    credentials: &ServerCredentials,
) -> Vec<String> {
    accounts
        .list()
        .iter()
        .filter(|account| !credentials.has(account))
        .map(|account| account.label.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::memory::MemoryStore;

    const KEPT: &str = "de testopslag";

    fn store() -> AccountStore {
        let dir = std::env::temp_dir().join(format!("eb-mcp-admin-{}", Uuid::new_v4()));
        AccountStore::open(&dir).unwrap()
    }

    fn added(accounts: &AccountStore, passwords: &MemoryStore, label: &str) -> Account {
        add(
            accounts,
            passwords,
            label,
            " boekhouder@example.nl ",
            "geheim",
            Rights::OFF,
            KEPT,
        )
        .unwrap();
        find(accounts, label).unwrap()
    }

    #[test]
    fn adds_an_account_read_only_with_its_password_in_the_store() {
        let (accounts, passwords) = (store(), MemoryStore::default());
        let account = added(&accounts, &passwords, "Test B.V.");
        assert_eq!(account.username, "boekhouder@example.nl");
        assert_eq!(account.store, Store::System);
        assert!(account.rights.read_only());
        assert_eq!(
            passwords.get(&creds::password_key(account.id)).unwrap(),
            Some("geheim".to_owned())
        );
        let again = add(
            &accounts,
            &passwords,
            "test b.v.",
            "x",
            "y",
            Rights::OFF,
            KEPT,
        );
        assert!(again.unwrap_err().contains("Er is al een account"));
        let empty = add(&accounts, &passwords, "Ander", "x", "", Rights::OFF, KEPT);
        assert!(empty.is_err());
        assert_eq!(accounts.list().len(), 1);
    }

    /// A store that keeps nothing: the account must not stay on the list without its password.
    struct Broken;

    impl SecretStore for Broken {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            Err("dicht".into())
        }
        fn set(&self, _: &str, _: &str) -> Result<(), String> {
            Err("dicht".into())
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            Err("dicht".into())
        }
    }

    #[test]
    fn an_account_whose_password_cannot_be_kept_is_not_added() {
        let accounts = store();
        let error = add(&accounts, &Broken, "Test", "x", "y", Rights::OFF, KEPT).unwrap_err();
        assert!(error.contains("niet toegevoegd"), "{error}");
        assert!(accounts.list().is_empty());
    }

    #[test]
    fn the_list_never_shows_a_password_and_says_where_the_credentials_are() {
        let (accounts, passwords) = (store(), MemoryStore::default());
        let kept = added(&accounts, &passwords, "In de opslag");
        let given = added(&accounts, &passwords, "In de omgeving");
        let bare = added(&accounts, &passwords, "Zonder");
        passwords.delete(&creds::password_key(bare.id)).unwrap();
        let environment: HashMap<_, _> = [(
            given.id,
            ("env@example.nl".to_owned(), "env-geheim".to_owned()),
        )]
        .into();
        let text = list(&accounts, &passwords, &environment, KEPT);
        assert!(!text.contains("geheim"), "{text}");
        assert!(text.contains("wachtwoord in de testopslag"), "{text}");
        assert!(text.contains("env@example.nl"), "{text}");
        assert!(text.contains("in de omgeving"), "{text}");
        assert!(text.contains("ontbreken"), "{text}");
        assert!(text.contains(&kept.id.to_string()), "{text}");
        assert!(text.contains("boeken en wijzigen uit"), "{text}");
        assert!(list(&store(), &passwords, &environment, KEPT).contains("account add"));
    }

    #[test]
    fn rights_change_per_kind_and_what_leaves_never_goes_on_auto() {
        let (accounts, passwords) = (store(), MemoryStore::default());
        added(&accounts, &passwords, "Test");
        let said = set_rights(
            &accounts,
            "TEST",
            &[(Kind::Change, Level::Auto), (Kind::Send, Level::Ask)],
        )
        .unwrap();
        assert!(said.contains("boeken en wijzigen auto"), "{said}");
        let rights = find(&accounts, "Test").unwrap().rights;
        assert_eq!(
            (rights.change, rights.delete, rights.send, rights.heavy),
            (Level::Auto, Level::Off, Level::Ask, Level::Off)
        );
        let refused = set_rights(&accounts, "Test", &[(Kind::Heavy, Level::Auto)]).unwrap_err();
        assert!(refused.contains("nooit zonder akkoord"), "{refused}");
        assert_eq!(find(&accounts, "Test").unwrap().rights, rights);
        assert!(
            set_rights(&accounts, "Weg", &[])
                .unwrap_err()
                .contains("Kies uit: Test")
        );
        assert_eq!(level("Vragen"), Ok(Level::Ask));
        assert_eq!(level("off"), Ok(Level::Off));
        assert!(level("ja").is_err());
    }

    #[test]
    fn the_card_can_come_before_the_question() {
        let (accounts, passwords) = (store(), MemoryStore::default());
        added(&accounts, &passwords, "Test");
        let first = |accounts: &AccountStore| find(accounts, "Test").unwrap().card_first;
        assert!(!first(&accounts));
        let said = set_card(&accounts, "test", true).unwrap();
        assert!(said.starts_with("Test: eerst de kaart"), "{said}");
        assert!(first(&accounts));
        let listed = list(&accounts, &passwords, &HashMap::new(), KEPT);
        assert!(listed.contains("eerst de kaart"), "{listed}");
        // The levels leave it as it is, and it gives no right.
        set_rights(&accounts, "Test", &[(Kind::Change, Level::Ask)]).unwrap();
        assert!(first(&accounts));
        set_card(&accounts, "Test", false).unwrap();
        assert!(!first(&accounts));
        assert_eq!(find(&accounts, "Test").unwrap().rights.change, Level::Ask);
        assert!(set_card(&accounts, "Weg", true).is_err());
    }

    /// An account the app made for 1Password gets a username and a password of the server's own.
    #[test]
    fn a_password_for_a_1password_account_needs_a_username_once() {
        let (accounts, passwords) = (store(), MemoryStore::default());
        let account = accounts
            .add(AccountInput {
                label: "Uit de app".into(),
                username: "getoond@example.nl".into(),
                store: Store::OnePassword,
                op_ref: Some("op://Kluis/item".into()),
                op_title: None,
                op_vault: None,
                rights: Rights::AUTO,
            })
            .unwrap();
        let refused = set_password(&accounts, &passwords, "Uit de app", None, "geheim", KEPT);
        assert!(refused.unwrap_err().contains("--username"));
        set_password(
            &accounts,
            &passwords,
            "Uit de app",
            Some("echt@example.nl"),
            "geheim",
            KEPT,
        )
        .unwrap();
        let now = accounts.get(account.id).unwrap();
        assert_eq!(now.store, Store::System);
        assert_eq!(now.username, "echt@example.nl");
        assert_eq!(now.op_ref, None);
        assert_eq!(now.rights, Rights::AUTO, "the rights stay as they were");
        set_password(&accounts, &passwords, "Uit de app", None, "nieuw", KEPT).unwrap();
        assert_eq!(
            passwords.get(&creds::password_key(account.id)).unwrap(),
            Some("nieuw".to_owned())
        );
    }

    #[test]
    fn removing_an_account_forgets_its_password() {
        let (accounts, passwords) = (store(), MemoryStore::default());
        let account = added(&accounts, &passwords, "Test");
        remove(&accounts, &passwords, "Test").unwrap();
        assert!(accounts.list().is_empty());
        assert_eq!(
            passwords.get(&creds::password_key(account.id)).unwrap(),
            None
        );
    }

    /// The step away from passwords in the environment: they move to the store, and the answer names the
    /// variables to take out, never a value.
    #[test]
    fn import_moves_credentials_from_the_settings_to_the_store() {
        let (accounts, passwords) = (store(), MemoryStore::default());
        let account = accounts
            .add(AccountInput {
                label: "Gateway".into(),
                username: String::new(),
                store: Store::OnePassword,
                op_ref: Some("op://Kluis/item".into()),
                op_title: None,
                op_vault: None,
                rights: Rights::AUTO,
            })
            .unwrap();
        let other = added(&accounts, &passwords, "Niet in de omgeving");
        let environment: HashMap<_, _> = [(
            account.id,
            ("env@example.nl".to_owned(), "env-geheim".to_owned()),
        )]
        .into();
        let said = import(&accounts, &passwords, &environment, KEPT).unwrap();
        assert!(said.contains("Gateway"), "{said}");
        assert!(!said.contains("Niet in de omgeving"), "{said}");
        assert!(
            said.contains(&creds::env_name(account.id, "PASSWORD")),
            "{said}"
        );
        assert!(!said.contains("env-geheim"), "{said}");
        // Without the environment the server now signs both in from the list and the store.
        let server = ServerCredentials {
            environment: HashMap::new(),
            passwords: Box::new(passwords),
        };
        let read = server.read(&accounts.get(account.id).unwrap()).unwrap();
        assert_eq!(
            (read.username.as_str(), read.password.as_str()),
            ("env@example.nl", "env-geheim")
        );
        assert!(server.has(&other));
        assert!(without_credentials(&accounts, &server).is_empty());
        let nothing = import(&accounts, &MemoryStore::default(), &HashMap::new(), KEPT).unwrap();
        assert!(nothing.contains("niets overgenomen"), "{nothing}");
    }

    #[test]
    fn the_environment_goes_before_the_store_and_a_missing_password_says_how_to_give_it() {
        let (accounts, passwords) = (store(), MemoryStore::default());
        let account = added(&accounts, &passwords, "Test");
        let bare = added(&accounts, &passwords, "Zonder");
        passwords.delete(&creds::password_key(bare.id)).unwrap();
        let server = ServerCredentials {
            environment: [(
                account.id,
                ("env@example.nl".to_owned(), "uit-env".to_owned()),
            )]
            .into(),
            passwords: Box::new(passwords),
        };
        assert_eq!(server.read(&account).unwrap().password, "uit-env");
        let Err(error) = server.read(&bare) else {
            panic!("no credentials anywhere");
        };
        assert!(
            error.0.contains("account password \"Zonder\""),
            "{}",
            error.0
        );
        assert!(
            error.0.contains(&creds::env_name(bare.id, "PASSWORD")),
            "{}",
            error.0
        );
        assert_eq!(without_credentials(&accounts, &server), ["Zonder"]);
    }

    /// The history commands work on the folder of a server that is off, and refuse one that runs.
    #[test]
    fn clears_and_settles_the_history_of_a_server_that_is_off() {
        let dir = std::env::temp_dir().join(format!("eb-mcp-admin-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(
            history_clear(&dir)
                .unwrap_err()
                .contains("geen geschiedenis")
        );
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            0,
            "nothing is made"
        );
        let record = |id: u64, status: &str| {
            serde_json::json!({
                "id": id, "accountId": Uuid::nil(), "account": "Test B.V.", "client": "Claude", "tool": "mutatie_toevoegen",
                "title": format!("Mutatie toevoegen: {id}"), "lines": [], "danger": false, "askedAt": 1_798_070_400_000u64,
                "decidedAt": 1_798_070_400_000u64, "decision": "approved", "status": status, "error": null, "version": "0.9.1",
                "args": null, "body": null, "result": null, "logId": null, "finishedAt": 1_798_070_400_000u64
            })
        };
        let history = serde_json::json!({
            "format": 1, "appVersion": "0.9.1", "savedAt": 1, "next": 4,
            "records": [record(1, "done"), record(2, "unknown"), record(3, "refused")]
        });
        crate::logstore::write_gz(&approvals::history_file(&dir), &history).unwrap();
        let open = history_open(&dir).unwrap();
        assert!(
            open.contains("2  ") && open.contains("Mutatie toevoegen: 2") && !open.contains(": 1"),
            "{open}"
        );
        assert!(history_settle(&dir, 1).is_err());
        let settled = history_settle(&dir, 2).unwrap();
        assert!(settled.contains("nagekeken"));
        let open = history_open(&dir).unwrap();
        assert!(open.contains("niets onbekend"));
        // One that runs has the folder.
        let runs = Approvals::default();
        runs.open_in(&dir).unwrap();
        let log = crate::reqlog::RequestLog::default();
        log.open(crate::logstore::log_file(&dir));
        log.start_mcp(
            "Claude",
            "relaties",
            serde_json::json!({"naam": "De Eik"}),
            None,
        );
        log.save().unwrap();
        for refused in [
            history_open(&dir),
            history_settle(&dir, 2),
            history_clear(&dir),
            requests_clear(&dir),
        ] {
            assert!(refused.unwrap_err().contains("service off"));
        }
        drop(runs);
        let cleared = history_clear(&dir).unwrap();
        assert!(cleared.starts_with("2 wijzigingen") && cleared.contains("requests clear"));
        // That one is another file, with the same words in it. When it cannot be written it does not say that they are gone.
        {
            use std::os::unix::fs::PermissionsExt;
            let may = |mode: u32| {
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap()
            };
            may(0o500);
            let refused = requests_clear(&dir);
            may(0o700);
            assert!(refused.unwrap_err().contains("ze staan er nog"));
        }
        let cleared = requests_clear(&dir).unwrap();
        assert!(cleared.starts_with("1 verzoeken"));
        let log = crate::reqlog::RequestLog::default();
        log.open(crate::logstore::log_file(&dir));
        assert!(log.is_empty());
        std::fs::remove_file(crate::logstore::log_file(&dir)).unwrap();
        assert!(requests_clear(&dir).unwrap_err().contains("geen verzoeken"));
        let left = Approvals::default();
        left.open_in(&dir).unwrap();
        let left: Vec<u64> = left.history(None).iter().map(|r| r.proposal.id).collect();
        assert_eq!(left, [2]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
