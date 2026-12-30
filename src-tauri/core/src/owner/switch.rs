//! The switches of what the owner says yes to in Gideon, each off until somebody types it in a terminal of the server:
//!
//! - [`BOOKINGS`], `eb-mcp-server yes on`: a yes to what waits is a second way beside the question in the chat, and the first of the two counts. With it a
//!   stop from Gideon, and its end.
//! - [`COMPANIES`], `eb-mcp-server manage on`: taking a company away (`contract/manage`, `books`).
//!
//! Each is for its own actions alone (`Yeses::checker_of`), and neither is `serve --owner-approval`: with that only the yes of the owner counts. More rights
//! for agents (`right`) has no switch here.
//!
//! What they hold against is a mistake, and somebody at the page of Gideon who does not have the phone or the password. They are no guard against a program
//! that runs as the user of the server: that can write these files, and the list of companies as well (docs/OWNER.md).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{booking, ground};
use crate::yes::{Apart, Checker, MANAGE, RESUME, TEST};

/// One of them: the file in the data folder that says it is on, and what it is for.
#[derive(Debug)]
pub struct Switch {
    file: &'static str,
    actions: &'static [&'static str],
}

/// A yes to what waits. `test` says whether a yes works at all, and who can stop it has to be able to go on.
pub const BOOKINGS: Switch = Switch {
    file: "yes.json",
    actions: &[booking::BOOKING.action, TEST.action, RESUME.action],
};

pub const COMPANIES: Switch = Switch {
    file: "manage.json",
    actions: &[MANAGE.action],
};

const FORMAT: u32 = 1;

/// What stands in the file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct On {
    format: u32,
    /// When it was switched on, in seconds since 1970.
    on_since: u64,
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

/// How it stands, and why it does not count when it is on and does not.
pub struct Stands {
    pub is_on: bool,
    pub why_not: Option<String>,
}

impl Switch {
    fn file(&self, data: &Path) -> PathBuf {
        data.join(self.file)
    }

    /// Since when it is on. A file that is not exactly of this program is off, and `Err` is one that cannot be read at all.
    fn on_since(&self, data: &Path) -> Result<Option<u64>, String> {
        let text = match std::fs::read(self.file(data)) {
            Ok(text) => text,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(why) => return Err(not_read(data, why)),
        };
        let on = serde_json::from_slice::<On>(&text).ok();
        Ok(on.filter(|on| on.format == FORMAT).map(|on| on.on_since))
    }

    /// The check of a yes to what this is for, for the server that works in this folder: with the program of root, as long as nobody else can change that.
    pub(crate) fn apart(&'static self, data: &Path) -> Apart {
        self.apart_with(data, Checker::of_root(), is_sure)
    }

    /// The same with another program, and another word on whether it can be trusted: a test has no root.
    pub(crate) fn apart_with(
        &'static self,
        data: &Path,
        checker: Checker,
        is_sure: impl Fn(&Path) -> Result<(), String> + Send + Sync + 'static,
    ) -> Apart {
        let (data, program) = (data.to_owned(), checker.program.clone());
        Apart {
            actions: self.actions,
            checker,
            on: Box::new(move || {
                self.on_since(&data).is_ok_and(|since| since.is_some()) && is_sure(&program).is_ok()
            }),
        }
    }

    pub fn status(&self, data: &Path) -> Result<Stands, String> {
        Ok(Stands {
            is_on: self.on_since(data)?.is_some(),
            why_not: is_sure(&Checker::of_root().program).err(),
        })
    }

    /// From the next call on. Refused when a yes could not be checked: it would seem on, and Gideon would say that it is off.
    pub fn on(&self, data: &Path) -> Result<(), String> {
        self.on_with(data, &Checker::of_root().program)
    }

    fn on_with(&self, data: &Path, program: &Path) -> Result<(), String> {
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
        self.write(data)
    }

    fn write(&self, data: &Path) -> Result<(), String> {
        let _turning = turning(data)?;
        let on = On {
            format: FORMAT,
            on_since: self
                .on_since(data)?
                .unwrap_or_else(|| crate::state::now_ms() / 1000),
        };
        let text = serde_json::to_vec_pretty(&on).map_err(|e| e.to_string())?;
        crate::logstore::write_private(&self.file(data), &text).map_err(|why| not_kept(data, why))
    }

    /// Also when it was off, or the file is damaged.
    pub fn off(&self, data: &Path) -> Result<(), String> {
        // Where there is no folder it is off, and none is made.
        if !data.exists() {
            return Ok(());
        }
        let _turning = turning(data)?;
        match std::fs::remove_file(self.file(data)) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(not_kept(data, why)),
            _ => Ok(()),
        }
    }

    #[cfg(test)]
    pub(crate) fn on_for_test(&self, data: &Path) {
        self.write(data).unwrap();
    }
}

/// A stop looks whether it is on and is written down under this lock, so one of the two is first (`Yeses::stop_while_on`).
fn turning(data: &Path) -> Result<crate::lock::Lock, String> {
    crate::yes::locked(data).map_err(|why| {
        format!("In de datamap {} is nu niets te wijzigen: {why}. Er is niets gewijzigd. Probeer het opnieuw.", data.display())
    })
}

fn not_read(data: &Path, why: std::io::Error) -> String {
    format!(
        "De datamap {} is met deze gebruiker niet te lezen ({why}). Geef de opdracht als de gebruiker van de server.",
        data.display()
    )
}

fn not_kept(data: &Path, why: std::io::Error) -> String {
    format!(
        "Dit is niet op te schrijven in de datamap {}: {why}. Er is niets gewijzigd.",
        data.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SW: &Switch = &COMPANIES;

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
        for (one, other) in [(&BOOKINGS, &COMPANIES), (&COMPANIES, &BOOKINGS)] {
            let since = || one.on_since(data).unwrap();
            assert!(since().is_none() && !one.status(data).unwrap().is_on);
            one.off(data).unwrap();
            one.write(data).unwrap();
            let first = since();
            assert!(first.is_some());
            // Once more is no other moment.
            one.write(data).unwrap();
            assert_eq!(since(), first);
            // The one is not the other, neither when it goes on nor when it goes off.
            assert_eq!(other.on_since(data), Ok(None));
            other.off(data).unwrap();
            assert_eq!(since(), first);
            one.off(data).unwrap();
            assert!(since().is_none());
        }
        // Where there is no folder it is off, and none is made for it.
        let none = data.join("none");
        BOOKINGS.off(&none).unwrap();
        assert!(!none.exists());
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
            std::fs::write(SW.file(&dir.0), text).unwrap();
            assert_eq!(SW.on_since(&dir.0), Ok(None), "{text}");
        }
        SW.off(&dir.0).unwrap();
    }

    /// Whoever turns it waits for a stop that is being written down, both ways, and it is as it was until then.
    #[test]
    fn it_turns_only_when_no_stop_is_being_written() {
        let dir = Folder::new();
        let is_on = || BOOKINGS.on_since(&dir.0).unwrap().is_some();
        for turns_on in [true, false] {
            let stop = crate::yes::locked(&dir.0).unwrap();
            std::thread::scope(|all| {
                let turn = all.spawn(|| match turns_on {
                    true => BOOKINGS.write(&dir.0),
                    false => BOOKINGS.off(&dir.0),
                });
                std::thread::sleep(std::time::Duration::from_millis(200));
                assert_eq!(is_on(), !turns_on, "it went on in the middle of a stop");
                drop(stop);
                turn.join().unwrap().unwrap();
            });
            assert_eq!(is_on(), turns_on);
        }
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
        let apart = SW.apart_with(&dir.0, checker(), move |_| {
            let trusted = word.load(std::sync::atomic::Ordering::SeqCst);
            trusted.then_some(()).ok_or_else(String::new)
        });
        assert!(!(apart.on)(), "not typed yet");
        SW.write(&dir.0).unwrap();
        assert!((apart.on)());
        trusted.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(!(apart.on)(), "somebody else can change the program by now");
        trusted.store(true, std::sync::atomic::Ordering::SeqCst);
        SW.off(&dir.0).unwrap();
        assert!(!(apart.on)());

        // With the look of the server itself: a program of a user is no such program, and one that is not there neither.
        SW.write(&dir.0).unwrap();
        for there in [false, true] {
            if there {
                std::fs::write(&program, "#!/bin/sh\n").unwrap();
            }
            assert!(!(SW.apart_with(&dir.0, checker(), is_sure).on)(), "{there}");
        }
        assert!(
            is_sure(&dir.0.join("none"))
                .unwrap_err()
                .contains("install-gideon")
        );
        let real = SW.apart(&dir.0);
        assert_eq!(real.checker.program, Checker::of_root().program);
        // As on a computer without Gideon, where the tests run.
        assert_eq!((real.on)(), is_sure(&real.checker.program).is_ok());
        // It is not switched on with such a program, and stays off.
        SW.off(&dir.0).unwrap();
        assert!(SW.on_with(&dir.0, &program).is_err());
        assert_eq!(SW.on_since(&dir.0), Ok(None));
    }

    /// Before the server ran once there is no folder, and none is made that others can open.
    #[test]
    fn it_makes_no_folder() {
        let dir = Folder::new();
        let data = dir.0.join("data");
        assert!(SW.on(&data).unwrap_err().contains("Start de server"));
        assert!(!data.exists());
        // One of somebody else is there, and cannot be looked into.
        std::fs::create_dir(&data).unwrap();
        let mode = |mode| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o000);
        let said = SW.on(&data).unwrap_err();
        mode(0o700);
        assert!(said.contains("de gebruiker van de server"), "{said}");
    }
}
