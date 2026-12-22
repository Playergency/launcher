//! Small filesystem helpers shared by the crate.

use crate::error::{Error, Result};
use crate::os::fs::{MetadataExt as _, OpenOptionsExt};
use crate::os::libc;
use std::{
    fs,
    io::Write,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Replaces `path` with `bytes` atomically: a unique temp file next to it (created new, never
/// following a planted file), written, fsynced, renamed into place, then the folder fsynced.
/// On any error the temp file is removed and `path` keeps its old content.
pub fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| Error::Config(format!("{} has no parent folder", path.display())))?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(
        ".{file_name}.tmp.{}.{}",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut created = false;
    let mut write = || -> Result<()> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&tmp)
            .map_err(io_err(&tmp))?;
        created = true;
        f.write_all(bytes).map_err(io_err(&tmp))?;
        f.sync_all().map_err(io_err(&tmp))?;
        fs::rename(&tmp, path).map_err(io_err(path))
    };
    if let Err(e) = write() {
        // Only a file this call created is removed, never a foreign one at the same name.
        if created {
            let _ = fs::remove_file(&tmp);
        }
        return Err(e);
    }
    crate::os::sync_path(dir).map_err(io_err(dir))
}

/// [`write_atomic`] for a settings file that is the player's own (`options.txt`, a shader loader's settings,
/// `servers.dat`): one linked in from elsewhere (dotfiles, a synced folder) stays a link, and the file it names is
/// replaced, keeping its mode – as the game itself writes it. A link that names no regular file is an error and is
/// left as it is. Never for a path a pack names or a launcher record: those replace a link ([`write_atomic`]) or
/// refuse it (`os::beneath`).
pub fn write_players_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if !fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return write_atomic(path, bytes, 0o644);
    }
    let target = fs::canonicalize(path).map_err(io_err(path))?;
    let meta = fs::metadata(&target).map_err(io_err(path))?;
    if !meta.is_file() {
        return Err(io_err(path)(std::io::Error::other(
            "a link to something that is not a file",
        )));
    }
    write_atomic(&target, bytes, meta.mode() & 0o777)
}

/// Runs blocking filesystem work off the async runtime.
pub(crate) async fn blocking<T: Send + 'static>(
    what: &Path,
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Error::Io {
            path: what.to_path_buf(),
            source: std::io::Error::other(e),
        })?
}

/// How long [`spawn_retrying_busy`] keeps trying a program that is "busy".
const BUSY_FOR: std::time::Duration = std::time::Duration::from_secs(2);

/// Starts a program with `spawn`, trying again for a moment while the kernel calls it busy
/// (`ETXTBSY`). A file this process has just written (the Java runtime of a fresh install, a
/// script) can still be open for writing in a child another thread forked before that child's
/// `exec` closed the inherited descriptor (rust-lang/rust#114554); the hold ends with that
/// `exec`, within milliseconds. Any other error, and a busy one that lasts, is returned as is.
pub fn spawn_retrying_busy<T>(spawn: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    spawn_retrying_busy_for(spawn, BUSY_FOR)
}

fn spawn_retrying_busy_for<T>(
    mut spawn: impl FnMut() -> std::io::Result<T>,
    bound: std::time::Duration,
) -> std::io::Result<T> {
    let started = std::time::Instant::now();
    let mut pause = std::time::Duration::from_millis(5);
    // The first busy answer is always tried again: on a stalled host (the arm64 check's tests under qemu-user) the clock could pass the bound before the first answer came back, and a start that the next try would
    // have made was reported busy without one.
    let mut first = true;
    loop {
        match spawn() {
            Err(e)
                if e.raw_os_error() == Some(libc::ETXTBSY)
                    && (std::mem::take(&mut first) || started.elapsed() < bound) =>
            {
                std::thread::sleep(pause);
                pause = (pause * 2).min(std::time::Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_program_is_tried_again_and_other_errors_are_not() {
        let busy = || std::io::Error::from_raw_os_error(libc::ETXTBSY);
        let mut tries = 0;
        let r = spawn_retrying_busy(|| {
            tries += 1;
            if tries < 3 { Err(busy()) } else { Ok(tries) }
        });
        assert_eq!(r.unwrap(), 3);

        let mut tries = 0;
        let r: std::io::Result<()> = spawn_retrying_busy(|| {
            tries += 1;
            Err(std::io::Error::from_raw_os_error(libc::ENOENT))
        });
        assert_eq!(r.unwrap_err().raw_os_error(), Some(libc::ENOENT));
        assert_eq!(tries, 1, "only a busy program is tried again");

        // A hold that lasts is reported, after the bound: counted in tries, not read off the clock (a loaded host
        // stretches the pauses and only lowers the count). 50 ms takes tries at 0, 5, 15, 35 and 75 ms; the default
        // bound would take about 25.
        let mut tries = 0;
        let r: std::io::Result<()> = spawn_retrying_busy_for(
            || {
                tries += 1;
                Err(busy())
            },
            std::time::Duration::from_millis(50),
        );
        assert_eq!(r.unwrap_err().raw_os_error(), Some(libc::ETXTBSY));
        assert!((2..=5).contains(&tries), "{tries} tries");
    }

    /// The real race: a script written by this process, started while other threads fork
    /// and exec all the time. Without the retry this fails within a few hundred starts.
    /// Unix only: ETXTBSY from a descriptor a fork inherited has no Windows counterpart.
    #[cfg(unix)]
    #[test]
    fn a_freshly_written_script_starts_while_other_threads_fork() {
        let d = tempfile::tempdir().unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let forkers: Vec<_> = (0..4)
            .map(|_| {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        let _ = std::process::Command::new("/bin/true").status();
                    }
                })
            })
            .collect();
        for i in 0..200 {
            let script = d.path().join(format!("s{i}"));
            write_atomic(&script, b"#!/bin/sh\nexit 0\n", 0o755).unwrap();
            let status = spawn_retrying_busy(|| std::process::Command::new(&script).spawn())
                .unwrap_or_else(|e| panic!("start {i}: {e}"))
                .wait()
                .unwrap();
            assert!(status.success());
        }
        stop.store(true, Ordering::Relaxed);
        forkers.into_iter().for_each(|f| f.join().unwrap());
    }

    #[test]
    fn writes_replaces_and_leaves_no_temp() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.json");
        write_atomic(&p, b"one", 0o644).unwrap();
        write_atomic(&p, b"two", 0o600).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        crate::testing::assert_mode(&p, 0o600);
        let names: Vec<_> = fs::read_dir(d.path()).unwrap().collect();
        assert_eq!(names.len(), 1);
    }

    #[test]
    fn failed_write_keeps_old_content() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        write_atomic(&p, b"old", 0o644).unwrap();
        // A directory in the way of the rename makes it fail.
        let blocked = d.path().join("dir");
        fs::create_dir_all(blocked.join("x")).unwrap();
        assert!(write_atomic(&blocked, b"new", 0o644).is_err());
        assert_eq!(fs::read(&p).unwrap(), b"old");
        let leftovers = fs::read_dir(d.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".tmp.")
            })
            .count();
        assert_eq!(leftovers, 0);
    }
}
