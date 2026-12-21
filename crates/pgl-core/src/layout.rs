//! Where the launcher keeps its data, and safe joining of untrusted relative paths.

use crate::error::{Error, PathError, Result};
use crate::os::fs::{DirBuilderExt, OpenOptionsExt};
use crate::os::libc;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Joins a `/`-separated relative path onto `base`, refusing anything that could escape it.
pub fn safe_join(base: &Path, rel: &str) -> Result<PathBuf> {
    if rel.is_empty() {
        return Err(PathError::Empty.into());
    }
    if rel.starts_with('/') {
        return Err(PathError::Absolute.into());
    }
    if rel.contains('\\') || rel.contains('\0') {
        return Err(PathError::InvalidChar.into());
    }
    let mut out = base.to_path_buf();
    let mut any = false;
    for seg in rel.split('/') {
        match seg {
            "." => {}
            ".." => return Err(PathError::ParentDir.into()),
            "" => return Err(PathError::InvalidChar.into()),
            s => {
                out.push(s);
                any = true;
            }
        }
    }
    if !any {
        return Err(PathError::Empty.into());
    }
    Ok(out)
}

/// Checks that `s` can be used as exactly one file or folder name, or one URL path segment:
/// not empty, not `.` or `..`, no `/`, `\`, NUL, `:` (the classpath separator), no line
/// breaks, and no leading `-` (it could pass for an option). Returns `s`.
pub fn safe_segment(s: &str) -> Result<&str> {
    if s.is_empty() {
        return Err(PathError::Empty.into());
    }
    if s == "." || s == ".." {
        return Err(PathError::ParentDir.into());
    }
    if s.starts_with('-') || s.contains(['/', '\\', '\0', ':', '\n', '\r']) {
        return Err(PathError::InvalidChar.into());
    }
    Ok(s)
}

/// The launcher's data directory tree.
#[derive(Debug, Clone)]
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `$PGL_HOME`, else `$XDG_DATA_HOME/<data dir>`, else `$HOME/.local/share/<data dir>`; on Windows `%PGL_HOME%`,
    /// else `%LOCALAPPDATA%\\<data dir>` (local, not roaming: game files and per-device accounts). The data dir is this
    /// build's identity's ([`crate::identity`]: `playergency-launcher` / `Playergency Launcher`, the test build's
    /// `playergency-launcher-test` / `Playergency Launcher Test`). A test build that still runs as the old place's own
    /// test install (an old updater swapped it in there) keeps that place until it moves itself
    /// ([`crate::testsplit::legacy_root`], on Windows [`crate::testsplit::windows_legacy_data`]).
    pub fn from_env() -> Result<Self> {
        let get = |k: &str| std::env::var(k).ok();
        let id = crate::identity::current();
        if let Ok(exe) = std::env::current_exe() {
            let legacy = if cfg!(windows) {
                crate::testsplit::windows_legacy_data(id, &get, &exe)
            } else {
                crate::testsplit::legacy_root(id, &get, &exe)
            };
            if let Some(legacy) = legacy {
                return Ok(Self::new(legacy));
            }
        }
        Self::from_vars_as(id, get)
    }

    /// The production identity's [`Layout::from_vars_as`].
    pub fn from_vars(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        Self::from_vars_as(crate::identity::STABLE, get)
    }

    /// Same as `from_env` with an injectable identity and variable lookup (no old-place check).
    pub fn from_vars_as(
        id: crate::identity::Identity,
        get: impl Fn(&str) -> Option<String>,
    ) -> Result<Self> {
        // XDG: a relative path in these variables is invalid and must be ignored.
        let absolute = |k: &str| get(k).filter(|v| Path::new(v).is_absolute());
        if let Some(home) = absolute("PGL_HOME") {
            return Ok(Self::new(home));
        }
        if cfg!(windows) {
            return absolute("LOCALAPPDATA")
                .map(|d| Self::new(PathBuf::from(d).join(id.windows_dir)))
                .ok_or_else(|| {
                    Error::Config(
                        "cannot locate data directory: set PGL_HOME or LOCALAPPDATA".into(),
                    )
                });
        }
        crate::testsplit::linux_root(id, &get)
            .map(Self::new)
            .ok_or_else(|| {
                Error::Config(
                    "cannot locate data directory: set PGL_HOME or an absolute HOME".into(),
                )
            })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn libraries(&self) -> PathBuf {
        self.root.join("libraries")
    }
    pub fn assets(&self) -> PathBuf {
        self.root.join("assets")
    }
    pub fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }
    pub fn runtimes(&self) -> PathBuf {
        self.root.join("runtimes")
    }
    pub fn instances(&self) -> PathBuf {
        self.root.join("instances")
    }
    /// One instance folder; `name` must be a single safe path segment.
    pub fn instance(&self, name: &str) -> Result<PathBuf> {
        safe_join(&self.instances(), safe_segment(name)?)
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.toml")
    }
    /// The installed copy of the launcher, which Steam shortcuts point at.
    pub fn bin_path(&self) -> PathBuf {
        // Windows: a program needs its `.exe` there (Steam's shortcut runs this copy).
        let name = if cfg!(windows) {
            "playergency-launcher.exe"
        } else {
            "playergency-launcher"
        };
        self.root.join("bin").join(name)
    }

    /// Takes the data folder's lock (`<root>/.lock`, an advisory `flock`), creating the root
    /// (0700) when it is missing. Held by another process (or another open in this one) →
    /// [`Error::Locked`]. The lock is released when the returned [`RootLock`] is dropped; the
    /// descriptor is close-on-exec, so a started game never inherits it.
    pub fn lock(&self) -> Result<RootLock> {
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| Error::Io { path, source }
        };
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.root)
            .map_err(io(&self.root))?;
        let path = self.root.join(".lock");
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)
            .map_err(io(&path))?;
        match file.try_lock() {
            Ok(()) => Ok(RootLock { file, path }),
            Err(fs::TryLockError::WouldBlock) => Err(Error::Locked(path)),
            Err(fs::TryLockError::Error(e)) => Err(io(&path)(e)),
        }
    }
}

/// The held data-folder lock; dropping it unlocks.
#[derive(Debug)]
pub struct RootLock {
    file: fs::File,
    path: PathBuf,
}

impl RootLock {
    /// The lock file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for RootLock {
    fn drop(&mut self) {
        // Closing the file releases the lock too; unlocking first makes it explicit.
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| m.get(k).cloned()
    }

    #[test]
    fn safe_join_accepts_nested() {
        assert_eq!(
            safe_join(Path::new("/b"), "a/c.jar").unwrap(),
            PathBuf::from("/b/a/c.jar")
        );
        assert_eq!(
            safe_join(Path::new("/b"), "./a/./c").unwrap(),
            PathBuf::from("/b/a/c")
        );
    }

    #[test]
    fn safe_join_rejects() {
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "a\\b",
            "a\0b",
            ".",
            "a//b",
        ] {
            assert!(safe_join(Path::new("/b"), bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn safe_segment_accepts_one_plain_name() {
        for ok in [
            "26.3",
            "java-runtime-epsilon",
            "0.20.1+build.1",
            "a_b",
            "x.json",
        ] {
            assert_eq!(safe_segment(ok).unwrap(), ok);
        }
        for bad in [
            "", ".", "..", "a/b", "a\\b", "a\0b", "a:b", "a\nb", "a\rb", "-a", "-",
        ] {
            assert!(safe_segment(bad).is_err(), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn layout_prefers_pgl_home() {
        let l = Layout::from_vars(vars(&[
            ("PGL_HOME", "/tmp/x"),
            ("XDG_DATA_HOME", "/xdg"),
            ("HOME", "/h"),
        ]))
        .unwrap();
        assert_eq!(l.root(), Path::new("/tmp/x"));
        assert_eq!(
            l.instance("a").unwrap(),
            PathBuf::from("/tmp/x/instances/a")
        );
        assert!(l.instance("a/b").is_err());
        assert!(l.instance("..").is_err());
        assert_eq!(l.config_file(), PathBuf::from("/tmp/x/config.toml"));
    }

    #[cfg(unix)]
    #[test]
    fn layout_falls_back() {
        let l = Layout::from_vars(vars(&[("XDG_DATA_HOME", "/xdg"), ("HOME", "/h")])).unwrap();
        assert_eq!(l.root(), Path::new("/xdg/playergency-launcher"));
        let l = Layout::from_vars(vars(&[("HOME", "/h")])).unwrap();
        assert_eq!(l.root(), Path::new("/h/.local/share/playergency-launcher"));
        assert!(matches!(
            Layout::from_vars(vars(&[])),
            Err(Error::Config(_))
        ));
    }

    /// Windows: `%PGL_HOME%` when absolute, else `%LOCALAPPDATA%\Playergency Launcher`; XDG and HOME
    /// are never read there.
    #[cfg(windows)]
    #[test]
    fn layout_on_windows_prefers_pgl_home_then_local_app_data() {
        let l =
            Layout::from_vars(vars(&[("PGL_HOME", r"C:\x"), ("LOCALAPPDATA", r"C:\L")])).unwrap();
        assert_eq!(l.root(), Path::new(r"C:\x"));
        let l = Layout::from_vars(vars(&[("PGL_HOME", "rel"), ("LOCALAPPDATA", r"C:\L")])).unwrap();
        assert_eq!(l.root(), Path::new(r"C:\L\Playergency Launcher"));
        assert!(l.instance("a/b").is_err());
        assert!(matches!(
            Layout::from_vars(vars(&[("XDG_DATA_HOME", r"C:\xdg"), ("HOME", r"C:\h")])),
            Err(Error::Config(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn the_test_build_has_its_own_folder() {
        let t = crate::identity::TEST;
        let l =
            Layout::from_vars_as(t, vars(&[("XDG_DATA_HOME", "/xdg"), ("HOME", "/h")])).unwrap();
        assert_eq!(l.root(), Path::new("/xdg/playergency-launcher-test"));
        let l = Layout::from_vars_as(t, vars(&[("HOME", "/h")])).unwrap();
        assert_eq!(
            l.root(),
            Path::new("/h/.local/share/playergency-launcher-test")
        );
        // An explicit PGL_HOME is the folder for both.
        let l = Layout::from_vars_as(t, vars(&[("PGL_HOME", "/p"), ("HOME", "/h")])).unwrap();
        assert_eq!(l.root(), Path::new("/p"));
    }

    #[cfg(unix)]
    #[test]
    fn layout_ignores_relative_dirs() {
        let l = Layout::from_vars(vars(&[
            ("PGL_HOME", "rel/dir"),
            ("XDG_DATA_HOME", "/xdg"),
            ("HOME", "/h"),
        ]))
        .unwrap();
        assert_eq!(l.root(), Path::new("/xdg/playergency-launcher"));
        let l = Layout::from_vars(vars(&[
            ("PGL_HOME", "rel"),
            ("XDG_DATA_HOME", "also/rel"),
            ("HOME", "/h"),
        ]))
        .unwrap();
        assert_eq!(l.root(), Path::new("/h/.local/share/playergency-launcher"));
        assert!(matches!(
            Layout::from_vars(vars(&[("HOME", "relative")])),
            Err(Error::Config(_))
        ));
    }

    #[test]
    fn bin_path_under_root() {
        let l = Layout::new("/r");
        #[cfg(unix)]
        assert_eq!(l.bin_path(), PathBuf::from("/r/bin/playergency-launcher"));
        #[cfg(windows)]
        assert_eq!(
            l.bin_path(),
            PathBuf::from("/r/bin/playergency-launcher.exe")
        );
    }

    #[test]
    fn second_lock_is_refused_until_dropped() {
        use crate::error::ErrorKind;
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("data");
        let l = Layout::new(&root);
        let first = l.lock().unwrap();
        crate::testing::assert_mode(&root, 0o700);
        crate::testing::assert_mode(&root.join(".lock"), 0o600);
        let err = l.lock().unwrap_err();
        assert!(
            matches!(&err, Error::Locked(p) if p == &root.join(".lock")),
            "{err}"
        );
        assert_eq!(err.kind(), ErrorKind::Busy);
        drop(first);
        let _third = l.lock().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn lock_refuses_a_symlinked_lock_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("target"), "").unwrap();
        std::os::unix::fs::symlink(d.path().join("target"), d.path().join(".lock")).unwrap();
        let err = Layout::new(d.path()).lock().unwrap_err();
        assert!(matches!(err, Error::Io { .. }), "{err}");
    }
}
