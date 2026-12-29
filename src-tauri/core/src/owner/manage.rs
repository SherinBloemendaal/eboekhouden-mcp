//! The switch of the management in Gideon: whether a yes of the owner there can take a company away (`contract/manage`, `books`).
//!
//! It is off until somebody types `eb-mcp-server manage on` in a terminal of the server, and it is for that one action. It is not
//! `serve --owner-approval`: a yes to a booking or to more rights never counts by it (`Yeses::checker_of`), and the other way round.
//!
//! What it holds against is a mistake, and somebody at the page of Gideon who does not have the password. It is no guard against a program
//! that runs as the user of the server: that can write this file, and the list of companies as well (docs/OWNER.md).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::ground;
use crate::yes::{Apart, Checker};

const FILE: &str = "manage.json";

const FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    format: u32,
    /// When it was switched on, in seconds since 1970.
    on_since: u64,
}

fn file(data: &Path) -> PathBuf {
    data.join(FILE)
}

/// Since when it is on. A file that is not exactly of this program is off, and `Err` is one that cannot be read at all.
fn on_since(data: &Path) -> Result<Option<u64>, String> {
    let text = match std::fs::read(file(data)) {
        Ok(text) => text,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(not_read(data, why)),
    };
    let switch = serde_json::from_slice::<Switch>(&text).ok();
    Ok(switch
        .filter(|switch| switch.format == FORMAT)
        .map(|switch| switch.on_since))
}

/// Whether a yes can be checked with this program: it is there, and nobody but root can change it.
fn is_sure(program: &Path) -> Result<(), String> {
    if !program.exists() {
        return Err(format!(
            "Het programma dat het wachtwoord nakijkt staat niet op deze computer ({}). Het hoort bij Gideon: zet dat eerst neer met install-gideon.",
            program.display()
        ));
    }
    ground::of_root(program)
}

/// The check of a yes to the management, for the server that works in this folder: with the program of root, as long as nobody else can
/// change that.
pub(crate) fn apart(data: &Path) -> Apart {
    apart_with(data, Checker::of_root(), is_sure)
}

/// The same with another program, and another word on whether it can be trusted: a test has no root.
pub(crate) fn apart_with(
    data: &Path,
    checker: Checker,
    is_sure: impl Fn(&Path) -> Result<(), String> + Send + Sync + 'static,
) -> Apart {
    let (data, program) = (data.to_owned(), checker.program.clone());
    Apart {
        checker,
        on: Box::new(move || {
            on_since(&data).is_ok_and(|since| since.is_some()) && is_sure(&program).is_ok()
        }),
    }
}

/// How it stands, and why it does not count when it is on and does not.
pub struct Stands {
    pub is_on: bool,
    pub why_not: Option<String>,
}

pub fn status(data: &Path) -> Result<Stands, String> {
    Ok(Stands {
        is_on: on_since(data)?.is_some(),
        why_not: is_sure(&Checker::of_root().program).err(),
    })
}

/// From the next call on. Refused when a yes could not be checked: it would seem on, and Gideon would say that it is off.
pub fn on(data: &Path) -> Result<(), String> {
    on_with(data, &Checker::of_root().program)
}

fn on_with(data: &Path, program: &Path) -> Result<(), String> {
    // The server makes its folder, for itself alone.
    if let Err(why) = std::fs::metadata(data) {
        return Err(match why.kind() {
            std::io::ErrorKind::NotFound => format!(
                "Er is nog geen datamap in {}. Start de server eerst een keer.",
                data.display()
            ),
            _ => not_read(data, why),
        });
    }
    is_sure(program)?;
    write(data)
}

fn not_read(data: &Path, why: std::io::Error) -> String {
    format!(
        "De datamap {} is met deze gebruiker niet te lezen ({why}). Geef de opdracht als de gebruiker van de server.",
        data.display()
    )
}

fn write(data: &Path) -> Result<(), String> {
    let switch = Switch {
        format: FORMAT,
        on_since: on_since(data)?.unwrap_or_else(|| crate::state::now_ms() / 1000),
    };
    let text = serde_json::to_vec_pretty(&switch).map_err(|e| e.to_string())?;
    crate::logstore::write_private(&file(data), &text).map_err(|why| not_kept(data, why))
}

/// Also when it was off, or the file is damaged.
pub fn off(data: &Path) -> Result<(), String> {
    match std::fs::remove_file(file(data)) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(not_kept(data, why)),
        _ => Ok(()),
    }
}

fn not_kept(data: &Path, why: std::io::Error) -> String {
    format!(
        "Dit is niet op te schrijven in de datamap {}: {why}. Er is niets gewijzigd.",
        data.display()
    )
}

#[cfg(test)]
pub(crate) fn on_for_test(data: &Path) {
    write(data).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own, gone when the test is.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("eb-manage-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn it_is_off_until_it_is_switched_on() {
        let dir = Folder::new();
        let data = &dir.0;
        let since = || on_since(data).unwrap();
        assert!(since().is_none() && !status(data).unwrap().is_on);
        off(data).unwrap();
        write(data).unwrap();
        let first = since();
        assert!(first.is_some());
        // Once more is no other moment.
        write(data).unwrap();
        assert_eq!(since(), first);
        off(data).unwrap();
        assert!(since().is_none());
    }

    /// Whatever is not exactly what this program wrote is off.
    #[test]
    fn a_file_that_is_not_of_it_is_off() {
        let dir = Folder::new();
        for text in [
            "",
            "on",
            "{}",
            "true",
            r#"{"format": 2, "on_since": 1}"#,
            r#"{"format": 1}"#,
            r#"{"format": 1, "on_since": 1, "for": "booking"}"#,
        ] {
            std::fs::write(file(&dir.0), text).unwrap();
            assert_eq!(on_since(&dir.0), Ok(None), "{text}");
        }
        off(&dir.0).unwrap();
    }

    /// As the server has it: both the switch and a program nobody else can change, looked at for each call.
    #[test]
    fn it_counts_only_with_both() {
        let dir = Folder::new();
        let program = dir.0.join("gideon-yes");
        let checker = || Checker {
            program: program.clone(),
            ..Checker::of_root()
        };
        let trusted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let word = trusted.clone();
        let apart = apart_with(&dir.0, checker(), move |_| {
            let trusted = word.load(std::sync::atomic::Ordering::SeqCst);
            trusted.then_some(()).ok_or_else(String::new)
        });
        assert!(!(apart.on)(), "not typed yet");
        write(&dir.0).unwrap();
        assert!((apart.on)());
        trusted.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(!(apart.on)(), "somebody else can change the program by now");
        trusted.store(true, std::sync::atomic::Ordering::SeqCst);
        off(&dir.0).unwrap();
        assert!(!(apart.on)());

        // With the look of the server itself: a program of a user is no such program, and one that is not there neither.
        write(&dir.0).unwrap();
        for there in [false, true] {
            if there {
                std::fs::write(&program, "#!/bin/sh\n").unwrap();
            }
            assert!(!(apart_with(&dir.0, checker(), is_sure).on)(), "{there}");
        }
        assert!(
            is_sure(&dir.0.join("none"))
                .unwrap_err()
                .contains("install-gideon")
        );
        let real = super::apart(&dir.0);
        assert_eq!(real.checker.program, Checker::of_root().program);
        // As on a computer without Gideon, where the tests run.
        assert_eq!((real.on)(), is_sure(&real.checker.program).is_ok());
        // It is not switched on with such a program, and stays off.
        off(&dir.0).unwrap();
        assert!(on_with(&dir.0, &program).is_err());
        assert_eq!(on_since(&dir.0), Ok(None));
    }

    /// Before the server ran once there is no folder, and none is made that others can open.
    #[test]
    fn it_makes_no_folder() {
        let dir = Folder::new();
        let data = dir.0.join("data");
        assert!(on(&data).unwrap_err().contains("Start de server"));
        assert!(!data.exists());
        // One of somebody else is there, and cannot be looked into.
        std::fs::create_dir(&data).unwrap();
        let mode = |mode| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o000);
        let said = on(&data).unwrap_err();
        mode(0o700);
        assert!(said.contains("de gebruiker van de server"), "{said}");
    }
}
