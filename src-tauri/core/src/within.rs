//! Files in the folder a server shares with its user (`EB_MCP_FILES`). Somebody else writes in it too, so between the look at a path and
//! the use of it a folder on the way can become a link to somewhere else, such as the data folder with the passwords. What counts is
//! therefore not what a path says, but where the file is that was opened.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

fn outside() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "not in the folder")
}

/// Opens a file to read, when it really is in `folder`, and says where. That one is followed through its links already.
pub fn read(folder: &Path, path: &Path) -> io::Result<(PathBuf, File)> {
    let real = std::fs::canonicalize(path)?;
    if !real.starts_with(folder) {
        return Err(outside());
    }
    let file = no_link(File::options().read(true)).open(&real)?;
    if !is_in(&file, folder)? || has_another_name(&file)? {
        return Err(outside());
    }
    Ok((real, file))
}

/// Whether the same file stands somewhere else as well: a link of that sort looks like a file of this folder, whatever it is.
#[cfg(unix)]
fn has_another_name(file: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let is = file.metadata()?;
    Ok(is.is_file() && is.nlink() > 1)
}

#[cfg(not(unix))]
fn has_another_name(_: &File) -> io::Result<bool> {
    Ok(false)
}

/// Makes `dir` in `folder`, with what is missing on the way. No link is followed.
#[cfg(unix)]
pub fn make_folder(folder: &Path, dir: &Path) -> io::Result<()> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Component;
    let below = dir.strip_prefix(folder).map_err(|_| outside())?;
    let mut at = no_link(File::options().read(true)).open(folder)?;
    for part in below.components() {
        let Component::Normal(name) = part else {
            return Err(outside());
        };
        let name = std::ffi::CString::new(name.as_bytes())?;
        // SAFETY: the folder is open and the name ends with a zero until the call is over.
        if unsafe { libc::mkdirat(at.as_raw_fd(), name.as_ptr(), 0o777) } < 0 {
            let why = io::Error::last_os_error();
            if why.kind() != io::ErrorKind::AlreadyExists {
                return Err(why);
            }
        }
        let how = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: as above.
        let next = unsafe { libc::openat(at.as_raw_fd(), name.as_ptr(), how) };
        if next < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: it was opened just now, and nobody else has it.
        at = unsafe { OwnedFd::from_raw_fd(next) }.into();
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn make_folder(folder: &Path, dir: &Path) -> io::Result<()> {
    match dir.starts_with(folder) {
        true => std::fs::create_dir_all(dir),
        false => Err(outside()),
    }
}

/// Makes a file `name` in `dir`, when that really is `folder` or in it. Never one that is there, nor what a link of that name leads to.
#[cfg(unix)]
pub fn make(folder: &Path, dir: &Path, name: &str) -> io::Result<File> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    if name.contains('/') {
        return Err(outside());
    }
    let dir = no_link(File::options().read(true)).open(dir)?;
    if !dir.metadata()?.is_dir() || !is_in(&dir, folder)? {
        return Err(outside());
    }
    let name = std::ffi::CString::new(name)?;
    let how = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: the folder is open and the name ends with a zero until the call is over.
    let made = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), how, 0o666) };
    if made < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it was opened just now, and nobody else has it.
    Ok(unsafe { OwnedFd::from_raw_fd(made) }.into())
}

#[cfg(not(unix))]
pub fn make(folder: &Path, dir: &Path, name: &str) -> io::Result<File> {
    if !dir.starts_with(folder) {
        return Err(outside());
    }
    File::options()
        .write(true)
        .create_new(true)
        .open(dir.join(name))
}

/// Not through a link in the last place, and without waiting for the other end of a pipe.
fn no_link(options: &mut std::fs::OpenOptions) -> &mut std::fs::OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options
}

fn is_in(file: &File, folder: &Path) -> io::Result<bool> {
    Ok(place_of(file)?.is_none_or(|place| place.starts_with(folder)))
}

/// Where an open file is, as the system has it now. `None` where that cannot be asked.
#[cfg(target_os = "macos")]
fn place_of(file: &File) -> io::Result<Option<PathBuf>> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStringExt;
    let mut room = vec![0_u8; libc::PATH_MAX as usize];
    // SAFETY: the file is open, and the room is as long as the call says it needs (PATH_MAX).
    let done = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, room.as_mut_ptr()) };
    if done < 0 {
        return Err(io::Error::last_os_error());
    }
    room.truncate(room.iter().position(|b| *b == 0).unwrap_or(room.len()));
    Ok(Some(std::ffi::OsString::from_vec(room).into()))
}

#[cfg(target_os = "linux")]
fn place_of(file: &File) -> io::Result<Option<std::path::PathBuf>> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).map(Some)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn place_of(_: &File) -> io::Result<Option<std::path::PathBuf>> {
    Ok(None)
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    fn two() -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let at = std::env::temp_dir().canonicalize().unwrap();
        let at = at.join(format!("ebmcp-within-{}", uuid::Uuid::new_v4()));
        let (shared, data) = (at.join("shared"), at.join("data"));
        for one in [&shared, &data] {
            std::fs::create_dir_all(one).unwrap();
        }
        std::fs::write(data.join("bon.pdf"), "geheim").unwrap();
        (at, shared, data)
    }

    #[test]
    fn only_what_is_in_the_folder_is_opened() {
        let (at, shared, data) = two();
        std::fs::create_dir(shared.join("in")).unwrap();
        std::fs::write(shared.join("in/bon.pdf"), "bon").unwrap();
        let text = |path: &Path| {
            let mut text = String::new();
            read(&shared, path)?.1.read_to_string(&mut text)?;
            io::Result::Ok(text)
        };
        assert_eq!(text(&shared.join("in/bon.pdf")).unwrap(), "bon");
        symlink(shared.join("in"), shared.join("also")).unwrap();
        assert_eq!(text(&shared.join("also/bon.pdf")).unwrap(), "bon");
        symlink(&data, shared.join("out")).unwrap();
        symlink(data.join("bon.pdf"), shared.join("out.pdf")).unwrap();
        // The very file of the other folder, under a name in this one.
        std::fs::hard_link(data.join("bon.pdf"), shared.join("same.pdf")).unwrap();
        for out in [
            "out/bon.pdf",
            "out.pdf",
            "../data/bon.pdf",
            "none",
            "same.pdf",
        ] {
            assert!(text(&shared.join(out)).is_err(), "{out}");
        }
        make(&shared, &shared.join("in"), "nieuw.pdf")
            .unwrap()
            .write_all(b"x")
            .unwrap();
        assert!(shared.join("in/nieuw.pdf").exists());
        let there = make(&shared, &shared.join("in"), "bon.pdf").unwrap_err();
        assert_eq!(there.kind(), io::ErrorKind::AlreadyExists);
        for (dir, name) in [
            ("out", "x"),
            ("in", "../x"),
            ("in", "/tmp/x"),
            (".", "out/x"),
        ] {
            assert!(
                make(&shared, &shared.join(dir), name).is_err(),
                "{dir} {name}"
            );
        }
        // Whatever a path says: what counts is where the open file is.
        let other = File::open(data.join("bon.pdf")).unwrap();
        assert!(!is_in(&other, &shared).unwrap() && is_in(&other, &data).unwrap());
        // Folders on the way as well, and none through a link.
        make_folder(&shared, &shared.join("new/below")).unwrap();
        make_folder(&shared, &shared.join("new/below")).unwrap();
        assert!(shared.join("new/below").is_dir());
        for dir in ["out/new", "also/new", "new/../../data/new"] {
            assert!(make_folder(&shared, &shared.join(dir)).is_err(), "{dir}");
        }
        assert!(make_folder(&shared, &data.join("new")).is_err());
        // The last folder is a real one, and a link stands halfway.
        std::fs::create_dir(data.join("sub")).unwrap();
        assert!(make(&shared, &shared.join("out/sub"), "x").is_err());
        assert_eq!(std::fs::read_dir(data.join("sub")).unwrap().count(), 0);
        std::fs::remove_dir(data.join("sub")).unwrap();
        assert_eq!(std::fs::read_dir(&data).unwrap().count(), 1);
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// A pipe nobody writes in: the look at it does not wait for that.
    #[test]
    fn a_pipe_does_not_hold_it_up() {
        let (at, shared, _) = two();
        let pipe = shared.join("pipe.pdf");
        let path = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
        // SAFETY: the path ends with a zero.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let (tell, hears) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tell.send(read(&shared, &pipe).map(|(_, file)| file.metadata().unwrap().is_file()))
        });
        let heard = hears
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(!heard.unwrap(), "it is no file, and that is seen");
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// Somebody turns a folder into a link and back, all the time. Nothing of the other folder is ever read, and nothing is made there.
    #[test]
    fn a_folder_that_becomes_a_link_meanwhile_gives_nothing_away() {
        let (at, shared, data) = two();
        std::fs::create_dir(shared.join("real")).unwrap();
        std::fs::write(shared.join("real/bon.pdf"), "bon").unwrap();
        symlink(&data, shared.join("link")).unwrap();
        std::fs::rename(shared.join("real"), shared.join("it")).unwrap();
        struct Over<'a>(&'a AtomicBool);
        impl Drop for Over<'_> {
            /// Also when a check below fails: else the other one goes on for ever.
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let over = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let _over = Over(&over);
            scope.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    let _ = std::fs::rename(shared.join("it"), shared.join("real"));
                    let _ = std::fs::rename(shared.join("link"), shared.join("it"));
                    let _ = std::fs::rename(shared.join("it"), shared.join("link"));
                    let _ = std::fs::rename(shared.join("real"), shared.join("it"));
                }
            });
            for n in 0..20_000 {
                let mut text = String::new();
                if let Ok((_, mut file)) = read(&shared, &shared.join("it/bon.pdf")) {
                    file.read_to_string(&mut text).unwrap();
                    assert_eq!(text, "bon");
                }
                let _ = make(&shared, &shared.join("it"), &format!("{n}"));
                let _ = make_folder(&shared, &shared.join(format!("it/f{n}")));
            }
        });
        assert_eq!(std::fs::read_dir(&data).unwrap().count(), 1);
        std::fs::remove_dir_all(&at).unwrap();
    }
}
