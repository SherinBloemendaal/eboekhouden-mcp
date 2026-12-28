//! A lock of the system on a file: one program at a time, and one part of a program at a time.
//!
//! It goes with the program that has it, also when that is killed. But it is of the open file and not of the program, and a program that is
//! being started has a copy of every open file until it begins to run: the one of 1Password for a password, the one that checks a yes. So a lock
//! that is let go of by closing its file stays on for that moment, and whoever comes next hears that somebody has it, while nobody does.
//! `Lock` lets go of the lock itself first, and that ends it for every copy. No lock is taken but through here.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

/// A file with the lock on it, for as long as this is there.
#[derive(Debug)]
pub struct Lock(File);

impl Lock {
    /// Takes it now, or not at all.
    pub fn of(file: File) -> Result<Self, TryLockError> {
        file.try_lock().map(|()| Self(file))
    }

    /// The one on the file at `path`, that is made when it is not there. Waits this long at most, and is `WouldBlock` then.
    pub fn on(path: &Path, wait: Duration) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true);
        let file = options.open(path)?;
        let until = Instant::now() + wait;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self(file)),
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(why) => return Err(why.into()),
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // When this does not work it goes with the file.
        let _ = self.0.unlock();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The copy of the open file that a program has while it starts holds nobody up once the lock was let go of. This one begins to run only
    /// when it is told to.
    #[test]
    fn it_is_free_while_another_program_starts() {
        use std::os::unix::process::CommandExt;
        const LONG: Duration = Duration::from_secs(30);
        let dir = std::env::temp_dir().join(format!("ebmcp-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let [path, forked, go, begun] =
            ["lock", "forked", "go", "begun"].map(|name| dir.join(name));
        let held = Lock::on(&path, Duration::ZERO).unwrap();
        let name = |path: &Path| std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        let (mark, told) = (name(&forked), name(&go));
        let mut slow = std::process::Command::new("touch");
        slow.arg(&begun);
        // SAFETY: it makes a file, looks for another and sleeps, by calls that may be made before a program begins.
        unsafe {
            slow.pre_exec(move || {
                let made = libc::open(mark.as_ptr(), libc::O_CREAT | libc::O_WRONLY, 0o600);
                libc::close(made);
                // Not for ever, when nobody tells it.
                for _ in 0..2 * LONG.as_millis() / 10 {
                    if libc::access(told.as_ptr(), libc::F_OK) == 0 {
                        break;
                    }
                    libc::usleep(10_000);
                }
                Ok(())
            })
        };
        std::thread::scope(|scope| {
            let starts = scope.spawn(move || slow.status());
            let until = Instant::now() + LONG;
            while !forked.exists() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            let there = forked.exists();
            let taken = Lock::on(&path, Duration::ZERO).err().map(|e| e.kind());
            drop(held);
            let next = Lock::on(&path, Duration::ZERO);
            let too_soon = begun.exists();
            // Before anything that can fail: it waits for this.
            std::fs::write(&go, "").unwrap();
            assert!(there && !too_soon, "it did not start as it has to here");
            assert_eq!(taken, Some(io::ErrorKind::WouldBlock), "it is held");
            assert!(next.is_ok(), "{next:?}");
            assert!(starts.join().unwrap().unwrap().success());
        });
        assert!(begun.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
