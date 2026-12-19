//! Account storage: always a 0600 file (no system keyring, so desktop and gaming mode agree).

use crate::error::{Error, Result};
use crate::layout::Layout;
use crate::os::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use crate::os::libc;
use crate::secret::Secret;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The signed-in account as kept between runs. The refresh token is replaced after every refresh.
#[derive(Clone)]
pub struct StoredAccount {
    pub name: String,
    pub uuid: String,
    pub refresh: Secret,
}

impl fmt::Debug for StoredAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredAccount")
            .field("name", &self.name)
            .field("uuid", &self.uuid)
            .field("refresh", &"***")
            .finish()
    }
}

pub trait TokenStore: Send + Sync {
    fn load(&self) -> Result<Option<StoredAccount>>;
    fn save(&self, a: &StoredAccount) -> Result<()>;
    fn clear(&self) -> Result<()>;
}

/// On-disk form; `Secret` itself has no `Serialize`.
#[derive(Serialize, Deserialize)]
struct Disk {
    name: String,
    uuid: String,
    refresh: String,
}

#[derive(Debug)]
pub struct FileStore {
    path: PathBuf,
}

fn io(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl FileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn parent(&self) -> &Path {
        match self.path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        }
    }

    fn refuse_symlinked_parent(&self) -> Result<Option<fs::Metadata>> {
        let parent = self.parent();
        match fs::symlink_metadata(parent) {
            Ok(m) if m.file_type().is_symlink() => Err(Error::Config(format!(
                "{} is a symbolic link; the account folder must be a real directory",
                parent.display()
            ))),
            Ok(m) => Ok(Some(m)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io(parent, e)),
        }
    }

    /// Opens the parent without following a symlink, creating it (0700) when missing and
    /// tightening it only when it is looser than 0700. Returns the handle for the final fsync.
    fn prepare_parent(&self) -> Result<File> {
        let parent = self.parent();
        if self.refuse_symlinked_parent()?.is_none() {
            fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
        }
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_CLOEXEC)
            .open(parent)
            .map_err(|e| match e.raw_os_error() {
                Some(libc::ELOOP | libc::ENOTDIR) => Error::Config(format!(
                    "{} is not a real directory; the account folder must not be a symbolic link",
                    parent.display()
                )),
                _ => io(parent, e),
            })?;
        #[cfg(unix)]
        let mode = dir.metadata().map_err(|e| io(parent, e))?.mode();
        #[cfg(unix)]
        if mode & 0o077 != 0 {
            dir.set_permissions(fs::Permissions::from_mode(0o700))
                .map_err(|e| io(parent, e))?;
        }
        Ok(dir)
    }

    fn write_temp(&self, tmp: &Path, bytes: &[u8]) -> Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_CLOEXEC)
            .open(tmp)
            .map_err(|e| io(tmp, e))?;
        f.write_all(bytes).map_err(|e| io(tmp, e))?;
        f.sync_all().map_err(|e| io(tmp, e))
    }
}

/// The name prefix of a save's temp file (`.account.tmp.<pid>.<n>`): a crash between its
/// write and the rename leaves one behind, with a token in it ([`remove_temp_files`]).
pub(crate) const TEMP_PREFIX: &str = ".account.tmp.";

/// Deletes the temp files a crashed save left in `dir` (they hold tokens). Only while every
/// writer into `dir` is held off (the accounts lock): a save under way has one too.
pub(crate) fn remove_temp_files(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let is_temp = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(TEMP_PREFIX));
        // `remove_file` never follows a symlink: a planted link loses only itself.
        if is_temp && fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    if removed > 0 {
        let _ = sync_folder(dir);
    }
    removed
}

/// fsync of a folder, so a rename or a removal in it is on the disk.
pub(crate) fn sync_folder(dir: &Path) -> Result<()> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(dir)
        .map_err(|e| io(dir, e))?;
    crate::os::sync_dir_handle(&f).map_err(|e| io(dir, e))
}

/// Windows: every file of this user reads as owner 0 (`crate::os`); the profile folder's ACL keeps others out.
#[cfg(windows)]
fn current_uid() -> Result<u32> {
    Ok(crate::os::current_uid())
}

/// The uid this process runs as, read safely: `/proc/self` is owned by it.
#[cfg(unix)]
fn current_uid() -> Result<u32> {
    fs::metadata("/proc/self")
        .map(|m| m.uid())
        .map_err(|e| io(Path::new("/proc/self"), e))
}

impl FileStore {
    /// The file's bytes after every refusal of [`TokenStore::load`] (a symlink, not a regular
    /// file, readable by others, another owner); `None` when it is not there.
    pub(crate) fn load_bytes(&self) -> Result<Option<Vec<u8>>> {
        if self.refuse_symlinked_parent()?.is_none() {
            return Ok(None);
        }
        let refused = || {
            Error::Account(format!(
                "{} is a symbolic link or not a regular file; remove it and sign in again",
                self.path.display()
            ))
        };
        // One open, no symlink following; every check and the read use this same handle.
        let mut f = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&self.path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Err(refused()),
            Err(e) => return Err(io(&self.path, e)),
        };
        let meta = f.metadata().map_err(|e| io(&self.path, e))?;
        if !meta.file_type().is_file() {
            return Err(refused());
        }
        if meta.mode() & 0o077 != 0 {
            return Err(Error::Account(format!(
                "{} is readable by other users (mode {:o}); run chmod 600 on it or remove it and sign in again",
                self.path.display(),
                meta.mode() & 0o777
            )));
        }
        if meta.uid() != current_uid()? {
            return Err(Error::Account(format!(
                "{} belongs to another user; remove it and sign in again",
                self.path.display()
            )));
        }
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).map_err(|e| io(&self.path, e))?;
        Ok(Some(bytes))
    }

    /// Writes `bytes` the way [`TokenStore::save`] does: a 0600 temp file in the 0700 folder,
    /// synced, renamed over the file, the folder synced.
    pub(crate) fn save_bytes(&self, bytes: &[u8]) -> Result<()> {
        let parent = self.parent();
        let dir = self.prepare_parent()?;
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!("{TEMP_PREFIX}{}.{n}", std::process::id()));
        let result = self
            .write_temp(&tmp, bytes)
            .and_then(|()| fs::rename(&tmp, &self.path).map_err(|e| io(&self.path, e)));
        if let Err(e) = result {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        crate::os::sync_dir_handle(&dir).map_err(|e| io(parent, e))
    }

    /// Makes the folder the way a save does (0700, a symlink refused).
    pub(crate) fn prepare_folder(&self) -> Result<File> {
        self.prepare_parent()
    }

    /// The file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl TokenStore for FileStore {
    fn load(&self) -> Result<Option<StoredAccount>> {
        let Some(bytes) = self.load_bytes()? else {
            return Ok(None);
        };
        // The parse error is dropped on purpose: serde can quote the offending value.
        let d: Disk = serde_json::from_slice(&bytes).map_err(|e| {
            Error::Account(format!(
                "{} is not a valid account file (line {}, column {}); remove it and sign in again",
                self.path.display(),
                e.line(),
                e.column()
            ))
        })?;
        Ok(Some(StoredAccount {
            name: d.name,
            uuid: d.uuid,
            refresh: Secret::new(d.refresh),
        }))
    }

    fn save(&self, a: &StoredAccount) -> Result<()> {
        let bytes = serde_json::to_vec(&Disk {
            name: a.name.clone(),
            uuid: a.uuid.clone(),
            refresh: a.refresh.expose().to_owned(),
        })
        .map_err(|_| Error::Config("cannot serialise the account".into()))?;
        self.save_bytes(&bytes)
    }

    /// Removes the file, then syncs the folder (as a save does), so the removal survives a
    /// power cut.
    fn clear(&self) -> Result<()> {
        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(io(&self.path, e)),
        }
        sync_folder(self.parent())
    }
}

/// A store that never touches the disk („Zaloguj się jednorazowo”): the account lives in this
/// value only, so its token is gone when the value is dropped (at the latest, at exit).
#[derive(Default)]
pub struct MemoryStore {
    account: std::sync::Mutex<Option<StoredAccount>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MemoryStore(***)")
    }
}

impl TokenStore for MemoryStore {
    fn load(&self) -> Result<Option<StoredAccount>> {
        Ok(self
            .account
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone())
    }
    fn save(&self, a: &StoredAccount) -> Result<()> {
        *self.account.lock().unwrap_or_else(|p| p.into_inner()) = Some(a.clone());
        Ok(())
    }
    fn clear(&self) -> Result<()> {
        *self.account.lock().unwrap_or_else(|p| p.into_inner()) = None;
        Ok(())
    }
}

/// The device's primary account (`accounts/`, [`crate::accounts`]), bound when called: a
/// later change of the primary does not move this handle to another account. Without a stored
/// account the handle loads nothing and a save adds a new account (primary when it is the
/// first).
pub fn open_store(layout: &Layout) -> Box<dyn TokenStore> {
    let accounts = crate::accounts::Accounts::new(layout);
    match accounts.primary_uuid() {
        Some(uuid) => match accounts.store(&uuid) {
            Ok(s) => Box::new(s),
            Err(_) => Box::new(accounts.new_account()),
        },
        None => Box::new(accounts.new_account()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::fs::{PermissionsExt, symlink};

    fn acct(refresh: &str) -> StoredAccount {
        StoredAccount {
            name: "Steve".into(),
            uuid: "uuid-1".into(),
            refresh: Secret::new(refresh),
        }
    }

    #[test]
    fn file_store_roundtrip_and_mode_0600() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("data");
        let path = dir.join("account.json");
        let s = FileStore::new(&path);
        assert!(s.load().unwrap().is_none());
        s.save(&acct("r1")).unwrap();
        let got = s.load().unwrap().unwrap();
        assert_eq!(
            (got.name.as_str(), got.uuid.as_str(), got.refresh.expose()),
            ("Steve", "uuid-1", "r1")
        );
        crate::testing::assert_mode(&path, 0o600);
        crate::testing::assert_mode(&dir, 0o700);
    }

    #[test]
    fn file_store_clear_removes() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("account.json");
        let s = FileStore::new(&path);
        s.save(&acct("r")).unwrap();
        s.clear().unwrap();
        assert!(!path.exists());
        s.clear().unwrap();
        assert!(s.load().unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn load_refuses_world_readable_file() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("account.json");
        let s = FileStore::new(&path);
        s.save(&acct("r")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(s.load(), Err(crate::Error::Account(_))));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(matches!(s.load(), Err(crate::Error::Account(_))));
    }

    #[test]
    fn load_refuses_symlink() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real.json");
        let path = d.path().join("account.json");
        FileStore::new(&real).save(&acct("r")).unwrap();
        symlink(&real, &path).unwrap();
        assert!(matches!(
            FileStore::new(&path).load(),
            Err(crate::Error::Account(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn unusable_file_asks_to_sign_in_without_chmod_or_token() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("account.json");
        let s = FileStore::new(&path);
        s.save(&acct("tok-supersecret")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let e = s.load().unwrap_err();
        assert_eq!(e.kind(), crate::ErrorKind::SignInAgain);
        assert!(!e.to_string().contains("chmod"), "{e}");
        // The detail stays available for logs, without the token.
        assert!(format!("{e:?}").contains("chmod"));
        assert!(!format!("{e} {e:?}").contains("supersecret"));
        std::fs::write(&path, "{").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(s.load().unwrap_err().kind(), crate::ErrorKind::SignInAgain);
    }

    #[test]
    fn stored_debug_has_no_token() {
        let text = format!("{:?}", acct("supersecret"));
        assert!(!text.contains("supersecret"));
        assert!(text.contains("***"));
    }

    #[test]
    fn save_replaces_atomically() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("account.json");
        let s = FileStore::new(&path);
        s.save(&acct("first")).unwrap();
        s.save(&acct("second")).unwrap();
        assert_eq!(s.load().unwrap().unwrap().refresh.expose(), "second");
        let names: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("account.json")]);
    }

    #[test]
    fn load_refuses_dangling_symlink_and_swapped_file() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("account.json");
        let s = FileStore::new(&path);
        s.save(&acct("r")).unwrap();
        // Swap the real file for a symlink to a file with loose permissions.
        let other = d.path().join("other");
        std::fs::write(&other, r#"{"name":"x","uuid":"y","refresh":"z"}"#).unwrap();
        std::fs::remove_file(&path).unwrap();
        symlink(&other, &path).unwrap();
        assert!(matches!(s.load(), Err(crate::Error::Account(_))));
        std::fs::remove_file(&path).unwrap();
        symlink(d.path().join("nowhere"), &path).unwrap();
        assert!(matches!(s.load(), Err(crate::Error::Account(_))));
    }

    #[cfg(unix)]
    #[test]
    fn load_checks_mode_on_the_opened_file() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("account.json");
        let s = FileStore::new(&path);
        s.save(&acct("r")).unwrap();
        for m in [0o604, 0o660, 0o640] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(m)).unwrap();
            assert!(matches!(s.load(), Err(crate::Error::Account(_))), "{m:o}");
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(s.load().unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn malformed_file_error_has_no_token() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("account.json");
        std::fs::write(&path, r#""supersecret""#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let e = FileStore::new(&path).load().unwrap_err();
        assert!(matches!(e, crate::Error::Account(_)));
        assert!(!e.to_string().contains("supersecret"));
        assert!(!format!("{e:?}").contains("supersecret"));
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_parent_is_refused_and_target_untouched() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = d.path().join("link");
        symlink(&target, &link).unwrap();
        let s = FileStore::new(link.join("account.json"));
        assert!(matches!(s.save(&acct("r")), Err(crate::Error::Config(_))));
        assert!(matches!(s.load(), Err(crate::Error::Config(_))));
        crate::testing::assert_mode(&target, 0o755);
        assert!(!target.join("account.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn save_leaves_a_tighter_parent_alone() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("data");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        // Owner-only and read-only: not looser than 0700, so left as is (save then fails to write).
        let _ = FileStore::new(dir.join("account.json")).save(&acct("r"));
        crate::testing::assert_mode(&dir, 0o500);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}
