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

/// Since when it is on. A file that cannot be read, or is of another form, is off.
fn on_since(data: &Path) -> Option<u64> {
    let text = std::fs::read(file(data)).ok()?;
    let switch: Switch = serde_json::from_slice(&text).ok()?;
    (switch.format == FORMAT).then_some(switch.on_since)
}

/// The check of a yes to the management, for the server that works in this folder: with the program of root, as long as nobody else can
/// change that.
pub(crate) fn apart(data: &Path) -> Apart {
    let checker = Checker::of_root();
    let (data, program) = (data.to_owned(), checker.program.clone());
    Apart {
        checker,
        on: Box::new(move || on_since(&data).is_some() && ground::of_root(&program).is_ok()),
    }
}

/// How it stands, and why it does not count when it is on and does not.
pub struct Stands {
    pub on_since: Option<u64>,
    pub why_not: Option<String>,
}

impl Stands {
    pub fn counts(&self) -> bool {
        self.on_since.is_some() && self.why_not.is_none()
    }
}

pub fn status(data: &Path) -> Stands {
    Stands {
        on_since: on_since(data),
        why_not: ground::of_root(&Checker::of_root().program).err(),
    }
}

/// From the next call on. Refused when a yes could not be checked: it would seem on, and Gideon would say that it is off.
pub fn on(data: &Path) -> Result<(), String> {
    ground::of_root(&Checker::of_root().program)?;
    write(data)
}

fn write(data: &Path) -> Result<(), String> {
    let switch = Switch {
        format: FORMAT,
        on_since: on_since(data).unwrap_or_else(|| crate::state::now_ms() / 1000),
    };
    let text = serde_json::to_vec_pretty(&switch).map_err(|e| e.to_string())?;
    crate::logstore::write_private(&file(data), &text).map_err(|e| e.to_string())
}

/// Also when it was off, or the file is damaged.
pub fn off(data: &Path) -> Result<(), String> {
    match std::fs::remove_file(file(data)) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why.to_string()),
        _ => Ok(()),
    }
}

/// The switch of a test, with a program that is not of root.
#[cfg(test)]
pub(crate) fn apart_for_test(data: &Path, checker: Checker) -> Apart {
    let data = data.to_owned();
    Apart {
        checker,
        on: Box::new(move || on_since(&data).is_some()),
    }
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
        assert!(on_since(data).is_none() && !status(data).counts());
        off(data).unwrap();
        write(data).unwrap();
        let since = on_since(data).unwrap();
        // Once more is no other moment.
        write(data).unwrap();
        assert_eq!(on_since(data), Some(since));
        off(data).unwrap();
        assert!(on_since(data).is_none());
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
            assert!(on_since(&dir.0).is_none(), "{text}");
        }
        off(&dir.0).unwrap();
    }
}
