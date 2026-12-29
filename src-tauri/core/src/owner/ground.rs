//! On what ground the yes of the owner may count (`eb-mcp-server serve --owner-approval`, docs/OWNER.md, step E).
//!
//! An agent runs as the daily user of the computer. A yes that is checked against a key is worth something only when that user can change
//! nothing the server goes by: not its program, its settings or the program that checks, which are of root, and not its data folder, which
//! is of the server alone. That is looked at when it starts, and a server that finds something else does not start: one that went on
//! without it would seem to guard what it does not.

use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use super::door::has_list;
use crate::state::ClientApproval;

/// What the server goes by.
pub struct Ground<'a> {
    pub program: &'a Path,
    pub settings: Option<&'a Path>,
    pub checker: &'a Path,
    pub data: &'a Path,
    /// The folder for files as it was named, before any link was followed.
    pub files: Option<&'a Path>,
    /// The other two ways to a yes.
    pub chat: bool,
    pub client: ClientApproval,
    /// Whether the passwords are in the data folder.
    pub passwords_in_data: bool,
    /// Whether the settings name a password: they go before the ones in the data folder.
    pub passwords_in_settings: bool,
}

/// How many links are followed on the way to one path.
const LINKS: usize = 16;

/// Who may change what, and from where: a test has no root, and begins below its own folder.
struct Rule {
    root: u32,
    me: u32,
    top: PathBuf,
}

/// Why the yes of the owner cannot count here, or that it can.
pub fn check(ground: &Ground) -> Result<(), String> {
    // SAFETY: it has no conditions and cannot fail.
    let me = unsafe { libc::geteuid() };
    let rule = Rule {
        root: 0,
        me,
        top: "/".into(),
    };
    rule.check(ground)
}

/// Whether nobody but root can change this program, nor the way to it.
pub fn of_root(program: &Path) -> Result<(), String> {
    // SAFETY: it has no conditions and cannot fail.
    let me = unsafe { libc::geteuid() };
    let rule = Rule {
        root: 0,
        me,
        top: "/".into(),
    };
    rule.of_root("Het programma dat een akkoord nakijkt", program, false)
}

impl Rule {
    fn check(&self, ground: &Ground) -> Result<(), String> {
        if self.me == self.root {
            return Err("De server draait als root. Geef hem een gebruiker van zichzelf.".into());
        }
        self.stands(ground)
    }

    fn stands(&self, ground: &Ground) -> Result<(), String> {
        if ground.chat || ground.client != ClientApproval::Off {
            return Err("Met akkoord van de eigenaar telt geen ander akkoord: zet EB_MCP_CHAT_APPROVAL en EB_MCP_CLIENT_APPROVAL uit.".into());
        }
        if !ground.passwords_in_data {
            return Err("De gebruiker van de server heeft geen sleutelhanger: zet EB_MCP_PASSWORDS op bestand.".into());
        }
        self.of_root("Het programma", ground.program, false)?;
        self.of_root(
            "Het programma dat een akkoord nakijkt",
            ground.checker,
            false,
        )?;
        let settings = ground
            .settings
            .ok_or("Geef de instellingen mee in een bestand van root, met --env-file.")?;
        self.of_root("Het instellingenbestand", settings, false)?;
        // The token stands in it.
        let is = std::fs::metadata(settings).map_err(|e| cannot(settings, e))?;
        if is.mode() & 0o004 != 0 {
            return Err(format!(
                "Iedereen op deze computer kan {} lezen, en daar staat het token in: chmod 640, met de groep van de server.",
                settings.display()
            ));
        }
        if ground.passwords_in_settings {
            return Err("Er staat een wachtwoord van een account in de instellingen. Bewaar het met account password, en haal het daar weg.".into());
        }
        self.data(ground.data)?;
        if let Some(files) = ground.files {
            // Else somebody puts another folder in its place, such as the one with the settings. By the way it was named: a link on it leads
            // wherever its owner wants.
            self.way("EB_MCP_FILES", files, true, 0)?;
            let files = real(files)?;
            if !are_apart(&real(ground.data)?, &files)? {
                return Err("EB_MCP_FILES mag niet in de datamap liggen, en de datamap niet in EB_MCP_FILES.".into());
            }
        }
        Ok(())
    }

    /// The data folder: of the server alone, in a place of root.
    fn data(&self, data: &Path) -> Result<(), String> {
        let folder = real(data)?;
        let is = std::fs::symlink_metadata(&folder).map_err(|e| cannot(&folder, e))?;
        if is.uid() != self.me || is.mode() & 0o077 != 0 || !is_closed(&folder) {
            return Err(format!(
                "De datamap {} moet van de gebruiker van de server zijn, en voor niemand anders te openen: chmod 700.",
                folder.display()
            ));
        }
        // The way that was named can be another one, over links.
        self.way("De datamap", data, true, 0)
    }

    /// Holds a path to root alone, with every folder and every link on the way.
    fn of_root(&self, what: &str, path: &Path, folder: bool) -> Result<(), String> {
        self.way(what, path, false, 0)?;
        let is = std::fs::metadata(path).map_err(|e| cannot(path, e))?;
        match is.is_dir() == folder {
            true => Ok(()),
            false => Err(format!(
                "{what} is niet wat het moet zijn: {}.",
                path.display()
            )),
        }
    }

    /// `but_last`: the last part itself is not looked at.
    fn way(&self, what: &str, path: &Path, but_last: bool, links: usize) -> Result<(), String> {
        if !path.is_absolute() || path.components().any(|one| one == Component::ParentDir) {
            return Err(format!(
                "{what} moet een volledig pad hebben, zonder `..` erin: {}.",
                path.display()
            ));
        }
        let mut at = PathBuf::new();
        let mut parts = path.components();
        while let Some(part) = parts.next() {
            at.push(part);
            if !at.starts_with(&self.top) {
                continue;
            }
            let is = std::fs::symlink_metadata(&at).map_err(|e| cannot(&at, e))?;
            let last = parts.as_path().as_os_str().is_empty();
            if is.is_symlink() {
                if is.uid() != self.root || links == LINKS {
                    return Err(changes(what, &at));
                }
                let to = std::fs::read_link(&at).map_err(|e| cannot(&at, e))?;
                let to = at.parent().unwrap_or(Path::new("/")).join(to);
                // What a link names can go up; that is worked out here, for the folders above it are of root by now.
                let whole = plain(&to).join(parts.as_path());
                return self.way(what, &whole, but_last, links + 1);
            }
            if last && but_last {
                return Ok(());
            }
            if is.uid() != self.root || is.mode() & 0o022 != 0 || !is_closed(&at) {
                return Err(changes(what, &at));
            }
        }
        Ok(())
    }
}

/// Whether neither is in the other, by which folders they are: on a Mac one folder can have two paths (`/System/Volumes/Data`).
fn are_apart(data: &Path, files: &Path) -> Result<bool, String> {
    let which = |path: &Path| {
        let is = std::fs::metadata(path).map_err(|e| cannot(path, e))?;
        Ok::<_, String>((is.dev(), is.ino()))
    };
    let is_in = |one: &Path, other: &Path| {
        let other = which(other)?;
        for folder in one.ancestors() {
            if which(folder)? == other {
                return Ok::<_, String>(true);
            }
        }
        Ok(false)
    };
    Ok(!is_in(data, files)? && !is_in(files, data)?)
}

/// Whether it has no access control list, as far as can be seen.
fn is_closed(path: &Path) -> bool {
    has_list(path).is_ok_and(|has| !has)
}

fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            Component::CurDir => {}
            part => plain.push(part),
        }
    }
    plain
}

fn real(path: &Path) -> Result<PathBuf, String> {
    std::fs::canonicalize(path).map_err(|e| cannot(path, e))
}

fn cannot(path: &Path, why: std::io::Error) -> String {
    format!("{} is niet te bekijken: {why}", path.display())
}

fn changes(what: &str, at: &Path) -> String {
    format!(
        "{what} moet alleen door root te wijzigen zijn, en anderen kunnen {} wijzigen.",
        at.display()
    )
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    struct Made {
        at: PathBuf,
        rule: Rule,
    }

    impl Made {
        /// Everything as it has to be. Its "root" is the user of the test, and so the server cannot be: the data folder is told apart by
        /// `me`, which is the same user under another name (`check` refuses that, so the parts are tried one by one).
        fn new() -> Self {
            let at = std::env::temp_dir().canonicalize().unwrap();
            let at = at.join(format!("ebmcp-ground-{}", uuid::Uuid::new_v4()));
            for folder in ["bin", "etc", "var/data", "shared"] {
                std::fs::create_dir_all(at.join(folder)).unwrap();
            }
            for file in ["bin/server", "bin/checker", "etc/server.env"] {
                std::fs::write(at.join(file), "").unwrap();
            }
            for (path, mode) in [
                (".", 0o755),
                ("bin", 0o755),
                ("etc", 0o755),
                ("var", 0o755),
                ("var/data", 0o700),
                ("bin/server", 0o755),
                ("bin/checker", 0o755),
                ("etc/server.env", 0o640),
            ] {
                set(&at.join(path), mode);
            }
            // SAFETY: it has no conditions and cannot fail.
            let me = unsafe { libc::geteuid() };
            let rule = Rule {
                root: me,
                me,
                top: at.clone(),
            };
            Self { at, rule }
        }

        fn of_root(&self, path: &str) -> Result<(), String> {
            self.rule.of_root("Het", &self.at.join(path), false)
        }
    }

    impl Drop for Made {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.at);
        }
    }

    fn set(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn what_root_has_only_root_can_change() {
        let made = Made::new();
        let at = &made.at;
        made.of_root("bin/server").unwrap();
        for (path, open, closed) in [
            ("bin/server", 0o775, 0o755),
            ("bin/server", 0o757, 0o755),
            ("bin", 0o775, 0o755),
            ("bin", 0o1777, 0o755),
            (".", 0o777, 0o755),
        ] {
            set(&at.join(path), open);
            let why = made.of_root("bin/server").unwrap_err();
            assert!(why.contains("alleen door root"), "{path}: {why}");
            set(&at.join(path), closed);
        }
        made.of_root("bin/server").unwrap();
        assert!(
            made.of_root("bin")
                .unwrap_err()
                .contains("niet wat het moet zijn")
        );
        assert!(
            made.of_root("bin/none")
                .unwrap_err()
                .contains("niet te bekijken")
        );
        assert!(
            made.of_root("bin/../bin/server")
                .unwrap_err()
                .contains("volledig pad")
        );
        assert!(made.rule.way("Het", Path::new("server"), false, 0).is_err());
        // Another root: nothing is of him.
        let mut rule = Made::new();
        rule.rule.root += 1;
        assert!(
            rule.of_root("bin/server")
                .unwrap_err()
                .contains("alleen door root")
        );
    }

    /// A link of root in a folder of root is one nobody else changes. What it leads to is held to the same.
    #[test]
    fn a_link_is_followed_and_its_way_looked_at() {
        let made = Made::new();
        let at = &made.at;
        std::fs::create_dir_all(at.join("open/in")).unwrap();
        std::fs::write(at.join("open/in/server"), "").unwrap();
        set(&at.join("open"), 0o777);
        set(&at.join("open/in"), 0o755);
        symlink("../bin/server", at.join("etc/good")).unwrap();
        symlink(at.join("bin"), at.join("etc/folder")).unwrap();
        symlink("../open/in/server", at.join("etc/bad")).unwrap();
        symlink("round", at.join("etc/round")).unwrap();
        made.of_root("etc/good").unwrap();
        made.of_root("etc/folder/server").unwrap();
        for bad in ["etc/bad", "etc/round"] {
            assert!(
                made.of_root(bad).unwrap_err().contains("alleen door root"),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_data_folder_is_of_the_server_alone() {
        let made = Made::new();
        let data = made.at.join("var/data");
        made.rule.data(&data).unwrap();
        for open in [0o750, 0o701, 0o770] {
            set(&data, open);
            assert!(made.rule.data(&data).unwrap_err().contains("chmod 700"));
        }
        set(&data, 0o700);
        set(&made.at.join("var"), 0o775);
        assert!(
            made.rule
                .data(&data)
                .unwrap_err()
                .contains("alleen door root")
        );
        set(&made.at.join("var"), 0o755);
        let mut other = Made::new();
        other.rule.me += 1;
        let data = other.at.join("var/data");
        assert!(other.rule.data(&data).unwrap_err().contains("chmod 700"));
    }

    /// The whole of it, each part wrong on its own. Here "root" is a user nobody is, so what is of root is asked for first when all the
    /// rest is right.
    #[test]
    fn it_starts_on_no_other_ground() {
        let made = Made::new();
        let at = &made.at;
        let paths = [
            "bin/server",
            "bin/checker",
            "etc/server.env",
            "var/data",
            "shared",
        ];
        let [program, checker, settings, data, shared] = paths.map(|path| at.join(path));
        let good = || Ground {
            program: &program,
            settings: Some(&settings),
            checker: &checker,
            data: &data,
            files: Some(&shared),
            chat: false,
            client: ClientApproval::Off,
            passwords_in_data: true,
            passwords_in_settings: false,
        };
        let says = |rule: &Rule, change: &dyn Fn(&mut Ground)| {
            let mut ground = good();
            change(&mut ground);
            rule.check(&ground).unwrap_err()
        };
        assert!(says(&made.rule, &|_| ()).contains("draait als root"));
        // The files of the test are its own, so root has to be that user here, and the server another one.
        let rule = Rule {
            root: made.rule.root,
            me: made.rule.me + 1,
            top: at.clone(),
        };
        assert!(says(&rule, &|g| g.chat = true).contains("geen ander akkoord"));
        for client in [ClientApproval::Changes, ClientApproval::All] {
            assert!(says(&rule, &|g| g.client = client).contains("geen ander akkoord"));
        }
        assert!(says(&rule, &|g| g.passwords_in_data = false).contains("EB_MCP_PASSWORDS"));
        assert!(says(&rule, &|g| g.settings = None).contains("--env-file"));
        assert!(says(&rule, &|g| g.passwords_in_settings = true).contains("een wachtwoord"));
        set(&settings, 0o644);
        assert!(says(&rule, &|_| ()).contains("Iedereen op deze computer"));
        set(&settings, 0o640);
        // All of that is right, and what is left is that the data folder is not of the server.
        assert!(says(&rule, &|_| ()).contains("De datamap"));
        for (open, word) in [
            ("bin/server", "Het programma moet"),
            ("bin/checker", "nakijkt"),
            ("etc/server.env", "Het instellingenbestand"),
        ] {
            set(&at.join(open), 0o666);
            assert!(says(&rule, &|_| ()).contains(word), "{open}");
            set(&at.join(open), 0o640);
        }
    }

    /// With all of it right it starts, and the files are looked at last. The data folder is what this user has, so `of_root` takes it for
    /// root here, and only the rule that they are not one user is left out.
    #[test]
    fn it_starts_on_the_right_ground() {
        let made = Made::new();
        let paths = [
            "bin/server",
            "bin/checker",
            "etc/server.env",
            "var/data",
            "shared",
        ];
        let [program, checker, settings, data, shared] = paths.map(|path| made.at.join(path));
        let of = |files: &Path| {
            let ground = Ground {
                program: &program,
                settings: Some(&settings),
                checker: &checker,
                data: &data,
                files: Some(files),
                chat: false,
                client: ClientApproval::Off,
                passwords_in_data: true,
                passwords_in_settings: false,
            };
            made.rule.stands(&ground)
        };
        assert_eq!(of(&shared), Ok(()));
        assert!(of(&data).unwrap_err().contains("EB_MCP_FILES mag niet"));
        set(&made.at, 0o777);
        std::fs::create_dir_all(made.at.join("open/files")).unwrap();
        set(&made.at, 0o755);
        set(&made.at.join("open"), 0o777);
        let why = of(&made.at.join("open/files")).unwrap_err();
        assert!(why.contains("EB_MCP_FILES moet alleen"), "{why}");
        // A link in a place of somebody else, that leads to a good one.
        symlink(&shared, made.at.join("open/link")).unwrap();
        let why = of(&made.at.join("open/link")).unwrap_err();
        assert!(why.contains("EB_MCP_FILES moet alleen"), "{why}");
        symlink("shared", made.at.join("link")).unwrap();
        assert_eq!(of(&made.at.join("link")), Ok(()), "one of root is his own");
    }

    /// By which folders they are, and not only by how they are called.
    #[test]
    fn the_shared_folder_and_the_data_folder_are_apart() {
        let made = Made::new();
        let at = &made.at;
        std::fs::create_dir_all(at.join("var/data/in")).unwrap();
        std::fs::create_dir_all(at.join("var/data-shared")).unwrap();
        symlink(at.join("var"), at.join("other")).unwrap();
        for (files, apart) in [
            ("shared", true),
            ("var/data-shared", true),
            ("var", false),
            ("var/data", false),
            ("var/data/in", false),
            ("other/data/in", false),
        ] {
            let apart_by = |data: &str| are_apart(&at.join(data), &at.join(files)).unwrap();
            assert_eq!(apart_by("var/data"), apart, "{files}");
        }
    }

    /// Somebody else made the link: he can make it lead anywhere.
    #[test]
    fn a_link_has_to_be_of_root() {
        let mut made = Made::new();
        let link = made.at.join("etc/good");
        symlink("../bin/server", &link).unwrap();
        made.of_root("etc/good").unwrap();
        // Only the link is looked at here, and it is not of this root.
        made.rule.top = link;
        made.rule.root += 1;
        assert!(
            made.of_root("etc/good")
                .unwrap_err()
                .contains("alleen door root")
        );
    }

    /// A list can let others in whatever the mode says.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_list_counts_as_well() {
        use super::super::door::tests::put_a_list;
        let made = Made::new();
        if put_a_list(&made.at.join("bin")) {
            assert!(
                made.of_root("bin/server")
                    .unwrap_err()
                    .contains("alleen door root")
            );
        }
        if put_a_list(&made.at.join("var/data")) {
            // The rights in the list are what the mode of its group shows by now.
            set(&made.at.join("var/data"), 0o700);
            let why = made.rule.data(&made.at.join("var/data")).unwrap_err();
            assert!(why.contains("chmod 700"), "{why}");
        }
    }
}
