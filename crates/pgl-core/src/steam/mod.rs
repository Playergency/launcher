//! Steam integration: the binary `shortcuts.vdf` reader and writer, our shortcut entry,
//! and finding Steam installs.

pub mod input;
pub mod install;
pub mod localconfig;
pub mod loginusers;
pub mod shortcut;
pub mod vdf;

use crate::os::fs::OpenOptionsExt as _;
use crate::os::libc;
use std::io::{self, Read as _};
use std::path::Path;

/// Reads a file of Steam's: at most `max` bytes (a larger file gives exactly `max`, which
/// its parser then refuses), and only a regular file. A link is followed (a symlinked
/// `shortcuts.vdf` is supported), but the file is opened without waiting: a FIFO or a device
/// under Steam's name never blocks the thread that reads it, it is an error.
pub fn read_file(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take(max).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn read_file_takes_only_regular_files_and_caps() {
        let t = tempfile::tempdir().expect("tmp");
        let f = t.path().join("f");
        std::fs::write(&f, b"0123456789").expect("w");
        assert_eq!(read_file(&f, 4).expect("r"), b"0123");
        assert_eq!(read_file(&f, 100).expect("r"), b"0123456789");
        let link = t.path().join("link");
        std::os::unix::fs::symlink(&f, &link).expect("ln");
        assert_eq!(read_file(&link, 100).expect("r"), b"0123456789");
        // A FIFO (nobody writes to it) is refused at once instead of blocking.
        let fifo = t.path().join("fifo");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        assert!(made.is_ok_and(|s| s.success()), "mkfifo");
        let err = read_file(&fifo, 100).expect_err("fifo");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(read_file(t.path(), 100).is_err());
        assert_eq!(
            read_file(&t.path().join("gone"), 1)
                .expect_err("gone")
                .kind(),
            io::ErrorKind::NotFound
        );
    }
}
