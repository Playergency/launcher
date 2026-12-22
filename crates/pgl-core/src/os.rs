//! The few OS items the crate uses, the same names on every platform.
//!
//! On unix every item here is the std or libc item itself (a re-export), so Linux behaviour is unchanged. On Windows
//! they are stand-ins with the meaning written next to each:
//!
//! - **Modes.** Windows has no permission bits; a file under the user's profile (`%APPDATA%`, `%LOCALAPPDATA%`)
//!   inherits that folder's ACL, which grants only the user, SYSTEM and Administrators – the same as 0700/0600 here.
//!   So every mode read is `0o700` (`0o500` for a read-only file) and every mode asked for is accepted as is; the
//!   checks that refuse a file "readable by others" therefore pass, and the folder's ACL is what keeps it private.
//!   Owners (`uid`) are always 0 and [`current_uid`] is 0 too.
//! - **No-follow.** `O_NOFOLLOW` becomes `FILE_FLAG_OPEN_REPARSE_POINT` (a symlink or junction is opened as itself,
//!   so the callers' "not a regular file" check refuses it) and `O_DIRECTORY` becomes `FILE_FLAG_BACKUP_SEMANTICS`
//!   (needed to open a folder at all). `O_CLOEXEC` and `O_NONBLOCK` mean nothing there (handles are not inherited
//!   unless asked; there are no FIFOs) and are 0.
//! - **Errno values** that cannot happen on Windows (`ELOOP`, `ENOTDIR` from a no-follow open, `ETXTBSY`) are values
//!   no Windows error has, so the branches that look for them are never taken; `EDQUOT` is `ERROR_DISK_FULL`.

#[cfg(unix)]
pub use libc;

pub mod beneath;
pub mod open;

/// The `libc` constants the crate uses (Windows stand-ins; see the module text).
#[cfg(windows)]
#[allow(non_camel_case_types)]
pub mod libc {
    pub type c_int = i32;
    pub const O_NOFOLLOW: c_int = 0x0001_0000;
    pub const O_DIRECTORY: c_int = 0x0002_0000;
    pub const O_CLOEXEC: c_int = 0;
    pub const O_NONBLOCK: c_int = 0;
    /// No Windows error has a negative code.
    pub const ELOOP: c_int = -40;
    pub const ENOTDIR: c_int = -20;
    pub const ETXTBSY: c_int = -26;
    pub const ENXIO: c_int = -6;
    /// `ERROR_HANDLE_DISK_FULL`.
    pub const EDQUOT: c_int = 39;
    /// `ERROR_DISK_FULL`.
    pub const ENOSPC: c_int = 112;
    /// ERROR_FILE_NOT_FOUND and ERROR_ACCESS_DENIED: what `raw_os_error` gives on Windows.
    pub const ENOENT: c_int = 2;
    pub const EACCES: c_int = 5;
}

/// `std::os::unix::fs` on unix; stand-in traits on Windows.
pub mod fs {
    #[cfg(unix)]
    pub use std::os::unix::fs::{
        DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink,
    };

    #[cfg(windows)]
    pub use self::win::*;

    #[cfg(windows)]
    mod win {
        use super::super::libc;

        /// `FILE_FLAG_OPEN_REPARSE_POINT`.
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        /// `FILE_FLAG_BACKUP_SEMANTICS`.
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;

        /// A file symlink (Windows needs Developer Mode or elevation for it; without, an error the caller reports).
        pub fn symlink(
            original: impl AsRef<std::path::Path>,
            link: impl AsRef<std::path::Path>,
        ) -> std::io::Result<()> {
            std::os::windows::fs::symlink_file(original, link)
        }

        pub trait OpenOptionsExt {
            /// No permission bits on Windows: the file inherits its folder's ACL.
            fn mode(&mut self, mode: u32) -> &mut Self;
            /// `O_NOFOLLOW` and `O_DIRECTORY` as their Windows flags; the rest are ignored.
            fn custom_flags(&mut self, flags: i32) -> &mut Self;
        }

        impl OpenOptionsExt for std::fs::OpenOptions {
            fn mode(&mut self, _mode: u32) -> &mut Self {
                self
            }
            fn custom_flags(&mut self, flags: i32) -> &mut Self {
                let mut win = 0;
                if flags & libc::O_NOFOLLOW != 0 {
                    win |= OPEN_REPARSE_POINT;
                }
                if flags & libc::O_DIRECTORY != 0 {
                    win |= BACKUP_SEMANTICS;
                }
                std::os::windows::fs::OpenOptionsExt::custom_flags(self, win)
            }
        }

        pub trait DirBuilderExt {
            /// No permission bits on Windows: the folder inherits its parent's ACL.
            fn mode(&mut self, mode: u32) -> &mut Self;
        }

        impl DirBuilderExt for std::fs::DirBuilder {
            fn mode(&mut self, _mode: u32) -> &mut Self {
                self
            }
        }

        pub trait PermissionsExt {
            /// `0o700`, or `0o500` for a read-only file (module text).
            fn mode(&self) -> u32;
        }

        impl PermissionsExt for std::fs::Permissions {
            fn mode(&self) -> u32 {
                if self.readonly() { 0o500 } else { 0o700 }
            }
        }

        pub trait MetadataExt {
            fn mode(&self) -> u32;
            fn uid(&self) -> u32;
            /// No file identity from a `Metadata` on Windows: `dev` is 0 and every `ino` call returns a new
            /// number, so a "same file?" test (`a.dev == b.dev && a.ino == b.ino`) is always false and the
            /// callers fall back to comparing content or copying again – slower, never wrong.
            fn dev(&self) -> u64;
            fn ino(&self) -> u64;
            /// No status-change time on Windows' `Metadata`: the last write, in seconds since the epoch.
            fn ctime(&self) -> i64;
        }

        static INO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

        impl MetadataExt for std::fs::Metadata {
            fn mode(&self) -> u32 {
                PermissionsExt::mode(&self.permissions())
            }
            fn uid(&self) -> u32 {
                0
            }
            fn dev(&self) -> u64 {
                0
            }
            fn ino(&self) -> u64 {
                INO.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            }
            fn ctime(&self) -> i64 {
                self.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .and_then(|d| i64::try_from(d.as_secs()).ok())
                    .unwrap_or(0)
            }
        }

        /// Windows has no FIFOs, sockets in the file system or device files the crate could meet.
        pub trait FileTypeExt {
            fn is_fifo(&self) -> bool;
            fn is_socket(&self) -> bool;
            fn is_char_device(&self) -> bool;
            fn is_block_device(&self) -> bool;
        }

        impl FileTypeExt for std::fs::FileType {
            fn is_fifo(&self) -> bool {
                false
            }
            fn is_socket(&self) -> bool {
                false
            }
            fn is_char_device(&self) -> bool {
                false
            }
            fn is_block_device(&self) -> bool {
                false
            }
        }
    }
}

/// `std::os::unix::ffi` on unix; on Windows the same names over `OsStr`'s encoded bytes (WTF-8, UTF-8 for any
/// valid Unicode path).
pub mod ffi {
    #[cfg(unix)]
    pub use std::os::unix::ffi::{OsStrExt, OsStringExt};

    #[cfg(windows)]
    pub use self::win::*;

    #[cfg(windows)]
    mod win {
        use std::ffi::{OsStr, OsString};

        pub trait OsStrExt {
            fn as_bytes(&self) -> &[u8];
            /// Bytes that are not UTF-8 (only a file written on another system) read as U+FFFD.
            fn from_bytes(bytes: &[u8]) -> &OsStr;
        }

        impl OsStrExt for OsStr {
            fn as_bytes(&self) -> &[u8] {
                self.as_encoded_bytes()
            }
            fn from_bytes(bytes: &[u8]) -> &OsStr {
                std::str::from_utf8(bytes).map_or(OsStr::new("\u{FFFD}"), OsStr::new)
            }
        }

        pub trait OsStringExt {
            fn into_vec(self) -> Vec<u8>;
        }

        impl OsStringExt for OsString {
            fn into_vec(self) -> Vec<u8> {
                self.into_encoded_bytes()
            }
        }
    }
}

/// `std::os::unix::process::CommandExt` on unix; on Windows `process_group` as `CREATE_NEW_PROCESS_GROUP`.
pub mod process {
    #[cfg(unix)]
    pub use std::os::unix::process::CommandExt;

    #[cfg(windows)]
    pub trait CommandExt {
        /// Any group number: a new console process group of its own (Ctrl+C of our console does not reach it).
        fn process_group(&mut self, pgroup: i32) -> &mut Self;
    }

    #[cfg(windows)]
    impl CommandExt for std::process::Command {
        fn process_group(&mut self, _pgroup: i32) -> &mut Self {
            std::os::windows::process::CommandExt::creation_flags(self, 0x0000_0200)
        }
    }
}

/// `std::os::unix::net` on unix; on Windows a `UnixStream` that never connects (sway's IPC: the Linux split chain).
pub mod net {
    #[cfg(unix)]
    pub use std::os::unix::net::UnixStream;

    #[cfg(windows)]
    #[derive(Debug)]
    pub struct UnixStream;

    #[cfg(windows)]
    impl UnixStream {
        pub fn connect(_path: impl AsRef<std::path::Path>) -> std::io::Result<UnixStream> {
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Unix sockets are not used on Windows",
            ))
        }
        pub fn set_read_timeout(&self, _t: Option<std::time::Duration>) -> std::io::Result<()> {
            Ok(())
        }
        pub fn set_write_timeout(&self, _t: Option<std::time::Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[cfg(windows)]
    impl std::io::Read for UnixStream {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Ok(0)
        }
    }

    #[cfg(windows)]
    impl std::io::Write for UnixStream {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
}

/// A local IPC stream to another program of this user (Discord's `discord-ipc-N`): tokio's Unix socket on unix, a
/// tokio named pipe client on Windows. Both read and write without blocking a thread.
pub mod ipc {
    #[cfg(unix)]
    pub type Stream = tokio::net::UnixStream;
    #[cfg(windows)]
    pub type Stream = tokio::net::windows::named_pipe::NamedPipeClient;

    /// Connects to the socket (unix) or the pipe (Windows, `\\.\pipe\NAME`) at `path`.
    #[cfg(unix)]
    pub async fn connect(path: &std::path::Path) -> std::io::Result<Stream> {
        tokio::net::UnixStream::connect(path).await
    }

    /// Connects to the socket (unix) or the pipe (Windows, `\\.\pipe\NAME`) at `path`. A busy pipe is an error
    /// like a missing one: the caller tries again later.
    #[cfg(windows)]
    pub async fn connect(path: &std::path::Path) -> std::io::Result<Stream> {
        tokio::net::windows::named_pipe::ClientOptions::new().open(path)
    }
}

/// The owner every file of this user reads as on Windows (module text).
#[cfg(windows)]
pub fn current_uid() -> u32 {
    0
}

/// fsync of a file or a folder by path. Windows flushes only a handle opened for writing and cannot flush a folder
/// at all (NTFS journals a rename itself): a folder is nothing to do there, a file is opened for writing.
#[cfg(windows)]
pub fn sync_path(path: &std::path::Path) -> std::io::Result<()> {
    if std::fs::metadata(path)?.is_dir() {
        return Ok(());
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|f| f.sync_all())
}

/// fsync of a file or a folder by path (a folder: so a rename or a removal in it is on the disk).
#[cfg(unix)]
pub fn sync_path(path: &std::path::Path) -> std::io::Result<()> {
    std::fs::File::open(path).and_then(|d| d.sync_all())
}

/// fsync of an open folder handle: nothing on Windows (see [`sync_path`]).
pub fn sync_dir_handle(dir: &std::fs::File) -> std::io::Result<()> {
    if cfg!(windows) {
        Ok(())
    } else {
        dir.sync_all()
    }
}

#[cfg(unix)]
pub use rustix;

/// The `rustix` items the crate uses (Windows stand-ins).
#[cfg(windows)]
pub mod rustix {
    pub mod process {
        use std::os::windows::process::CommandExt;

        /// `CREATE_NO_WINDOW`: `taskkill` flashes no console.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Signal {
            /// `taskkill /T`: asks every window of the tree to close (WM_CLOSE), as SIGTERM asks a game to quit.
            TERM,
            /// `taskkill /T /F`: ends the tree at once.
            KILL,
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Pid(u32);

        impl Pid {
            pub fn from_raw(raw: i32) -> Option<Pid> {
                u32::try_from(raw).ok().filter(|p| *p != 0).map(Pid)
            }
        }

        /// The process tree rooted at `pid` (Windows has no process groups; the game was started with
        /// `CREATE_NEW_PROCESS_GROUP`, and `taskkill /T` follows the parent links of its children).
        pub fn kill_process_group(pid: Pid, signal: Signal) -> std::io::Result<()> {
            let mut cmd = std::process::Command::new("taskkill");
            cmd.arg("/PID").arg(pid.0.to_string()).arg("/T");
            if signal == Signal::KILL {
                cmd.arg("/F");
            }
            let status = cmd
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()?;
            if status.success() {
                Ok(())
            } else {
                Err(std::io::Error::other(format!("taskkill: {status}")))
            }
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Uid(u32);

        impl Uid {
            pub fn as_raw(self) -> u32 {
                self.0
            }
            /// An elevated Windows process is not "root" for the crate's checks (they guard Linux's uid 0 only).
            pub fn is_root(self) -> bool {
                false
            }
        }

        /// The owner every file of this user reads as on Windows (`crate::os`).
        pub fn geteuid() -> Uid {
            Uid(0)
        }

        pub fn getuid() -> Uid {
            Uid(0)
        }

        /// One process (not its tree): `taskkill` without `/T`.
        pub fn kill_process(pid: Pid, signal: Signal) -> std::io::Result<()> {
            let mut cmd = std::process::Command::new("taskkill");
            cmd.arg("/PID").arg(pid.0.to_string());
            if signal == Signal::KILL {
                cmd.arg("/F");
            }
            let status = cmd
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()?;
            if status.success() {
                Ok(())
            } else {
                Err(std::io::Error::other(format!("taskkill: {status}")))
            }
        }
    }

    pub mod fs {
        #[derive(Clone, Copy, Debug, Default)]
        pub struct OFlags;

        impl OFlags {
            pub fn empty() -> Self {
                OFlags
            }
        }

        /// Windows handles have no status flags to change (no `O_NONBLOCK` was set).
        pub fn fcntl_setfl(_file: &std::fs::File, _flags: OFlags) -> std::io::Result<()> {
            Ok(())
        }
    }

    pub mod time {
        #[derive(Clone, Copy, Debug)]
        pub enum ClockId {
            Monotonic,
        }

        #[derive(Clone, Copy, Debug)]
        pub struct Timespec {
            pub tv_sec: i64,
            pub tv_nsec: i64,
        }

        /// Windows: the system clock (the rig's timestamps are compared between processes, and std exposes no
        /// shared monotonic clock without `unsafe`); a clock step during a rig run would show in its timings.
        pub fn clock_gettime(_id: ClockId) -> Timespec {
            let d = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            Timespec {
                tv_sec: i64::try_from(d.as_secs()).unwrap_or(0),
                tv_nsec: i64::from(d.subsec_nanos()),
            }
        }
    }

    pub mod rand {
        #[derive(Clone, Copy, Debug, Default)]
        pub struct GetRandomFlags;

        impl GetRandomFlags {
            pub fn empty() -> Self {
                GetRandomFlags
            }
        }

        /// rustix's error type stand-in: callers turn it into an `io::Error` with `.into`, as on unix.
        #[derive(Debug)]
        pub struct Errno(std::io::Error);

        impl From<Errno> for std::io::Error {
            fn from(e: Errno) -> Self {
                e.0
            }
        }

        /// The system's CSPRNG (`ProcessPrng` through the `getrandom` crate); fills the whole buffer.
        pub fn getrandom(buf: &mut [u8], _flags: GetRandomFlags) -> Result<usize, Errno> {
            getrandom::fill(buf).map_err(|e| Errno(std::io::Error::other(e.to_string())))?;
            Ok(buf.len())
        }
    }
}

/// The bytes an unprivileged user may still write on the file system that holds `path`; `None` when it cannot be
/// asked. The nearest existing folder of `path` is asked (a file: its folder), so a folder not made yet is answered
/// for where it will be.
/// Unix: statvfs (free blocks for non-root times the fragment size). Windows: `GetDiskFreeSpaceExW`'s bytes available
/// to the caller (quotas included), through winsafe's safe API.
pub fn free_bytes(path: &std::path::Path) -> Option<u64> {
    let at = path
        .ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.is_dir())?;
    free_bytes_at(at)
}

#[cfg(unix)]
fn free_bytes_at(at: &std::path::Path) -> Option<u64> {
    let s = rustix::fs::statvfs(at).ok()?;
    Some(s.f_bavail.saturating_mul(s.f_frsize))
}

#[cfg(windows)]
fn free_bytes_at(at: &std::path::Path) -> Option<u64> {
    // Any folder on the volume is accepted, not only its root; a path that is not Unicode cannot be passed.
    let dir = at.to_str()?;
    let mut avail = 0u64;
    winsafe::GetDiskFreeSpaceEx(Some(dir), Some(&mut avail), None, None).ok()?;
    Some(avail)
}

#[cfg(test)]
mod tests {
    /// The probe answers on every platform (Windows too): an existing folder and a folder not made
    /// yet under it are answered for the same disk, and a file's folder is asked for a file.
    #[test]
    fn free_space_is_answered_for_a_folder_and_for_one_not_made_yet() {
        let dir = tempfile::tempdir().unwrap();
        let here = super::free_bytes(dir.path()).expect("the probe answers for an existing folder");
        assert!(here > 0, "a test machine's temp disk has room");
        let later = super::free_bytes(&dir.path().join("not").join("made").join("yet"))
            .expect("the probe answers for a folder not made yet");
        // Other writers share the disk: the two answers are close, not equal.
        assert!(here.abs_diff(later) < 1 << 30, "{here} vs {later}");
        std::fs::write(dir.path().join("f"), b"x").unwrap();
        assert!(super::free_bytes(&dir.path().join("f")).is_some());
    }
}
