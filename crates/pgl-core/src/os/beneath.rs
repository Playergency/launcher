//! Writing below a folder that holds untrusted content (a game folder) without ever following a link on the way.
//!
//! [`open_dir`] walks `base/rel` one part at a time and makes the missing folders. On unix every step is an
//! `openat` of the folder opened before it with `O_NOFOLLOW | O_DIRECTORY` (rustix, a safe API), so the folder the
//! walk ends in is the one it checked: a part that is a link, or that another process swaps for a link at any moment,
//! fails the open instead of leading elsewhere. Files are then made, renamed and removed by name inside that open
//! folder (`openat` with `O_CREAT | O_EXCL | O_NOFOLLOW`, `renameat`, `unlinkat`), never by a path walked again.
//!
//! Windows has no `openat` in std or a safe crate we use: each part is checked with `symlink_metadata` (a symlink or a
//! junction refuses) right before the step, and a file is created new with `FILE_FLAG_OPEN_REPARSE_POINT`. That is a
//! check right before the write, not a held handle: a process swapping a folder between the two can still redirect
//! it (SECURITY-CHECKLIST.md "Pre-1.0 security review fixes").
//!
//! `base` itself is trusted (the launcher made it, or the player pointed at it) and is followed.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// A folder below `base`, opened by [`open_dir`].
#[derive(Debug)]
pub struct Dir {
    #[cfg(unix)]
    fd: std::os::fd::OwnedFd,
    path: PathBuf,
}

/// The refusal of a link on the way, as an I/O error (`InvalidInput`, the text names the part).
fn link_refused(at: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{} is a link", at.display()),
    )
}

fn plain_parts(rel: &Path) -> io::Result<Vec<&OsStr>> {
    (rel.components())
        .map(|c| match c {
            Component::Normal(n) => Ok(n),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{}: not a plain relative path", rel.display()),
            )),
        })
        .collect()
}

/// Opens `base/rel` (a plain relative path; empty: `base` itself), making the folders that are missing when `create`
/// (else a missing one fails `NotFound`); a part that is a link, or not a folder, fails.
pub fn open_dir(base: &Path, rel: &Path, create: bool) -> io::Result<Dir> {
    let parts = plain_parts(rel)?;
    if create {
        fs::create_dir_all(base)?;
    }
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, mkdirat, openat};
        let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let mut fd = openat(rustix::fs::CWD, base, dir_flags, Mode::empty())?;
        let mut path = base.to_path_buf();
        for p in parts {
            path.push(p);
            if create {
                match mkdirat(&fd, p, Mode::from_raw_mode(0o755)) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            fd = match openat(&fd, p, dir_flags | OFlags::NOFOLLOW, Mode::empty()) {
                Ok(fd) => fd,
                // A link (ELOOP), or a link or file where a folder should be (ENOTDIR).
                Err(rustix::io::Errno::LOOP | rustix::io::Errno::NOTDIR) => {
                    return Err(link_refused(&path));
                }
                Err(e) => return Err(e.into()),
            };
        }
        Ok(Dir { fd, path })
    }
    #[cfg(windows)]
    {
        let mut path = base.to_path_buf();
        for p in parts {
            path.push(p);
            match fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => return Err(link_refused(&path)),
                Ok(m) if !m.is_dir() => return Err(link_refused(&path)),
                Ok(_) => {}
                Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
                    match fs::create_dir(&path) {
                        Ok(()) => {}
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(e) => return Err(e),
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(Dir { path })
    }
}

/// [`open_dir`] of `rel`'s folder, and `rel`'s last part.
pub fn open_parent<'a>(base: &Path, rel: &'a Path, create: bool) -> io::Result<(Dir, &'a OsStr)> {
    let name = rel.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{}: no file name", rel.display()),
        )
    })?;
    let dir = open_dir(base, rel.parent().unwrap_or(Path::new("")), create)?;
    Ok((dir, name))
}

impl Dir {
    /// The folder's path, for messages.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A new file `name` here, for writing; an existing one (a link included) fails.
    pub fn create_new(&self, name: &OsStr) -> io::Result<fs::File> {
        #[cfg(unix)]
        {
            use rustix::fs::{Mode, OFlags, openat};
            let flags =
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            Ok(openat(&self.fd, name, flags, Mode::from_raw_mode(0o644))?.into())
        }
        #[cfg(windows)]
        {
            use crate::os::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(crate::os::libc::O_NOFOLLOW)
                .open(self.path.join(name))
        }
    }

    /// The file `name` here, for reading; a link fails.
    pub fn open_read(&self, name: &OsStr) -> io::Result<fs::File> {
        #[cfg(unix)]
        {
            use rustix::fs::{Mode, OFlags, openat};
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            match openat(&self.fd, name, flags, Mode::empty()) {
                Ok(fd) => Ok(fd.into()),
                Err(rustix::io::Errno::LOOP) => Err(link_refused(&self.path.join(name))),
                Err(e) => Err(e.into()),
            }
        }
        #[cfg(windows)]
        {
            let at = self.path.join(name);
            if fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(link_refused(&at));
            }
            fs::File::open(at)
        }
    }

    /// Renames `from` to `to`, both here (a link at `to` is replaced, never followed).
    pub fn rename(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        #[cfg(unix)]
        {
            Ok(rustix::fs::renameat(&self.fd, from, &self.fd, to)?)
        }
        #[cfg(windows)]
        {
            fs::rename(self.path.join(from), self.path.join(to))
        }
    }

    /// Removes the file (or link) `name` here; a missing one is fine.
    pub fn remove_file(&self, name: &OsStr) -> io::Result<()> {
        #[cfg(unix)]
        let r: io::Result<()> =
            rustix::fs::unlinkat(&self.fd, name, rustix::fs::AtFlags::empty()).map_err(Into::into);
        #[cfg(windows)]
        let r = fs::remove_file(self.path.join(name));
        match r {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }

    /// Replaces `name` here with `bytes`: a new temporary file beside it, written, synced, renamed over it.
    pub fn write_atomic(&self, name: &OsStr, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        self.write_with(name, |f| f.write_all(bytes))
    }

    /// Replaces `name` here with what `fill` writes into a new temporary file beside it (`.<name>.pgl-part`, a stale
    /// one removed first), synced and renamed over it; on an error the temporary file is removed.
    pub fn write_with<T>(
        &self,
        name: &OsStr,
        fill: impl FnOnce(&mut fs::File) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut tmp = std::ffi::OsString::from(".");
        tmp.push(name);
        tmp.push(".pgl-part");
        self.remove_file(&tmp)?;
        let mut f = self.create_new(&tmp)?;
        let done = fill(&mut f)
            .and_then(|v| f.sync_all().map(|()| v))
            .and_then(|v| self.rename(&tmp, name).map(|()| v));
        if done.is_err() {
            let _ = self.remove_file(&tmp);
        }
        done
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_link_on_the_way_or_at_the_name_is_never_followed() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("game");
        let outside = d.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(base.join("config")).unwrap();
        std::os::unix::fs::symlink(&outside, base.join("mods")).unwrap();
        // A folder that is a link fails, deep or not.
        let e = open_dir(&base, Path::new("mods"), true).unwrap_err();
        assert!(e.to_string().contains("is a link"), "{e}");
        assert!(open_dir(&base, Path::new("mods/sub"), true).is_err());
        assert!(!outside.join("sub").exists());
        // A missing folder is made; a file is written by name inside the opened folder.
        assert_eq!(
            open_dir(&base, Path::new("config/deep"), false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        let dir = open_dir(&base, Path::new("config/deep"), true).unwrap();
        dir.write_atomic(OsStr::new("a.txt"), b"x").unwrap();
        assert_eq!(fs::read(base.join("config/deep/a.txt")).unwrap(), b"x");
        // A link at the name is replaced, its target untouched; one at the temporary name is removed, not written
        // through.
        fs::write(outside.join("t"), b"keep").unwrap();
        std::os::unix::fs::symlink(outside.join("t"), base.join("config/deep/b.txt")).unwrap();
        std::os::unix::fs::symlink(outside.join("t"), base.join("config/deep/.c.txt.pgl-part"))
            .unwrap();
        dir.write_atomic(OsStr::new("b.txt"), b"new").unwrap();
        dir.write_atomic(OsStr::new("c.txt"), b"new").unwrap();
        assert_eq!(fs::read(outside.join("t")).unwrap(), b"keep");
        assert!(
            !fs::symlink_metadata(base.join("config/deep/b.txt"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        // Reading a link fails.
        std::os::unix::fs::symlink(outside.join("t"), base.join("config/deep/l")).unwrap();
        assert!(dir.open_read(OsStr::new("l")).is_err());
        // The folder stays the one opened, even when its path is swapped for a link afterwards.
        fs::rename(base.join("config/deep"), d.path().join("moved")).unwrap();
        std::os::unix::fs::symlink(&outside, base.join("config/deep")).unwrap();
        dir.write_atomic(OsStr::new("late.txt"), b"x").unwrap();
        assert!(d.path().join("moved/late.txt").is_file());
        assert!(!outside.join("late.txt").exists());
        // `..` and absolute parts are refused outright.
        assert!(open_dir(&base, Path::new("../x"), true).is_err());
        assert!(open_dir(&base, Path::new("/etc"), true).is_err());
    }
}
