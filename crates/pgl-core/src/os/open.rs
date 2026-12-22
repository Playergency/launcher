//! A folder in the system's file manager and a page in its browser: `xdg-open` on Linux, the shell's own `explore`
//! and `open` on Windows (`ShellExecute`, through winsafe's safe API). The path or the address goes over as one
//! value, never through a command line or a shell.

use std::io;
use std::path::Path;

/// Whether this system can open one at all: `xdg-open` on the PATH; Windows always (Explorer is the desktop). Whether
/// anybody could see it (Steam's gaming mode) is the caller's to know.
pub fn available() -> bool {
    cfg!(windows)
        || std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join("xdg-open").is_file()))
}

/// Opens folder `dir` in the file manager; anything that is not a folder is refused (a program would be run).
pub fn folder(dir: &Path) -> io::Result<()> {
    if !dir.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            format!("{}: not a folder", dir.display()),
        ));
    }
    start_folder(dir)
}

/// Opens `url` in the browser: an `https://` address only, with nothing in it that no address has (a space, a quote, a
/// backslash, a control character: a browser's registered command line puts the address between quotes).
pub fn page(url: &str) -> io::Result<()> {
    let odd = |c: char| c.is_whitespace() || c.is_control() || "\"'<>\\^`|".contains(c);
    if !url.starts_with("https://") || url.chars().any(odd) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{url}: not an https address"),
        ));
    }
    start_page(url)
}

#[cfg(unix)]
fn start_folder(dir: &Path) -> io::Result<()> {
    xdg_open(dir.as_os_str())
}

#[cfg(unix)]
fn start_page(url: &str) -> io::Result<()> {
    xdg_open(url.as_ref())
}

/// Reaped off the caller's thread: `xdg-open` returns at once, the file manager stays.
#[cfg(unix)]
fn xdg_open(what: &std::ffi::OsStr) -> io::Result<()> {
    use std::process::{Command, Stdio};
    let mut child = Command::new("xdg-open")
        .arg(what)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("xdg-open: {e}")))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The verb `explore` is a folder's alone: a file swapped in after the check is an error, never run.
#[cfg(windows)]
fn start_folder(dir: &Path) -> io::Result<()> {
    // One kind of separator: Explorer opens Documents for a path with a `/` in it.
    let dir: std::path::PathBuf = std::path::absolute(dir)?.components().collect();
    let dir = dir
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a Unicode path"))?;
    shell_execute("explore", dir.to_string())
}

#[cfg(windows)]
fn start_page(url: &str) -> io::Result<()> {
    shell_execute("open", url.to_string())
}

/// `ShellExecute` on a thread of its own with COM started (Microsoft asks for it: the shell may hand the work to an
/// extension); the caller waits a moment for a refusal, not for a slow Explorer.
#[cfg(windows)]
fn shell_execute(verb: &'static str, what: String) -> io::Result<()> {
    use winsafe::prelude::Handle as _;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("pgl-open".into())
        .spawn(move || {
            let _com = winsafe::CoInitializeEx(
                winsafe::co::COINIT::APARTMENTTHREADED | winsafe::co::COINIT::DISABLE_OLE1DDE,
            );
            let r = winsafe::HWND::NULL.ShellExecute(
                verb,
                &what,
                None,
                None,
                winsafe::co::SW::SHOWNORMAL,
            );
            let _ = tx.send(r.map_err(|e| io::Error::from_raw_os_error(e.raw() as i32)));
        })?;
    rx.recv_timeout(std::time::Duration::from_secs(2))
        .unwrap_or(Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Refused before anything is started.
    #[test]
    fn only_a_folder_and_only_an_https_address() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("run.exe");
        std::fs::write(&file, b"x").unwrap();
        assert!(folder(&file).is_err());
        assert!(folder(&d.path().join("gone")).is_err());
        for url in [
            "http://x",
            "file:///etc",
            "https://a b",
            "https://a\"--flag",
            "https://a\\b",
            "https://a\nb",
            "",
        ] {
            assert!(page(url).is_err(), "{url:?}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn windows_always_has_explorer() {
        assert!(available());
    }

    /// The real thing on a desktop: `PGL_OPEN_DIR=<folder> cargo test -p pgl-core -- --ignored opens_a_real_folder`
    /// (on Windows from the console user's desktop); `PGL_OPEN_URL` for a page.
    #[test]
    #[ignore = "opens a window on the desktop"]
    fn opens_a_real_folder() {
        if let Some(dir) = std::env::var_os("PGL_OPEN_DIR") {
            folder(Path::new(&dir)).unwrap();
        }
        if let Ok(url) = std::env::var("PGL_OPEN_URL") {
            page(&url).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
