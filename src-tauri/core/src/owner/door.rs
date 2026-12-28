//! The socket for the owner: for one other user of this computer, in a folder of its own outside the data folder.
//!
//! Root makes that folder once, and the server makes `run/` in it, with `api.sock` and `secret`. The folder belongs to the user of the
//! server, so nobody else puts a socket or a secret there, and to the group of the other user, who can only read.
//!
//! What lets somebody in is who he is, as the system says it of the connection. The secret comes after that. It is not the token of
//! `/mcp`, and is read at each call, so a new one counts at once.
//!
//! It keeps out other users. It is no guard against root, nor against a program that runs as the user of the server, such as an
//! agent that can run commands (docs/OWNER.md).
//!
//! The same rules as the second socket of mail-mcp (`src/second.rs` there), since Gideon uses both.

use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinHandle;

use crate::lock::Lock;

/// What to do for what only root can put right, where the command for it is not named.
const SAYS_IT: &str = "Zet de socket opnieuw aan, dan staat er wat root moet doen: eb-mcp-server service socket on --user <naam>";

/// Where the folder is. Not in `/var/run`: that is emptied when a Mac starts.
pub const FOLDER: &str = "/usr/local/var/eb-mcp-owner";

/// How many connections there are at once, so the other user cannot take the files a process may have open away from `/mcp`.
pub const GUESTS: usize = 32;

/// How long an open socket with room can take to answer.
const ANSWER: Duration = Duration::from_secs(2);

/// How often the server looks whether the socket has to be opened or closed.
const EVERY: Duration = Duration::from_secs(2);

/// How long a path to a socket can be: 104 bytes on a Mac, with the zero at its end.
const SOCKET_PATH: usize = 104;

/// How long calls that run may take to end when the server stops.
const LAST: Duration = Duration::from_secs(5);

/// For whom the socket is, and where: what the owner turned on. It stands in the data folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Door {
    /// The name, to say it. The id counts.
    pub user: String,
    pub uid: u32,
    pub gid: u32,
    pub folder: PathBuf,
}

/// What is wrong with the folders, and what to do about it.
#[derive(Debug, PartialEq, Eq)]
struct Wrong {
    what: String,
    /// Nothing when it says so itself.
    todo: String,
    /// What root can put it right with. Only told to whoever turns the socket on (`for_who_turns_it_on`): he named the user just now, and
    /// everywhere else that comes from a file any program of the user of the server can write in.
    command: Option<String>,
}

impl Wrong {
    fn new(what: String, todo: impl Into<String>) -> Wrong {
        Wrong {
            what,
            todo: todo.into(),
            command: None,
        }
    }

    fn for_who_turns_it_on(self) -> String {
        match self.command {
            Some(command) => format!("{} Root doet dit een keer: {command}", self.what),
            None => self.into(),
        }
    }
}

impl From<Wrong> for String {
    fn from(wrong: Wrong) -> String {
        match wrong.todo.as_str() {
            "" => wrong.what,
            todo => format!("{} {todo}", wrong.what),
        }
    }
}

/// The user this program runs as.
fn me() -> u32 {
    // SAFETY: it has no conditions and cannot fail.
    unsafe { libc::geteuid() }
}

fn failed(what: &str, why: std::io::Error) -> String {
    format!("{what}: {why}")
}

/// Whether a folder has an access control list, which can let others in whatever its mode says. No link is followed.
#[cfg(target_os = "macos")]
pub(super) fn has_list(folder: &Path) -> std::io::Result<bool> {
    use std::os::unix::ffi::OsStrExt;
    /// `ACL_TYPE_EXTENDED` of `sys/acl.h`, the only kind a Mac has.
    const EXTENDED: libc::c_int = 0x100;
    unsafe extern "C" {
        fn acl_get_link_np(path: *const libc::c_char, kind: libc::c_int) -> *mut libc::c_void;
        fn acl_free(list: *mut libc::c_void) -> libc::c_int;
    }
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes())?;
    // SAFETY: the path ends with a zero and lives until the call is over, and a list that is given is freed once.
    let list = unsafe { acl_get_link_np(path.as_ptr(), EXTENDED) };
    if !list.is_null() {
        // SAFETY: see above.
        unsafe { acl_free(list) };
        return Ok(true);
    }
    let why = std::io::Error::last_os_error();
    match why.raw_os_error() {
        // There is no list, or the disk has none.
        Some(libc::ENOENT | libc::ENOTSUP) => Ok(false),
        _ => Err(why),
    }
}

/// Whether a folder has an access control list, for itself or for what is made in it. No link is followed.
#[cfg(target_os = "linux")]
pub(super) fn has_list(folder: &Path) -> std::io::Result<bool> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes())?;
    for name in [c"system.posix_acl_access", c"system.posix_acl_default"] {
        // SAFETY: both texts end with a zero, and with no room the call only says how long the value is.
        let long =
            unsafe { libc::lgetxattr(path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0) };
        if long >= 0 {
            return Ok(true);
        }
        let why = std::io::Error::last_os_error();
        // There is no list, or the disk has none.
        if !matches!(why.raw_os_error(), Some(libc::ENODATA | libc::ENOTSUP)) {
            return Err(why);
        }
    }
    Ok(false)
}

/// Not known here, so it is taken to have one.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn has_list(_: &Path) -> std::io::Result<bool> {
    Ok(true)
}

/// What is at this path, which has to be a folder and not a link to one. `None` when nothing is there.
fn folder_at(path: &Path) -> Result<Option<std::fs::Metadata>, Wrong> {
    const NOT_HERE: &str = "Dit is niet de plek voor de socket.";
    match std::fs::symlink_metadata(path) {
        Ok(is) if is.is_dir() => Ok(Some(is)),
        Ok(is) if is.is_symlink() => Err(Wrong::new(
            format!(
                "{} is een koppeling, en de socket volgt er geen.",
                path.display()
            ),
            NOT_HERE,
        )),
        Ok(_) => Err(Wrong::new(
            format!("{} is geen map.", path.display()),
            NOT_HERE,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Wrong::new(
            failed(&format!("{} is niet te lezen", path.display()), e),
            "",
        )),
    }
}

/// Whether this can be the name of a user, as systems give them. What is kept of a door stands in a file every program of the user of the
/// server can write in, and the name is shown to people.
fn is_a_name(user: &str) -> bool {
    !user.is_empty()
        && user
            .chars()
            .all(|one| one.is_alphanumeric() || "._-".contains(one))
}

/// Whether a path can be shown as it is. One out of a file can else be a whole sentence, that reads like a line of ours with a command
/// for root in it.
fn is_plain(path: &Path) -> bool {
    path.to_str().is_some_and(|text| {
        text.chars()
            .all(|one| one.is_ascii_alphanumeric() || "/._-+".contains(one))
    })
}

/// How the systems say that there is no such user or group.
fn is_none(code: i32) -> bool {
    matches!(
        code,
        0 | libc::ENOENT | libc::ESRCH | libc::EBADF | libc::EPERM
    )
}

/// The id of a user of this computer and of his group. `None` when there is no such user.
fn known(user: &str) -> Result<Option<(u32, u32)>, String> {
    let name = std::ffi::CString::new(user).map_err(|_| "Zo heet geen gebruiker.".to_owned())?;
    let mut room = vec![0 as libc::c_char; 16 * 1024];
    let mut found = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut at: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: the name ends with a zero, `room` is as long as is said, and all of them live until the call is over.
    let code = unsafe {
        libc::getpwnam_r(
            name.as_ptr(),
            found.as_mut_ptr(),
            room.as_mut_ptr(),
            room.len(),
            &mut at,
        )
    };
    if !at.is_null() {
        // SAFETY: a pointer that is not null says that `found` was filled in.
        let found = unsafe { found.assume_init() };
        return Ok(Some((found.pw_uid, found.pw_gid)));
    }
    if is_none(code) {
        return Ok(None);
    }
    Err(failed(
        "De gebruikers van deze computer zijn niet op te zoeken",
        std::io::Error::from_raw_os_error(code),
    ))
}

/// Who has this group as their own, by the list of users of this computer. The members of a group do not name them.
fn whose_own(gid: u32) -> Vec<String> {
    // The system keeps one place in that list for the whole program.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut names = Vec::new();
    // SAFETY: nobody else in this program walks that list, by the lock. What an entry points to holds until the next call, and the
    // name is copied before it.
    unsafe {
        libc::setpwent();
        loop {
            let user = libc::getpwent();
            if user.is_null() {
                break;
            }
            if (*user).pw_gid == gid && !(*user).pw_name.is_null() {
                let name = std::ffi::CStr::from_ptr((*user).pw_name);
                names.push(name.to_string_lossy().into_owned());
            }
        }
        libc::endpwent();
    }
    names
}

/// Who else is named as a member of this group. One whose own group it is the systems do not name here: see `whose_own`.
fn members(gid: u32) -> Result<Vec<String>, String> {
    let mut room = vec![0 as libc::c_char; 64 * 1024];
    let mut found = std::mem::MaybeUninit::<libc::group>::uninit();
    let mut at: *mut libc::group = std::ptr::null_mut();
    // SAFETY: `room` is as long as is said, and all of them live until the names are copied.
    let code = unsafe {
        libc::getgrgid_r(
            gid,
            found.as_mut_ptr(),
            room.as_mut_ptr(),
            room.len(),
            &mut at,
        )
    };
    if at.is_null() {
        return match code {
            // A group without an entry names nobody.
            code if is_none(code) => Ok(Vec::new()),
            libc::ERANGE => Err(
                "De groep van die gebruiker heeft te veel leden om er een van hem alleen te zijn."
                    .into(),
            ),
            code => Err(failed(
                "Wie er in de groep van die gebruiker zit is niet op te zoeken",
                std::io::Error::from_raw_os_error(code),
            )),
        };
    }
    let mut names = Vec::new();
    // SAFETY: a pointer that is not null says that `found` was filled in. Its members are a list of texts that ends with a null, all of
    // it in `room`. A Mac puts that list there without aligning it.
    unsafe {
        let mut member = found.assume_init().gr_mem;
        while !member.is_null() {
            let name = member.read_unaligned();
            if name.is_null() {
                break;
            }
            let name = std::ffi::CStr::from_ptr(name);
            names.push(name.to_string_lossy().into_owned());
            member = member.add(1);
        }
    }
    Ok(names)
}

/// These names without the ones that are this user: one id can have several.
fn others(names: Vec<String>, uid: u32) -> Result<Vec<String>, String> {
    let mut others = Vec::new();
    for name in names {
        if known(&name)?.is_none_or(|(id, _)| id != uid) {
            others.push(name);
        }
    }
    Ok(others)
}

/// Whether there can be a door for this user, with these ids of the user and the group and these others in that group. `ours` are the
/// ids of the user the server runs as.
fn can_have_one(
    user: &str,
    (uid, gid): (u32, u32),
    members: &[String],
    ours: (u32, u32),
) -> Result<(), String> {
    if uid == 0 {
        return Err("De socket is niet voor root: die kan alles al openen.".into());
    }
    if uid == ours.0 {
        return Err(format!(
            "{user} is de gebruiker waar de server zelf als draait. De socket is voor een andere gebruiker."
        ));
    }
    if gid == ours.1 || !members.is_empty() {
        return Err(format!(
            "In de groep van {user} zitten ook anderen, en die zouden het geheim kunnen lezen. Geef {user} eerst een groep van hemzelf."
        ));
    }
    Ok(())
}

impl Door {
    /// A door for this user, who has to be another one than the user of the server, in a group of his own.
    pub fn of(user: &str, folder: &Path) -> Result<Door, String> {
        let Some((uid, gid)) = known(user)? else {
            return Err(format!("Er is op deze computer geen gebruiker {user:?}."));
        };
        // SAFETY: it has no conditions and cannot fail.
        let ours = (me(), unsafe { libc::getegid() });
        let mut names = members(gid)?;
        names.extend(whose_own(gid));
        can_have_one(user, (uid, gid), &others(names, uid)?, ours)?;
        Ok(Door {
            user: user.to_owned(),
            uid,
            gid,
            folder: folder.to_path_buf(),
        })
    }

    fn run(&self) -> PathBuf {
        self.folder.join("run")
    }

    pub fn socket(&self) -> PathBuf {
        self.run().join("api.sock")
    }

    pub fn secret_file(&self) -> PathBuf {
        self.run().join("secret")
    }

    /// What only root can put right. `of_root`: whether nobody but root can put something else in the place of the folder.
    ///
    /// The command names that one folder and nothing in it. The folder is of the user of the server from the moment root made it, and
    /// whoever runs as that user can put a link in it at once: root would follow it, and give away what it leads to. So `run/` is made
    /// here (`make_run`). It is only named for the folder everybody has: another one comes from a file any program of that user can
    /// write in, and `/usr/local/sbin` would then be given away. The same command mends one that is there.
    fn for_root(&self, what: String, of_root: bool) -> Wrong {
        let todo = if self.folder != Path::new(FOLDER) {
            format!("De plek voor de socket is {FOLDER}: zet hem uit, en weer aan.")
        } else if !of_root {
            format!(
                "Anderen dan root kunnen een map erboven wijzigen. Zorg eerst dat alles boven {FOLDER} alleen van root is."
            )
        } else {
            // Both programs by their whole path: another one of that name can stand earlier in the search path of whoever gives it. On
            // Linux a file gets the group of its folder only when the folder says so (the 2 of 2750); on a Mac it always does.
            let command = format!(
                "/usr/bin/sudo /usr/bin/install -d -o {} -g {} -m 2750 {FOLDER}",
                me(),
                self.gid
            );
            return Wrong {
                command: Some(command),
                ..Wrong::new(what, SAYS_IT)
            };
        };
        Wrong::new(what, todo)
    }

    /// Holds the folders to what they have to be: nobody but the user of the server and root can put something in them or in their
    /// place, and nobody but the group can read them. No link is followed on the way.
    pub fn check(&self) -> Result<(), String> {
        Ok(self.is_right()?)
    }

    fn is_right(&self) -> Result<(), Wrong> {
        self.check_folder()?;
        self.check_run()
    }

    /// The folder and everything above it.
    fn check_folder(&self) -> Result<(), Wrong> {
        let plain = self
            .folder
            .components()
            .all(|one| !matches!(one, std::path::Component::ParentDir));
        if !self.folder.is_absolute() || !plain || !is_plain(&self.folder) {
            return Err(Wrong::new(
                "De map van de socket moet een volledig pad zijn, zonder `..` erin.".into(),
                "",
            ));
        }
        if self.socket().as_os_str().len() >= SOCKET_PATH {
            return Err(Wrong::new(
                "De map van de socket heeft een te lang pad voor een socket.".into(),
                "",
            ));
        }
        let mut of_root = true;
        let above: Vec<&Path> = self.folder.ancestors().skip(1).collect();
        for folder in above.into_iter().rev() {
            let Some(is) = folder_at(folder)? else {
                return Err(self.for_root(format!("{} is er niet.", folder.display()), of_root));
            };
            let of_others = is.uid() != 0 && is.uid() != me();
            let shared = is.mode() & 0o022 != 0;
            // In a folder such as /tmp (the 1 of 1777) nobody moves what is of another.
            if of_others || (shared && is.mode() & 0o1000 == 0) {
                return Err(Wrong::new(
                    format!(
                        "Anderen dan jij en root kunnen {} wijzigen, en dus iets anders op de plek van de socket zetten.",
                        folder.display()
                    ),
                    "",
                ));
            }
            no_list(folder)?;
            of_root = of_root && is.uid() == 0 && !shared;
        }
        let Some(is) = folder_at(&self.folder)? else {
            let what = format!("{} is er niet.", self.folder.display());
            return Err(self.for_root(what, of_root));
        };
        if is.uid() != me() {
            return Err(Wrong::new(
                format!("{} is van iemand anders.", self.folder.display()),
                "Laat haar staan: dit is niet de plek voor de socket.",
            ));
        }
        if !self.fits(&is) {
            return Err(self.for_root(self.has_to_be(&self.folder), of_root));
        }
        no_list(&self.folder)
    }

    /// `run/` in it. That is made here and not by root, so nothing is asked of him.
    fn check_run(&self) -> Result<(), Wrong> {
        let run = self.run();
        let Some(is) = folder_at(&run)? else {
            return Err(Wrong::new(
                format!("{} is er niet.", run.display()),
                "Zet de socket opnieuw aan, dan komt zij er: eb-mcp-server service socket on --user <naam>",
            ));
        };
        if is.uid() != me() || !self.fits(&is) {
            return Err(Wrong::new(
                self.has_to_be(&run),
                "Haal haar weg en zet de socket opnieuw aan, dan komt er een nieuwe.",
            ));
        }
        no_list(&run)
    }

    fn fits(&self, is: &std::fs::Metadata) -> bool {
        let keeps_group = !cfg!(target_os = "linux") || is.mode() & 0o2000 != 0;
        is.gid() == self.gid && is.mode() & 0o777 == 0o750 && keeps_group
    }

    fn has_to_be(&self, folder: &Path) -> String {
        format!(
            "{} moet van jou zijn, van de groep van {}, en dicht voor alle anderen.",
            folder.display(),
            self.user
        )
    }

    /// Makes `run/` when it is not there. It gets the group of the folder it is in.
    fn make_run(&self) -> Result<(), String> {
        // It has its rights from the start: whoever is not in a group cannot give a folder of it rights later without losing the 2 of
        // 2750. The mask is of the whole program, which here is a command that does this and ends.
        // SAFETY: it has no conditions and cannot fail.
        let before = unsafe { libc::umask(0o027) };
        let made = std::fs::DirBuilder::new().mode(0o750).create(self.run());
        // SAFETY: see above.
        unsafe { libc::umask(before) };
        match made {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(failed(
                &format!("{} is niet te maken", self.run().display()),
                e,
            )),
            _ => Ok(()),
        }
    }

    /// The secret as it is on the disk now. `None` when there is none that can be used.
    fn secret(&self) -> Option<String> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.secret_file())
            .ok()?;
        let mut text = String::new();
        file.take(4096).read_to_string(&mut text).ok()?;
        let secret = text.trim();
        (secret.len() >= 32).then(|| secret.to_owned())
    }

    /// Puts a new secret in place, in one step. The one of before is worth nothing from then on.
    pub fn renew(&self) -> Result<(), String> {
        self.check()?;
        self.put_secret()
    }

    /// Writes a new secret in the folder, whatever that is. `check` comes first.
    fn put_secret(&self) -> Result<(), String> {
        let new = self.folder.join("secret.new");
        let _ = std::fs::remove_file(&new);
        let put = || -> std::io::Result<()> {
            let mut file = for_us_alone(&new)?;
            file.write_all(crate::secrets::new_token().as_bytes())?;
            if file.metadata()?.gid() != self.gid {
                return Err(std::io::Error::other(ANOTHER_GROUP));
            }
            file.set_permissions(std::fs::Permissions::from_mode(0o640))?;
            file.sync_all()?;
            std::fs::rename(&new, self.secret_file())
        };
        put().map_err(|e| {
            let _ = std::fs::remove_file(&new);
            failed("Het geheim van de socket is niet te schrijven", e)
        })
    }

    /// Takes the secret and the socket away. In a folder that is not as it has to be nothing is touched.
    fn clear(&self) -> Result<(), String> {
        // It is off, so there is nothing to do about the folder any more.
        self.is_right().map_err(|wrong| wrong.what)?;
        for file in [self.secret_file(), self.socket()] {
            remove(&file)?;
        }
        Ok(())
    }

    /// Listens, with the lock on the folder: then a socket that is there is one of a server that ended. A second server, with a data folder
    /// of its own, could else take the place of this one.
    fn listen(&self) -> Result<(UnixListener, Lock), String> {
        self.check()?;
        let lock = for_us_alone_or_there(&self.folder.join("lock"))
            .map_err(|e| failed("De map van de socket is niet te gebruiken", e))?;
        let lock = Lock::of(lock)
            .map_err(|_| "Een andere server heeft deze socket al open.".to_owned())?;
        Ok((self.bind()?, lock))
    }

    /// Opens the socket in the folder, whatever that is. `check` comes first.
    fn bind(&self) -> Result<UnixListener, String> {
        let socket = self.socket();
        remove(&socket)?;
        let open = || -> std::io::Result<UnixListener> {
            let listener = UnixListener::bind(&socket)?;
            // Who may open it is set in the next step. Whoever does before it is looked at all the same, and nobody else can come this
            // far into the folder.
            if std::fs::symlink_metadata(&socket)?.gid() != self.gid {
                let _ = std::fs::remove_file(&socket);
                return Err(std::io::Error::other(ANOTHER_GROUP));
            }
            std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o660))?;
            Ok(listener)
        };
        open().map_err(|e| failed("De socket is niet te openen", e))
    }

    /// Which file the socket is, to see that it is still the one that was opened.
    fn mark(&self) -> Option<(u64, u64)> {
        let is = std::fs::symlink_metadata(self.socket()).ok()?;
        Some((is.dev(), is.ino()))
    }

    /// Whether a server listens there.
    pub async fn listens(&self) -> bool {
        UnixStream::connect(self.socket()).await.is_ok()
    }

    /// Whether every connection is taken: one more is not looked at until another is closed, so it hears nothing. With room there is an
    /// answer at once, also to whoever is not let in: the connection is closed.
    async fn full(&self) -> bool {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let heard = async {
            let Ok(mut stream) = UnixStream::connect(self.socket()).await else {
                return;
            };
            // Without the secret: whoever is let in is refused, and that is an answer too.
            let ask = b"GET / HTTP/1.1\r\nHost: eb-mcp\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(ask).await;
            let _ = stream.read(&mut [0]).await;
        };
        tokio::time::timeout(ANSWER, heard).await.is_err()
    }

    /// Why the socket cannot be used, or that it can.
    pub async fn is_open(&self) -> Result<(), String> {
        self.check()?;
        if self.secret().is_none() {
            return Err(
                "Het geheim is er niet: eb-mcp-server service socket renew maakt een nieuw.".into(),
            );
        }
        if !self.listens().await {
            return Err(
                "De server luistert daar niet: eb-mcp-server service status zegt of hij draait."
                    .into(),
            );
        }
        if self.full().await {
            return Err(format!(
                "Alle {GUESTS} verbindingen zijn bezet, dus er komt er nu geen bij."
            ));
        }
        Ok(())
    }
}

/// The disk does not do what the folders ask of it.
const ANOTHER_GROUP: &str = "het systeem gaf het bestand niet de groep van zijn map";

/// A new file nobody else can open, until its rights are set.
fn for_us_alone(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// A file nobody else can open, that may be there already. No link is followed.
fn for_us_alone_or_there(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

fn no_list(folder: &Path) -> Result<(), Wrong> {
    match has_list(folder) {
        Ok(false) => Ok(()),
        _ => Err(Wrong::new(
            format!(
                "{} heeft een toegangslijst (ACL), of dat is niet te zien. Zo'n lijst kan anderen binnenlaten.",
                folder.display()
            ),
            "Haal de lijst eraf.",
        )),
    }
}

fn remove(file: &Path) -> Result<(), String> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(
            &format!("{} is niet te verwijderen", file.display()),
            e,
        )),
        _ => Ok(()),
    }
}

/// Where it stands that the socket is on.
fn kept_in(data: &Path) -> PathBuf {
    data.join("owner.json")
}

/// The door the owner turned on, if any.
pub fn door(data: &Path) -> Result<Option<Door>, String> {
    let bytes = match std::fs::read(kept_in(data)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(failed(
                "Wat er van de socket bewaard is, is niet te lezen",
                e,
            ));
        }
    };
    serde_json::from_slice(&bytes)
        .ok()
        .filter(|door: &Door| door.uid != 0 && is_a_name(&door.user) && is_plain(&door.folder))
        .map(Some)
        .ok_or_else(|| {
            "Wat er van de socket bewaard is, is beschadigd: zet hem uit, en weer aan.".to_owned()
        })
}

/// Turns the socket on, with a new secret. One that was on somewhere else is closed.
pub fn on(data: &Path, new: &Door) -> Result<(), String> {
    new.check_folder().map_err(Wrong::for_who_turns_it_on)?;
    new.make_run()?;
    new.check()?;
    if let Ok(Some(before)) = door(data)
        && before.folder != new.folder
    {
        off(data)?;
    }
    new.renew()?;
    let bytes = serde_json::to_vec(new).map_err(|e| e.to_string())?;
    crate::logstore::write_private(&kept_in(data), &bytes)
        .map_err(|e| failed("Dat de socket aan staat is niet te schrijven", e))
}

/// Turns it off. Gives what could not be cleared away, which is worth nothing any more.
pub fn off(data: &Path) -> Result<Option<String>, String> {
    let before = door(data);
    // First of all, so that whatever goes wrong after it, it is off.
    remove(&kept_in(data))?;
    Ok(match before {
        Ok(Some(door)) => door.clear().err().map(|why| {
            format!(
                "De socket en het geheim in {} zijn blijven staan, en zijn niets meer waard. {why}",
                door.folder.display()
            )
        }),
        _ => None,
    })
}

/// The door that is open, with what closes it.
struct Opened {
    door: Door,
    mark: Option<(u64, u64)>,
    close: watch::Sender<bool>,
    serves: JoinHandle<()>,
    /// Held for as long as it is open.
    _lock: Lock,
}

impl Opened {
    /// Takes no more calls, and takes the socket away when it is still the one of this door. Calls that run go on to their end.
    fn close(self) -> JoinHandle<()> {
        let _ = self.close.send(true);
        if self.door.check().is_ok() && self.door.mark() == self.mark {
            let _ = std::fs::remove_file(self.door.socket());
        }
        self.serves
    }
}

/// What gives the calls for a door, that ask the secret each time.
pub type Calls = Arc<dyn Fn(super::api::Secret) -> Router + Send + Sync>;

/// Opens and closes the socket as the owner turns it on and off, until `stop` is true. One that cannot be opened keeps nothing else back,
/// and is tried again.
pub async fn keep(data: PathBuf, calls: Calls, mut stop: watch::Receiver<bool>) {
    let mut opened: Option<Opened> = None;
    let mut said: Option<String> = None;
    while !*stop.borrow() {
        // One that is damaged or not as it has to be is one that is not opened.
        let wanted = door(&data).and_then(|door| match door {
            Some(door) => door.check().map(|()| Some(door)),
            None => Ok(None),
        });
        let stays = opened.as_ref().is_some_and(|now| {
            matches!(&wanted, Ok(Some(door)) if *door == now.door)
                && now.door.mark() == now.mark
                && !now.serves.is_finished()
        });
        if !stays {
            if let Some(now) = opened.take() {
                now.close();
                log::info!("de socket voor de eigenaar is dicht");
            }
            let tried = wanted.and_then(|door| match door {
                Some(door) => door.listen().map(|open| Some((door, open))),
                None => Ok(None),
            });
            let failed = match tried {
                Ok(Some((door, (listener, lock)))) => {
                    log::info!(
                        "de socket voor de eigenaar is open voor {} in {}",
                        door.user,
                        door.folder.display()
                    );
                    opened = Some(open(door, listener, lock, &calls));
                    None
                }
                Ok(None) => None,
                Err(why) => Some(why),
            };
            // Once, and not every two seconds.
            if let Some(why) = failed.as_ref().filter(|_| failed != said) {
                log::warn!("de socket voor de eigenaar gaat niet open: {why}");
            }
            said = failed;
        }
        tokio::select! {
            changed = stop.changed() => if changed.is_err() { break },
            () = tokio::time::sleep(EVERY) => {}
        }
    }
    if let Some(now) = opened {
        let _ = tokio::time::timeout(LAST, now.close()).await;
    }
}

fn open(door: Door, listener: UnixListener, lock: Lock, calls: &Calls) -> Opened {
    let (close, mut closed) = watch::channel(false);
    let only = Only {
        listener,
        uid: door.uid,
        room: Arc::new(Semaphore::new(GUESTS)),
    };
    let secret: super::api::Secret = Arc::new({
        let door = door.clone();
        move || door.secret()
    });
    let calls = calls(secret);
    let serves = tokio::spawn(async move {
        let _ = axum::serve(only, calls)
            .with_graceful_shutdown(async move {
                let _ = closed.wait_for(|closed| *closed).await;
            })
            .await;
    });
    Opened {
        mark: door.mark(),
        door,
        close,
        serves,
        _lock: lock,
    }
}

/// Whether somebody is let in: the user the door is for, and root, who can become that user anyway.
fn lets_in(user: u32, who: u32) -> bool {
    who == user || who == 0
}

/// A listener that lets one user in.
struct Only {
    listener: UnixListener,
    uid: u32,
    room: Arc<Semaphore>,
}

impl axum::serve::Listener for Only {
    type Io = Guest;
    type Addr = ();

    async fn accept(&mut self) -> (Guest, ()) {
        loop {
            let Ok(place) = self.room.clone().acquire_owned().await else {
                return std::future::pending().await;
            };
            match self.listener.accept().await {
                // Who somebody is the system says, and not he himself.
                Ok((stream, _))
                    if stream
                        .peer_cred()
                        .is_ok_and(|who| lets_in(self.uid, who.uid())) =>
                {
                    return (
                        Guest {
                            stream,
                            _place: place,
                        },
                        (),
                    );
                }
                // Closed without a word.
                Ok(_) => log::warn!("de socket voor de eigenaar weigerde een andere gebruiker"),
                // Too many files open, or something of the kind: it passes.
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A connection of the user who was let in, with the place it takes.
struct Guest {
    stream: UnixStream,
    _place: OwnedSemaphorePermit,
}

impl AsyncRead for Guest {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, into)
    }
}

impl AsyncWrite for Guest {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The groups every system has: with members, without, and one there is not.
    #[test]
    fn who_is_in_a_group_is_read_from_the_system() {
        for gid in 0..60 {
            let names = members(gid).unwrap();
            assert!(
                names.iter().all(|name| !name.is_empty()),
                "{gid}: {names:?}"
            );
        }
        assert!(members(3_999_999).unwrap().is_empty());
        assert!(whose_own(3_999_999).is_empty());
        let root = known("root").unwrap().unwrap();
        assert_eq!(root.0, 0);
        assert!(whose_own(root.1).iter().any(|name| name == "root"));
        assert_eq!(known("no-such-user-here"), Ok(None));
    }

    #[test]
    fn it_is_for_another_user_with_a_group_of_its_own() {
        let ours = (501, 20);
        let can = |ids, members: &[&str]| {
            let members: Vec<String> = members.iter().map(|one| (*one).to_owned()).collect();
            can_have_one("_app", ids, &members, ours)
        };
        assert_eq!(can((345, 345), &[]), Ok(()));
        for (ids, members, says) in [
            ((0, 0), vec![], "niet voor root"),
            ((501, 345), vec![], "zelf als draait"),
            ((345, 20), vec![], "zitten ook anderen"),
            ((345, 345), vec!["guest"], "zitten ook anderen"),
        ] {
            let why = can(ids, &members).unwrap_err();
            assert!(why.contains(says), "{ids:?} {members:?}: {why}");
        }
    }

    #[test]
    fn a_user_is_told_from_others_by_id_and_not_by_name() {
        let names = || vec!["root".to_owned(), "no-such-user-here".to_owned()];
        assert_eq!(others(names(), 0).unwrap(), ["no-such-user-here"]);
        assert_eq!(others(names(), 345).unwrap(), names());
        assert!(lets_in(345, 345) && lets_in(345, 0) && !lets_in(345, 346));
    }

    /// The folder as root makes it, for our own user: the tests have no other one. With `run/` as the server makes it.
    pub(crate) fn a_door() -> (PathBuf, Door) {
        let at = std::env::temp_dir().canonicalize().unwrap();
        let at = at.join(format!("ebmcp-d-{}", &crate::secrets::new_token()[..12]));
        let folder = at.join("owner");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o2750)).unwrap();
        let gid = std::fs::metadata(&folder).unwrap().gid();
        let door = Door {
            user: "_app".into(),
            // Not root, who the tests run as in a container: he is let in anyway.
            uid: me().max(1),
            gid,
            folder,
        };
        door.make_run().unwrap();
        (at, door)
    }

    /// Every rule for the folders, each broken on its own.
    #[test]
    fn the_folders_are_held_to_what_they_have_to_be() {
        let (at, door) = a_door();
        door.check().unwrap();
        let run = door.run();
        let mode = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        for open in [0o2755, 0o2770, 0o2751] {
            mode(&run, open);
            assert!(
                door.check()
                    .unwrap_err()
                    .contains("dicht voor alle anderen")
            );
        }
        mode(&run, 0o2750);
        if cfg!(target_os = "linux") {
            mode(&run, 0o750);
            assert!(door.check().is_err(), "a file would not get the group");
            mode(&run, 0o2750);
        }
        // A folder above it that others can change.
        mode(&at, 0o777);
        let why = door.check().unwrap_err();
        assert!(why.contains("iets anders op de plek"), "{why}");
        mode(&at, 0o1777);
        door.check().unwrap();
        mode(&at, 0o755);
        // Another group, a link on the way, no whole path, and nothing there.
        let of = |change: &dyn Fn(&mut Door)| {
            let mut other = door.clone();
            change(&mut other);
            other.check().unwrap_err()
        };
        assert!(of(&|d| d.gid += 1).contains("van de groep van"));
        std::os::unix::fs::symlink(&door.folder, at.join("link")).unwrap();
        assert!(of(&|d| d.folder = at.join("link")).contains("een koppeling"));
        assert!(of(&|d| d.folder = "owner".into()).contains("volledig pad"));
        assert!(of(&|d| d.folder = door.folder.join("../owner")).contains("volledig pad"));
        assert!(of(&|d| d.folder = at.join("none")).contains("is er niet"));
        assert!(of(&|d| d.folder = at.join("x".repeat(100))).contains("te lang"));
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// What root is asked to run names one folder and nothing in it, and only where nobody else can put something in its place.
    #[test]
    fn root_is_asked_for_one_folder_in_a_place_of_his_own() {
        let door = |folder: &str| Door {
            user: "_app".into(),
            uid: 345,
            gid: 346,
            folder: folder.into(),
        };
        let wrong = |folder: &str, of_root| door(folder).for_root("Fout.".into(), of_root);
        let says = |folder: &str, of_root| wrong(folder, of_root).for_who_turns_it_on();
        let command = format!(
            "Fout. Root doet dit een keer: /usr/bin/sudo /usr/bin/install -d -o {} -g 346 -m 2750 /usr/local/var/eb-mcp-owner",
            me()
        );
        assert_eq!(says(FOLDER, true), command);
        // Everywhere but where it is turned on the user comes from a file, so nothing is named that he stands in.
        let elsewhere = String::from(wrong(FOLDER, true));
        assert!(
            elsewhere.contains("service socket on") && !elsewhere.contains("sudo"),
            "{elsewhere}"
        );
        // Below a folder that is not of root alone, and for any other folder: he is asked nothing.
        assert!(!says(FOLDER, false).contains("sudo"));
        for other in [
            "/usr/local/sbin",
            "/usr/local/var/eb-mcp-owner/run",
            "/x'; sudo sh y",
        ] {
            for of_root in [true, false] {
                let says = says(other, of_root);
                assert!(!says.contains("sudo"), "{says}");
            }
        }
        // Nor for one that is there and of somebody else, such as one of the system.
        if me() != 0 {
            let why = door("/usr/lib").check().unwrap_err();
            assert!(why.contains("Laat haar staan"), "{why}");
        }
        let none = door("/usr/ebmcp-none").check().unwrap_err();
        assert!(
            none.contains("is er niet") && !none.contains("sudo"),
            "{none}"
        );
    }

    /// The server makes `run/` itself, when the socket is turned on, and does not mend one that is wrong.
    #[test]
    fn run_is_made_when_it_is_turned_on() {
        let (at, door) = a_door();
        std::fs::remove_dir(door.run()).unwrap();
        let why = door.check().unwrap_err();
        assert!(
            why.contains("run is er niet")
                && why.contains("service socket on")
                && !why.contains("sudo"),
            "{why}"
        );
        assert!(!door.run().exists(), "only looking makes nothing");
        on(&at, &door).unwrap();
        let is = std::fs::metadata(door.run()).unwrap();
        assert_eq!((is.mode() & 0o777, is.gid()), (0o750, door.gid));
        assert_eq!(off(&at), Ok(None));
        // A link in its place is not followed, and nothing is made where it leads to.
        std::fs::remove_dir_all(door.run()).unwrap();
        let else_where = at.join("elsewhere");
        std::fs::create_dir(&else_where).unwrap();
        std::os::unix::fs::symlink(&else_where, door.run()).unwrap();
        assert!(on(&at, &door).unwrap_err().contains("een koppeling"));
        assert_eq!(std::fs::read_dir(&else_where).unwrap().count(), 0);
        // In a folder that is not right nothing is made at all.
        std::fs::remove_file(door.run()).unwrap();
        std::fs::set_permissions(&door.folder, std::fs::Permissions::from_mode(0o2755)).unwrap();
        assert!(on(&at, &door).is_err());
        assert!(!door.run().exists());
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// Any program of the user of the server can write in that file, and what it says is shown to people.
    #[test]
    fn what_is_kept_is_only_shown_when_it_is_what_we_wrote() {
        let (at, door) = a_door();
        let kept = |change: &dyn Fn(&mut Door)| {
            let mut other = door.clone();
            change(&mut other);
            std::fs::write(kept_in(&at), serde_json::to_vec(&other).unwrap()).unwrap();
            super::door(&at)
        };
        assert!(kept(&|_| ()).is_ok());
        let changes: [&dyn Fn(&mut Door); 6] = [
            &|d| d.user = "_app; sudo sh x".into(),
            &|d| d.user = "_app\nRoot".into(),
            &|d| d.user = String::new(),
            &|d| d.folder = "/x\nsudo sh y".into(),
            &|d| d.folder = "/x. Root doet dit een keer: /usr/bin/sudo /tmp/y #".into(),
            &|d| d.uid = 0,
        ];
        for change in changes {
            assert!(kept(change).unwrap_err().contains("beschadigd"));
        }
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// Puts an access list on a folder that lets one more user in. `false` on a disk that has none.
    #[cfg(target_os = "linux")]
    pub(crate) fn put_a_list(folder: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).unwrap();
        // Version 2, then of each entry its kind, its rights and its id: the owner, user 12345, the group, the mask and the others.
        let mut list = vec![2, 0, 0, 0];
        for (kind, rights, id) in [
            (1_u16, 7_u16, u32::MAX),
            (2, 7, 12_345),
            (4, 5, u32::MAX),
            (16, 5, u32::MAX),
            (32, 0, u32::MAX),
        ] {
            list.extend(kind.to_le_bytes());
            list.extend(rights.to_le_bytes());
            list.extend(id.to_le_bytes());
        }
        // SAFETY: the texts end with a zero, and the list is as long as is said.
        let put = unsafe {
            libc::lsetxattr(
                path.as_ptr(),
                c"system.posix_acl_access".as_ptr(),
                list.as_ptr().cast(),
                list.len(),
                0,
            )
        };
        put == 0
    }

    /// A list can let others in whatever the mode says. This disk may have none, and then there is nothing to try.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_with_a_list_is_not_used() {
        let (at, door) = a_door();
        assert!(!has_list(&door.folder).unwrap());
        if put_a_list(&door.folder) {
            // The same for one above it: whoever it lets in could put a folder of his own in the place of ours.
            let mut below = door.clone();
            below.folder = door.folder.join("owner");
            assert!(below.check().unwrap_err().contains("toegangslijst"));
            assert_eq!(
                std::fs::metadata(&door.folder).unwrap().mode() & 0o777,
                0o750,
                "the mode does not show it"
            );
            assert!(door.check().unwrap_err().contains("toegangslijst"));
        }
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// The folders are held to their group before. This is for a disk that does not give a file the group of its folder: then nothing is
    /// left there.
    #[tokio::test]
    async fn a_secret_and_a_socket_of_another_group_are_not_used() {
        let (at, mut door) = a_door();
        door.gid += 1;
        assert!(door.put_secret().unwrap_err().contains(ANOTHER_GROUP));
        assert!(!door.secret_file().exists() && !door.folder.join("secret.new").exists());
        assert!(door.bind().unwrap_err().contains(ANOTHER_GROUP));
        assert!(!door.socket().exists());
        door.gid -= 1;
        door.put_secret().unwrap();
        let mode = |path: PathBuf| std::fs::metadata(path).unwrap().mode() & 0o777;
        assert_eq!(mode(door.secret_file()), 0o640);
        let first = door.secret().unwrap();
        door.renew().unwrap();
        assert_ne!(door.secret().unwrap(), first);
        let _listener = door.bind().unwrap();
        assert_eq!(mode(door.socket()), 0o660);
        assert!(door.listens().await);
        std::fs::write(door.secret_file(), "kort").unwrap();
        assert_eq!(door.secret(), None, "too short to be one");
        std::fs::remove_dir_all(&at).unwrap();
    }

    async fn becomes(what: impl Fn() -> bool, is: bool) {
        for _ in 0..500 {
            if what() == is {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("it did not become {is}");
    }

    /// It opens and closes while the server runs, and what is not as it has to be keeps it closed.
    #[tokio::test]
    async fn it_opens_and_closes_as_the_owner_sets_it() {
        let (at, door) = a_door();
        let data = at.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let (stop, stops) = watch::channel(false);
        let calls: Calls = Arc::new(|_| Router::new());
        let keeps = tokio::spawn(keep(data.clone(), calls, stops));
        let there = || door.socket().exists();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!there(), "off until the owner turns it on");
        on(&data, &door).unwrap();
        assert_eq!(super::door(&data), Ok(Some(door.clone())));
        becomes(there, true).await;
        assert!(door.listens().await);
        // Somebody opens the folder up: it closes, and opens again once that is right.
        std::fs::set_permissions(&door.folder, std::fs::Permissions::from_mode(0o2777)).unwrap();
        for _ in 0..300 {
            if !door.listens().await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!door.listens().await);
        std::fs::set_permissions(&door.folder, std::fs::Permissions::from_mode(0o2750)).unwrap();
        for _ in 0..300 {
            if door.listens().await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(door.listens().await);
        assert_eq!(off(&data), Ok(None));
        becomes(there, false).await;
        assert!(!door.secret_file().exists());
        on(&data, &door).unwrap();
        becomes(there, true).await;
        stop.send(true).unwrap();
        keeps.await.unwrap();
        assert!(!there(), "gone with the server");
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// One that others opened up is not touched, but it is off, and what is kept of it is for us alone.
    #[test]
    fn it_can_always_be_turned_off() {
        let (at, door) = a_door();
        on(&at, &door).unwrap();
        let kept = std::fs::metadata(kept_in(&at)).unwrap();
        assert_eq!(kept.mode() & 0o777, 0o600);
        std::fs::set_permissions(&door.folder, std::fs::Permissions::from_mode(0o2777)).unwrap();
        assert!(on(&at, &door).is_err());
        let left = off(&at).unwrap().unwrap();
        assert!(left.contains("niets meer waard"), "{left}");
        assert_eq!(super::door(&at), Ok(None));
        std::fs::write(kept_in(&at), "{").unwrap();
        assert!(super::door(&at).unwrap_err().contains("beschadigd"));
        assert_eq!(off(&at), Ok(None));
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// Another server may have put its socket there meanwhile.
    #[tokio::test]
    async fn only_its_own_socket_is_taken_away_at_the_end() {
        let (at, door) = a_door();
        let opened = |mark| Opened {
            door: door.clone(),
            mark,
            close: watch::channel(false).0,
            serves: tokio::spawn(async {}),
            _lock: Lock::on(&door.folder.join("lock"), Duration::ZERO).unwrap(),
        };
        let _first = door.bind().unwrap();
        let first = door.mark();
        // It stays there under another name, so the next one is another file.
        std::fs::rename(door.socket(), door.folder.join("before")).unwrap();
        let _second = door.bind().unwrap();
        assert_ne!(door.mark(), first);
        opened(first).close();
        assert!(door.socket().exists());
        opened(door.mark()).close();
        assert!(!door.socket().exists());
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// A door that is served, for whoever has this id.
    async fn served(uid: u32) -> (PathBuf, Door, watch::Sender<bool>) {
        let (at, mut door) = a_door();
        door.uid = uid;
        let data = at.join("data");
        std::fs::create_dir_all(&data).unwrap();
        on(&data, &door).unwrap();
        let (stop, stops) = watch::channel(false);
        let calls: Calls = Arc::new(|_| Router::new().fallback(async || "in"));
        tokio::spawn(keep(data, calls, stops));
        for _ in 0..500 {
            if door.listens().await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        (at, door, stop)
    }

    async fn ask(door: &Door) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = UnixStream::connect(door.socket()).await.unwrap();
        let request = b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(request).await;
        let mut heard = String::new();
        let _ = stream.read_to_string(&mut heard).await;
        heard
    }

    /// The connection is ours, and the door is for somebody else: it is closed without a word, whatever the rights of the file are.
    #[tokio::test]
    async fn another_user_hears_nothing() {
        for (uid, heard) in [(me(), true), (me() + 1, false)] {
            // Root is let in everywhere.
            let (at, door, _stop) = served(uid).await;
            let said = ask(&door).await;
            assert_eq!(
                said.starts_with("HTTP/1.1 200"),
                heard || me() == 0,
                "{said}"
            );
            if me() != 0 {
                assert_eq!(said.is_empty(), !heard);
            }
            std::fs::remove_dir_all(&at).unwrap();
        }
    }

    /// So many at once, and the next one waits. That is said, and is over as soon as there is room.
    #[tokio::test]
    async fn no_more_than_so_many_come_in() {
        let (at, door, _stop) = served(me()).await;
        assert_eq!(door.is_open().await, Ok(()));
        let mut all = Vec::new();
        for _ in 0..GUESTS {
            all.push(UnixStream::connect(door.socket()).await.unwrap());
        }
        let mut full = door.is_open().await;
        // The ones before it may only just be let in.
        for _ in 0..20 {
            if full.is_err() {
                break;
            }
            full = door.is_open().await;
        }
        assert!(full.unwrap_err().contains("bezet"));
        all.clear();
        let mut open = door.is_open().await;
        for _ in 0..20 {
            if open.is_ok() {
                break;
            }
            open = door.is_open().await;
        }
        assert_eq!(open, Ok(()));
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// Two servers, each with a data folder of its own, and one socket: the first one has it until it ends.
    #[tokio::test]
    async fn one_server_has_the_socket() {
        let (at, door, stop) = served(me()).await;
        let mark = door.mark();
        let why = door.listen().unwrap_err();
        assert!(why.contains("andere server"), "{why}");
        assert_eq!(door.mark(), mark, "it is still the one of the first");
        stop.send(true).unwrap();
        for _ in 0..500 {
            if door.listen().is_ok() {
                std::fs::remove_dir_all(&at).unwrap();
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the lock stayed");
    }
}
