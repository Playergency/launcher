//! Several Microsoft accounts on one device (split screen S6.3, design.md "Multiple accounts").
//!
//! `accounts/<mc-uuid>.json` holds one account each, written by [`FileStore`] (0600 in a 0700
//! folder, atomic, symlink and mode refusals), so up to four refresh tokens rotating at a split
//! session's start never share a file. `accounts/index.json` holds no secret: the order, the
//! device's primary account and the last account per pad hint. The folder is the truth and the
//! index only a hint: every read adopts files the index does not name and drops names with no
//! file; a broken index is rebuilt. A primary whose file is gone falls to the first account.
//! Two exceptions: an account whose saved sign-in Microsoft refused has no file and is kept by
//! a token-less record in the index („Zaloguj ponownie”, its place and primary unchanged), and
//! an account with a removal marker (`<uuid>.removed`) is never listed while its removal ends.
//!
//! Every refresh and every change runs under [`Accounts::lock`] (`accounts/.lock`, an advisory
//! `flock`): one at a time in this process and against a second launcher process. The lock
//! covers load → refresh → save, so a second process never refreshes with a token the first has
//! just rotated out (that would be refused and clear a live account).

use crate::error::{Error, Result};
use crate::layout::Layout;
use crate::os::fs::OpenOptionsExt;
use crate::os::libc;
use crate::tokens::{FileStore, StoredAccount, TokenStore};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The folder under the data root.
pub const DIR: &str = "accounts";
/// The account file of the launcher before S6.3 (`<root>/account.json`), migrated once.
pub const LEGACY: &str = "account.json";
const INDEX: &str = "index.json";
const LOCK: &str = ".lock";
/// `accounts/<uuid>.removed`: a removal asked for and not finished ([`Accounts::mark_removed`]).
const REMOVED: &str = ".removed";
/// How long [`Accounts::lock`] waits for another holder (a refresh is a few requests).
const LOCK_WAIT: Duration = Duration::from_secs(90);

/// A stored account as a list shows it: never the token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountEntry {
    pub name: String,
    pub uuid: String,
    /// The device's primary account: single play uses it, split's slot 1 preselects it.
    pub primary: bool,
    /// Microsoft refused its saved sign-in: the token is gone, the card stays („Zaloguj
    /// ponownie”) until the account signs in again or is removed.
    pub needs_sign_in: bool,
}

/// What [`Accounts::list`] found: the usable accounts (the primary first, then the stored
/// order) and, for the log, why other files were skipped (never a token).
#[derive(Debug, Default)]
pub struct Listing {
    pub accounts: Vec<AccountEntry>,
    pub problems: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    order: Vec<String>,
    #[serde(default)]
    primary: Option<String>,
    /// Pad hint (evdev `uniq`, else `phys`) → the account last chosen with it (preselection only).
    #[serde(default)]
    pads: BTreeMap<String, String>,
    /// Accounts whose saved sign-in Microsoft refused (uuid → name, no token): still listed,
    /// in their place and primary as before, marked to sign in again.
    #[serde(default)]
    signed_out: BTreeMap<String, String>,
}

/// A uuid as it may become a file name: ASCII letters, digits and '-', 1–64 long, never the
/// index's own name. Minecraft's are 32 hex digits; the rule is looser for test fixtures but
/// never lets a '/', '.' or anything else reach a path.
pub fn valid_uuid(uuid: &str) -> bool {
    (1..=64).contains(&uuid.len())
        && uuid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && uuid != "index"
}

fn bad_uuid() -> Error {
    Error::Account("the account's id cannot be used as a file name".into())
}

/// The held accounts lock; dropping it unlocks. Changes take it as proof.
#[derive(Debug)]
pub struct AccountsLock {
    file: fs::File,
}

impl Drop for AccountsLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// How [`Accounts::migrate`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Migrated {
    /// No `account.json`: nothing to do.
    Nothing,
    /// `account.json` is now `accounts/<uuid>.json` (primary) and the old file is gone.
    Moved(String),
    /// `account.json` could not be used (loose mode, not a regular file, another owner, broken,
    /// an id that is no file name): it was deleted unused, nothing was moved.
    Discarded,
}

/// The accounts of one data folder.
#[derive(Debug, Clone)]
pub struct Accounts {
    root: PathBuf,
    dir: PathBuf,
}

impl Accounts {
    pub fn new(layout: &Layout) -> Self {
        Self::at(layout.root())
    }

    /// The accounts of the data root `root`.
    pub fn at(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            dir: root.join(DIR),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, uuid: &str) -> Result<FileStore> {
        if !valid_uuid(uuid) {
            return Err(bad_uuid());
        }
        Ok(FileStore::new(self.dir.join(format!("{uuid}.json"))))
    }

    /// The launcher's single `account.json` before S6.3.
    fn legacy(&self) -> FileStore {
        FileStore::new(self.root.join(LEGACY))
    }

    /// Deletes `account.json` (a logout of the CLI, the last account removed): a token must
    /// never outlive the account's removal in an old file that only migration reads.
    pub fn forget_legacy(&self, _held: &AccountsLock) -> Result<()> {
        self.legacy().clear()
    }

    fn index_file(&self) -> FileStore {
        FileStore::new(self.dir.join(INDEX))
    }

    /// The index as stored; missing, refused or broken reads as empty (it holds hints only).
    fn read_index(&self) -> Index {
        match self.index_file().load_bytes() {
            Ok(Some(bytes)) => serde_json::from_slice(&bytes).unwrap_or_default(),
            _ => Index::default(),
        }
    }

    fn write_index(&self, index: &Index) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(index)
            .map_err(|_| Error::Config("cannot serialise the account index".into()))?;
        self.index_file().save_bytes(&bytes)
    }

    /// The uuids of the files in the folder (unchecked contents), sorted.
    fn file_uuids(&self) -> Result<Vec<String>> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(Error::Io {
                    path: self.dir.clone(),
                    source: e,
                });
            }
        };
        let mut uuids: Vec<String> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let uuid = name.strip_suffix(".json")?;
                valid_uuid(uuid).then(|| uuid.to_string())
            })
            .collect();
        uuids.sort();
        Ok(uuids)
    }

    /// The index reconciled with the folder: names without a file dropped, files the index does
    /// not name appended, a primary without a file replaced by the first account.
    fn reconciled(&self, usable: &[String]) -> Index {
        let mut index = self.read_index();
        index.order.retain(|u| usable.contains(u));
        index.order.dedup();
        for u in usable {
            if !index.order.contains(u) {
                index.order.push(u.clone());
            }
        }
        if !index.primary.as_ref().is_some_and(|p| usable.contains(p)) {
            index.primary = index.order.first().cloned();
        }
        index.pads.retain(|_, u| usable.contains(u));
        index.signed_out.retain(|u, _| usable.contains(u));
        index
    }

    fn marker(&self, uuid: &str) -> PathBuf {
        self.dir.join(format!("{uuid}{REMOVED}"))
    }

    /// The uuids whose removal was asked for and not finished.
    fn marked(&self) -> BTreeSet<String> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return BTreeSet::new();
        };
        entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let uuid = name.strip_suffix(REMOVED)?;
                valid_uuid(uuid).then(|| uuid.to_string())
            })
            .collect()
    }

    /// The first half of „Usuń z tego urządzenia”, made at once without the lock (a refresh
    /// may hold it): a marker `accounts/<uuid>.removed` (empty, 0600, synced). From now on the
    /// account is not listed, and [`Self::finish_removals`] (at the next start, or the CLI)
    /// deletes it if this process ends before [`Self::remove`] does.
    pub fn mark_removed(&self, uuid: &str) -> Result<()> {
        if !valid_uuid(uuid) {
            return Err(bad_uuid());
        }
        let dir = self.index_file().prepare_folder()?;
        let path = self.marker(uuid);
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)
            .and_then(|f| f.sync_all())
            .map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?;
        crate::os::sync_dir_handle(&dir).map_err(|source| Error::Io {
            path: self.dir.clone(),
            source,
        })
    }

    /// Takes a removal back (it failed, the account stays): the marker goes.
    pub fn unmark_removed(&self, uuid: &str) -> Result<()> {
        if !valid_uuid(uuid) {
            return Err(bad_uuid());
        }
        match fs::remove_file(self.marker(uuid)) {
            Ok(()) => crate::tokens::sync_folder(&self.dir),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(source) => Err(Error::Io {
                path: self.marker(uuid),
                source,
            }),
        }
    }

    /// Finishes every removal a marker names (one this process or an earlier one did not
    /// finish). Gives the uuids removed.
    pub fn finish_removals(&self, held: &AccountsLock) -> Result<Vec<String>> {
        let marked: Vec<String> = self.marked().into_iter().collect();
        for uuid in &marked {
            self.remove(held, uuid)?;
        }
        Ok(marked)
    }

    /// Every usable stored account, the primary first, then the stored order, and the ones
    /// Microsoft refused (`needs_sign_in`). A file that cannot be used (refused, broken, its uuid
    /// not its name) is skipped and named in `problems`; Play then asks that account to sign in
    /// again. An account marked for removal is left out.
    pub fn list(&self) -> Result<Listing> {
        let mut listing = Listing::default();
        let mut found: BTreeMap<String, String> = BTreeMap::new();
        let marked = self.marked();
        for uuid in self.file_uuids()? {
            if marked.contains(&uuid) {
                continue;
            }
            match self.file(&uuid)?.load() {
                Ok(Some(a)) if a.uuid == uuid => {
                    found.insert(uuid, a.name);
                }
                Ok(Some(_)) => listing
                    .problems
                    .push(format!("accounts/{uuid}.json names another account")),
                Ok(None) => {}
                Err(e) => listing.problems.push(e.to_string()),
            }
        }
        // Signed out by Microsoft: no file, still listed (a file of the same uuid wins).
        let signed_out: BTreeMap<String, String> = self
            .read_index()
            .signed_out
            .into_iter()
            .filter(|(u, _)| valid_uuid(u) && !found.contains_key(u) && !marked.contains(u))
            .collect();
        let mut usable: Vec<String> = found.keys().cloned().collect();
        usable.extend(signed_out.keys().cloned());
        let index = self.reconciled(&usable);
        let primary = index.primary.clone();
        let mut order = index.order;
        if let Some(p) = &primary {
            order.retain(|u| u != p);
            order.insert(0, p.clone());
        }
        listing.accounts = order
            .into_iter()
            .filter_map(|uuid| {
                let (name, needs_sign_in) = match found.get(&uuid) {
                    Some(name) => (name.clone(), false),
                    None => (signed_out.get(&uuid)?.clone(), true),
                };
                Some(AccountEntry {
                    primary: primary.as_deref() == Some(uuid.as_str()),
                    name,
                    uuid,
                    needs_sign_in,
                })
            })
            .collect();
        Ok(listing)
    }

    /// The primary account's uuid, when one is usable.
    pub fn primary_uuid(&self) -> Option<String> {
        let listing = self.list().ok()?;
        listing
            .accounts
            .into_iter()
            .find(|a| a.primary)
            .map(|a| a.uuid)
    }

    /// The cached profile of account `uuid` (`None`: the primary) for narrow offline play
    /// ([`CachedProfile`]): only an account whose file is on this device with its saved sign-in in
    /// it. An account Microsoft refused (no file, `signed_out`), one marked for removal, a guest
    /// (never on disk) and a file that names another account have none.
    pub fn cached_profile(&self, uuid: Option<&str>) -> Option<CachedProfile> {
        let uuid = match uuid {
            Some(u) => u.to_string(),
            None => self.primary_uuid()?,
        };
        if !valid_uuid(&uuid) || self.marked().contains(&uuid) {
            return None;
        }
        match self.file(&uuid).ok()?.load() {
            Ok(Some(a)) if a.uuid == uuid && !a.refresh.expose().is_empty() => {
                Some(CachedProfile {
                    name: a.name,
                    uuid: a.uuid,
                })
            }
            _ => None,
        }
    }

    /// The store of the account `uuid`, bound to it: it loads only that account and refuses
    /// to save another (a Minecraft uuid never changes; a different one is a bug, not a rename).
    pub fn store(&self, uuid: &str) -> Result<AccountStore> {
        Ok(AccountStore {
            accounts: self.clone(),
            file: self.file(uuid)?,
            uuid: uuid.to_string(),
        })
    }

    /// A store for a sign-in that is not finished: it loads nothing, and its save (made only
    /// after the account is verified) adds the account the verified uuid names – the primary
    /// when it is the first. Signing in again with a stored account replaces its token.
    pub fn new_account(&self) -> NewAccount {
        NewAccount {
            accounts: self.clone(),
        }
    }

    /// Adds `uuid` to the index (at the end; the primary when there is none). A saved token
    /// ends a „Zaloguj ponownie” mark; its place and the primary choice stay.
    fn register(&self, uuid: &str) -> Result<()> {
        let mut usable = self.usable_uuids();
        if !usable.iter().any(|u| u == uuid) {
            usable.push(uuid.to_string());
        }
        let mut index = self.reconciled(&usable);
        index.signed_out.remove(uuid);
        self.write_index(&index)
    }

    fn usable_uuids(&self) -> Vec<String> {
        self.list()
            .map(|l| l.accounts.into_iter().map(|a| a.uuid).collect())
            .unwrap_or_default()
    }

    /// Takes the accounts lock, waiting (without blocking the runtime) while another refresh,
    /// in this process or another launcher, holds it. Gives [`Error::Locked`] after a long wait.
    pub async fn lock(&self) -> Result<AccountsLock> {
        let deadline = tokio::time::Instant::now() + LOCK_WAIT;
        loop {
            if let Some(lock) = self.try_lock()? {
                return Ok(lock);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(Error::Locked(self.dir.join(LOCK)));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The accounts lock when it is free now.
    pub fn try_lock(&self) -> Result<Option<AccountsLock>> {
        // The folder itself is made (0700, symlink refused) the way an account file's is.
        drop(self.index_file().prepare_folder()?);
        let path = self.dir.join(LOCK);
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)
            .map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?;
        match file.try_lock() {
            Ok(()) => {
                // Every save into the folder holds this lock, so a temp file now is a crashed
                // save's leftover, with a token in it.
                crate::tokens::remove_temp_files(&self.dir);
                Ok(Some(AccountsLock { file }))
            }
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(source)) => Err(Error::Io { path, source }),
        }
    }

    /// Makes `uuid` the device's primary account.
    pub fn set_primary(&self, _held: &AccountsLock, uuid: &str) -> Result<()> {
        let usable = self.usable_uuids();
        if !usable.iter().any(|u| u == uuid) {
            return Err(Error::Account(format!("no stored account {uuid}")));
        }
        let mut index = self.reconciled(&usable);
        index.primary = Some(uuid.to_string());
        self.write_index(&index)
    }

    /// „Usuń z tego urządzenia”: deletes the account's token file only (its worlds, settings
    /// and skin cache stay). The primary passes to the first account left.
    /// With no token file left, `account.json` goes too.
    /// A „Zaloguj ponownie” card goes the same way. A removal marker ([`Self::mark_removed`])
    /// is deleted last, so a crash on the way leaves the account hidden and the work for the
    /// next start.
    pub fn remove(&self, held: &AccountsLock, uuid: &str) -> Result<()> {
        self.file(uuid)?.clear()?;
        let usable: Vec<String> = self
            .usable_uuids()
            .into_iter()
            .filter(|u| u != uuid)
            .collect();
        self.write_index(&self.reconciled(&usable))?;
        if self.file_uuids()?.is_empty() {
            self.forget_legacy(held)?;
        }
        self.unmark_removed(uuid)
    }

    /// Remembers `uuid` as the account last chosen with the pad `hint` (preselection only).
    pub fn remember_pad(&self, _held: &AccountsLock, hint: &str, uuid: &str) -> Result<()> {
        let usable = self.usable_uuids();
        let mut index = self.reconciled(&usable);
        if usable.iter().any(|u| u == uuid) {
            index.pads.insert(hint.to_string(), uuid.to_string());
        }
        self.write_index(&index)
    }

    /// Every pad hint whose account is still stored (the split setup's preselection).
    pub fn pad_hints(&self) -> BTreeMap<String, String> {
        let usable = self.usable_uuids();
        let mut pads = self.reconciled(&usable).pads;
        pads.retain(|_, u| usable.contains(u));
        pads
    }

    /// The account last chosen with the pad `hint`, while it is stored.
    pub fn last_for_pad(&self, hint: &str) -> Option<String> {
        let usable = self.usable_uuids();
        self.reconciled(&usable).pads.get(hint).cloned()
    }

    /// Moves the launcher's single `account.json` (before S6.3) to `accounts/<uuid>.json`,
    /// marked primary. Idempotent, and every crash point leaves a working state:
    ///
    /// 1. no `account.json` → nothing;
    /// 2. the new file is written unless it is already there and readable for the same uuid
    ///    (a crash after this step: the next run finds it and goes on);
    /// 3. the new file is read back and must name the same uuid, else the old file stays;
    /// 4. the index makes it primary (unless another usable primary is already set);
    /// 5. only then is `account.json` removed.
    ///
    /// An `account.json` that cannot be used (refused by the token store's checks, broken, an
    /// id that is no file name) is deleted and never used: its token may have been read by
    /// others, and nothing else would ever remove it. A read error of the disk keeps it.
    pub fn migrate(&self, _held: &AccountsLock) -> Result<Migrated> {
        let legacy = self.legacy();
        let old = match legacy.load() {
            Ok(None) => return Ok(Migrated::Nothing),
            Ok(Some(old)) if valid_uuid(&old.uuid) => old,
            Ok(Some(_)) | Err(Error::Account(_)) => {
                legacy.clear()?;
                return Ok(Migrated::Discarded);
            }
            Err(e) => return Err(e),
        };
        let new = self.file(&old.uuid)?;
        let present = matches!(new.load(), Ok(Some(a)) if a.uuid == old.uuid);
        if !present {
            new.save(&old)?;
        }
        match new.load() {
            Ok(Some(a)) if a.uuid == old.uuid => {}
            _ => {
                return Err(Error::Account(format!(
                    "accounts/{}.json did not read back; account.json kept",
                    old.uuid
                )));
            }
        }
        let mut usable = self.usable_uuids();
        if !usable.contains(&old.uuid) {
            usable.push(old.uuid.clone());
        }
        let stored_primary = self.read_index().primary;
        let mut index = self.reconciled(&usable);
        if !stored_primary.is_some_and(|p| usable.contains(&p)) {
            index.primary = Some(old.uuid.clone());
        }
        self.write_index(&index)?;
        legacy.clear()?;
        Ok(Migrated::Moved(old.uuid))
    }

    /// [`Self::migrate`] under the lock, waiting for it: what a front end calls once at start.
    /// Removals left unfinished by an earlier run ([`Self::mark_removed`]) are finished first.
    pub async fn prepare(&self) -> Result<Migrated> {
        if fs::symlink_metadata(self.root.join(LEGACY)).is_err() && self.marked().is_empty() {
            return Ok(Migrated::Nothing);
        }
        let held = self.lock().await?;
        let finished = self.finish_removals(&held);
        let migrated = self.migrate(&held)?;
        finished?;
        Ok(migrated)
    }
}

/// Proof that an account signed in on this device: its name and uuid as the last verified sign-in
/// saved them. The one way to narrow offline play (only
/// when the sign-in servers cannot be reached; `auth::Session::offline`). Its fields are private
/// and only [`Accounts::cached_profile`] makes one (the offline guard counts its literals), so no
/// launcher code can play offline under a name that never signed in here. (The file itself is the
/// proof: one written by hand would count – an accepted limit, SECURITY-CHECKLIST.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedProfile {
    name: String,
    uuid: String,
}

impl CachedProfile {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn uuid(&self) -> &str {
        &self.uuid
    }
}

/// The token store of one stored account ([`Accounts::store`]).
#[derive(Debug)]
pub struct AccountStore {
    accounts: Accounts,
    file: FileStore,
    uuid: String,
}

impl AccountStore {
    pub fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl TokenStore for AccountStore {
    fn load(&self) -> Result<Option<StoredAccount>> {
        match self.file.load()? {
            Some(a) if a.uuid != self.uuid => Err(Error::Account(format!(
                "accounts/{}.json names another account; remove it and sign in again",
                self.uuid
            ))),
            other => Ok(other),
        }
    }

    fn save(&self, a: &StoredAccount) -> Result<()> {
        if a.uuid != self.uuid {
            return Err(Error::Account(
                "the account's id changed during a refresh; sign in again".into(),
            ));
        }
        self.file.save(a)?;
        self.accounts.register(&self.uuid)
    }

    /// Microsoft refused the saved sign-in: the token file goes, the account stays listed
    /// („Zaloguj ponownie”) in its place, the primary unchanged. The token-less record is in
    /// the index before the file goes, so a crash between the two loses no card.
    /// („Usuń z tego urządzenia” is [`Accounts::remove`].)
    fn clear(&self) -> Result<()> {
        let name = match self.file.load() {
            Ok(Some(a)) if a.uuid == self.uuid => a.name,
            _ => self
                .accounts
                .read_index()
                .signed_out
                .get(&self.uuid)
                .cloned()
                .unwrap_or_else(|| self.uuid.clone()),
        };
        let mut usable = self.accounts.usable_uuids();
        if !usable.contains(&self.uuid) {
            usable.push(self.uuid.clone());
        }
        let mut index = self.accounts.reconciled(&usable);
        index.signed_out.insert(self.uuid.clone(), name);
        self.accounts.write_index(&index)?;
        self.file.clear()
    }
}

/// The token store of a sign-in in progress ([`Accounts::new_account`]).
#[derive(Debug)]
pub struct NewAccount {
    accounts: Accounts,
}

impl TokenStore for NewAccount {
    fn load(&self) -> Result<Option<StoredAccount>> {
        Ok(None)
    }

    /// A fresh sign-in is the player's wish to keep the account: an unfinished removal of
    /// the same account from an earlier run is taken back.
    fn save(&self, a: &StoredAccount) -> Result<()> {
        self.accounts.file(&a.uuid)?.save(a)?;
        self.accounts.register(&a.uuid)?;
        self.accounts.unmark_removed(&a.uuid)
    }

    fn clear(&self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Secret;
    use crate::os::fs::{PermissionsExt, symlink};

    fn acct(name: &str, uuid: &str, refresh: &str) -> StoredAccount {
        StoredAccount {
            name: name.into(),
            uuid: uuid.into(),
            refresh: Secret::new(refresh),
        }
    }
    fn names(a: &Accounts) -> Vec<(String, bool)> {
        a.list()
            .unwrap()
            .accounts
            .into_iter()
            .map(|e| (e.name, e.primary))
            .collect()
    }
    fn held(a: &Accounts) -> AccountsLock {
        a.try_lock().unwrap().unwrap()
    }

    #[test]
    fn uuids_that_could_escape_are_refused() {
        for bad in [
            "",
            "../x",
            "a/b",
            ".hidden",
            "a.b",
            "index",
            "ü",
            &"a".repeat(65),
        ] {
            assert!(!valid_uuid(bad), "{bad}");
        }
        for good in ["069a79f444e94726a5befca90e38aaf5", "uuid-1", "Abc-9"] {
            assert!(valid_uuid(good), "{good}");
        }
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        assert!(a.store("../account").is_err());
        assert!(a.new_account().save(&acct("x", "../../evil", "t")).is_err());
        assert!(!d.path().join("evil.json").exists());
    }

    #[test]
    fn one_file_per_account_0600_in_a_0700_folder_and_an_index_without_tokens() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account()
            .save(&acct("Steve", "u1", "tok-one"))
            .unwrap();
        a.new_account()
            .save(&acct("Alex", "u2", "tok-two"))
            .unwrap();
        crate::testing::assert_mode(a.dir(), 0o700);
        crate::testing::assert_mode(&a.dir().join("u1.json"), 0o600);
        crate::testing::assert_mode(&a.dir().join("u2.json"), 0o600);
        crate::testing::assert_mode(&a.dir().join(INDEX), 0o600);
        let index = fs::read_to_string(a.dir().join(INDEX)).unwrap();
        assert!(!index.contains("tok-"), "{index}");
        // The first account is the primary; the second comes after it.
        assert_eq!(names(&a), [("Steve".into(), true), ("Alex".into(), false)]);
        assert_eq!(a.primary_uuid().as_deref(), Some("u1"));
        let refresh = a.store("u2").unwrap().load().unwrap().unwrap().refresh;
        assert_eq!(refresh.expose(), "tok-two");
    }

    /// Narrow offline play's proof: only an account signed in on this device with its saved sign-in
    /// still there; never one Microsoft refused, one being removed, or a uuid with no file.
    #[test]
    fn a_cached_profile_needs_a_saved_sign_in_on_this_device() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        assert_eq!(a.cached_profile(None), None, "nobody signed in");
        a.new_account().save(&acct("Steve", "u1", "t1")).unwrap();
        a.new_account().save(&acct("Alex", "u2", "t2")).unwrap();
        let p = a.cached_profile(None).unwrap();
        assert_eq!((p.name(), p.uuid()), ("Steve", "u1"));
        assert_eq!(a.cached_profile(Some("u2")).unwrap().name(), "Alex");
        assert_eq!(a.cached_profile(Some("u3")), None);
        assert_eq!(a.cached_profile(Some("../u1")), None);
        // Microsoft refused u1's sign-in: listed still („Zaloguj ponownie”), but no offline play.
        a.store("u1").unwrap().clear().unwrap();
        assert!(names(&a).contains(&("Steve".into(), true)));
        assert_eq!(a.cached_profile(None), None);
        assert_eq!(a.cached_profile(Some("u1")), None);
        // Being removed: none either.
        a.mark_removed("u2").unwrap();
        assert_eq!(a.cached_profile(Some("u2")), None);
    }

    #[test]
    fn primary_is_listed_first_and_survives_its_removal() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        for (n, u) in [("A", "u1"), ("B", "u2"), ("C", "u3")] {
            a.new_account().save(&acct(n, u, "t")).unwrap();
        }
        let l = held(&a);
        a.set_primary(&l, "u3").unwrap();
        assert_eq!(
            names(&a),
            [("C".into(), true), ("A".into(), false), ("B".into(), false)]
        );
        assert!(a.set_primary(&l, "nobody").is_err());
        a.remove(&l, "u3").unwrap();
        assert!(!a.dir().join("u3.json").exists());
        assert_eq!(names(&a), [("A".into(), true), ("B".into(), false)]);
        a.remove(&l, "u1").unwrap();
        a.remove(&l, "u2").unwrap();
        assert!(a.list().unwrap().accounts.is_empty());
        assert_eq!(a.primary_uuid(), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_the_truth_and_a_broken_index_is_rebuilt() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account().save(&acct("A", "u1", "t")).unwrap();
        // A file the index does not name (a crash before the index write) is adopted.
        FileStore::new(a.dir().join("u2.json"))
            .save(&acct("B", "u2", "t"))
            .unwrap();
        assert_eq!(names(&a), [("A".into(), true), ("B".into(), false)]);
        // A broken index reads as empty: the files are still listed.
        fs::write(a.dir().join(INDEX), "{").unwrap();
        assert_eq!(names(&a).len(), 2);
        // A file naming another account, and a loose one, are skipped with a reason.
        FileStore::new(a.dir().join("u3.json"))
            .save(&acct("C", "other", "t"))
            .unwrap();
        fs::set_permissions(a.dir().join("u2.json"), fs::Permissions::from_mode(0o644)).unwrap();
        let l = a.list().unwrap();
        assert_eq!(l.accounts.len(), 1);
        assert_eq!(l.problems.len(), 2);
        assert!(!format!("{:?}", l.problems).contains("\"t\""));
    }

    #[test]
    fn a_bound_store_loads_and_saves_only_its_own_account() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account().save(&acct("A", "u1", "t1")).unwrap();
        let s = a.store("u1").unwrap();
        s.save(&acct("A2", "u1", "t2")).unwrap();
        assert_eq!(names(&a), [("A2".into(), true)]);
        assert!(matches!(
            s.save(&acct("X", "u9", "t")),
            Err(Error::Account(_))
        ));
        assert!(!a.dir().join("u9.json").exists());
        // Bound at creation: a later primary change does not move it.
        a.new_account().save(&acct("B", "u2", "t")).unwrap();
        a.set_primary(&held(&a), "u2").unwrap();
        assert_eq!(s.load().unwrap().unwrap().uuid, "u1");
        s.clear().unwrap();
        assert_eq!(names(&a), [("B".into(), true), ("A2".into(), false)]);
        assert!(a.store("u1").unwrap().load().unwrap().is_none());
    }

    fn needing(a: &Accounts) -> Vec<(String, bool, bool)> {
        a.list()
            .unwrap()
            .accounts
            .into_iter()
            .map(|e| (e.uuid, e.primary, e.needs_sign_in))
            .collect()
    }

    #[test]
    fn a_refused_sign_in_keeps_the_card_and_the_primary() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account()
            .save(&acct("Steve", "u1", "fake-r1"))
            .unwrap();
        a.new_account()
            .save(&acct("Alex", "u2", "fake-r2"))
            .unwrap();
        // What a rejected refresh does (session::sign_in_saved → the store's clear).
        a.store("u1").unwrap().clear().unwrap();
        assert!(!a.dir().join("u1.json").exists(), "the dead token is gone");
        let index = fs::read_to_string(a.dir().join(INDEX)).unwrap();
        assert!(!index.contains("fake-r1"), "the record holds no token");
        assert_eq!(
            needing(&a),
            [("u1".into(), true, true), ("u2".into(), false, false)]
        );
        assert_eq!(a.list().unwrap().accounts[0].name, "Steve");
        assert_eq!(a.primary_uuid().as_deref(), Some("u1"), "the primary stays");
        assert!(a.store("u1").unwrap().load().unwrap().is_none());
        // Pad hints and „Ustaw jako główne” still see it.
        a.set_primary(&held(&a), "u2").unwrap();
        a.set_primary(&held(&a), "u1").unwrap();
        // Signing in again ends the mark; place and primary as before.
        a.new_account()
            .save(&acct("Steve", "u1", "fake-r3"))
            .unwrap();
        assert_eq!(
            needing(&a),
            [("u1".into(), true, false), ("u2".into(), false, false)]
        );
        // A marked card is removed like any other; the primary passes on.
        a.store("u1").unwrap().clear().unwrap();
        a.remove(&held(&a), "u1").unwrap();
        assert_eq!(needing(&a), [("u2".into(), true, false)]);
        let index = fs::read_to_string(a.dir().join(INDEX)).unwrap();
        assert!(!index.contains("u1"), "{index}");
    }

    #[tokio::test]
    async fn a_removal_is_marked_first_and_finished_by_the_next_start() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account()
            .save(&acct("Steve", "u1", "fake-r1"))
            .unwrap();
        a.new_account()
            .save(&acct("Alex", "u2", "fake-r2"))
            .unwrap();
        // „Usuń z tego urządzenia”, and the launcher quits before the second half.
        a.mark_removed("u1").unwrap();
        crate::testing::assert_mode(&a.dir().join("u1.removed"), 0o600);
        assert_eq!(needing(&a), [("u2".into(), true, false)], "hidden at once");
        let next = Accounts::at(d.path());
        assert_eq!(needing(&next), [("u2".into(), true, false)]);
        assert_eq!(next.prepare().await.unwrap(), Migrated::Nothing);
        assert!(!a.dir().join("u1.json").exists(), "the token file is gone");
        assert!(!a.dir().join("u1.removed").exists());
        assert_eq!(needing(&next), [("u2".into(), true, false)]);
        // A failed removal is taken back: the card returns.
        next.mark_removed("u2").unwrap();
        next.unmark_removed("u2").unwrap();
        assert_eq!(needing(&next), [("u2".into(), true, false)]);
        // A fresh sign-in of a marked account keeps it.
        next.mark_removed("u2").unwrap();
        next.new_account()
            .save(&acct("Alex", "u2", "fake-r3"))
            .unwrap();
        assert!(!a.dir().join("u2.removed").exists());
        assert_eq!(next.prepare().await.unwrap(), Migrated::Nothing);
        assert_eq!(needing(&next), [("u2".into(), true, false)]);
        assert!(next.mark_removed("../x").is_err());
    }

    #[test]
    fn a_symlinked_accounts_folder_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("elsewhere");
        fs::create_dir(&target).unwrap();
        symlink(&target, d.path().join(DIR)).unwrap();
        let a = Accounts::at(d.path());
        assert!(a.new_account().save(&acct("A", "u1", "t")).is_err());
        assert!(a.try_lock().is_err());
        assert!(!target.join("u1.json").exists());
    }

    #[test]
    fn pad_hints_preselect_only_stored_accounts() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account().save(&acct("A", "u1", "t")).unwrap();
        let l = held(&a);
        a.remember_pad(&l, "pad-uniq-1", "u1").unwrap();
        a.remember_pad(&l, "pad-uniq-2", "ghost").unwrap();
        assert_eq!(a.last_for_pad("pad-uniq-1").as_deref(), Some("u1"));
        assert_eq!(a.last_for_pad("pad-uniq-2"), None);
        a.remove(&l, "u1").unwrap();
        assert_eq!(a.last_for_pad("pad-uniq-1"), None);
    }

    #[tokio::test]
    async fn the_lock_is_one_at_a_time() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        let first = a.lock().await.unwrap();
        // A second open (as a second launcher process would) does not get it.
        assert!(a.try_lock().unwrap().is_none());
        let waiter = {
            let a = a.clone();
            tokio::spawn(async move { a.lock().await.map(|_| ()) })
        };
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(!waiter.is_finished());
        drop(first);
        waiter.await.unwrap().unwrap();
        crate::testing::assert_mode(&a.dir().join(LOCK), 0o600);
    }

    #[test]
    fn taking_the_lock_deletes_a_crashed_saves_temp_files() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account().save(&acct("Steve", "u1", "r1")).unwrap();
        let tmp = a.dir().join(".account.tmp.4242.7");
        fs::write(&tmp, b"{\"refresh\":\"fake-left-over\"}").unwrap();
        let other = a.dir().join("notes.txt");
        fs::write(&other, b"kept").unwrap();
        let held = a.try_lock().unwrap().expect("free");
        assert!(
            !tmp.exists(),
            "the leftover temp file is gone once the lock is held"
        );
        assert!(other.exists(), "nothing else is touched");
        assert_eq!(names(&a), [("Steve".to_string(), true)]);
        drop(held);
    }

    // ---- migration ----

    fn legacy(d: &Path) -> FileStore {
        FileStore::new(d.join(LEGACY))
    }

    #[test]
    fn migration_moves_account_json_and_marks_it_primary() {
        let d = tempfile::tempdir().unwrap();
        legacy(d.path()).save(&acct("Steve", "u1", "tok")).unwrap();
        let a = Accounts::at(d.path());
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Moved("u1".into()));
        assert!(!d.path().join(LEGACY).exists());
        assert_eq!(names(&a), [("Steve".into(), true)]);
        assert_eq!(
            a.store("u1")
                .unwrap()
                .load()
                .unwrap()
                .unwrap()
                .refresh
                .expose(),
            "tok"
        );
        crate::testing::assert_mode(&a.dir().join("u1.json"), 0o600);
        // Idempotent: a second run has nothing to do.
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Nothing);
        assert_eq!(names(&a), [("Steve".into(), true)]);
    }

    #[test]
    fn migration_without_account_json_does_nothing() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Nothing);
        assert!(a.list().unwrap().accounts.is_empty());
    }

    #[test]
    fn migration_after_a_crash_past_the_write_finishes() {
        // The crash came after step 2: both files exist, no index.
        let d = tempfile::tempdir().unwrap();
        legacy(d.path()).save(&acct("Steve", "u1", "tok")).unwrap();
        let a = Accounts::at(d.path());
        FileStore::new(a.dir().join("u1.json"))
            .save(&acct("Steve", "u1", "tok"))
            .unwrap();
        // Before the rerun the account is already usable.
        assert_eq!(names(&a), [("Steve".into(), true)]);
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Moved("u1".into()));
        assert!(!d.path().join(LEGACY).exists());
        assert_eq!(names(&a), [("Steve".into(), true)]);
    }

    #[test]
    fn migration_after_a_crash_past_the_index_finishes() {
        // The crash came after step 4: the index is written, account.json still there.
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account().save(&acct("Steve", "u1", "tok")).unwrap();
        legacy(d.path()).save(&acct("Steve", "u1", "tok")).unwrap();
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Moved("u1".into()));
        assert!(!d.path().join(LEGACY).exists());
        assert_eq!(names(&a), [("Steve".into(), true)]);
    }

    #[test]
    fn migration_keeps_an_existing_primary_and_adds_the_old_account() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account().save(&acct("New", "u2", "t")).unwrap();
        legacy(d.path()).save(&acct("Old", "u1", "t")).unwrap();
        a.migrate(&held(&a)).unwrap();
        assert_eq!(names(&a), [("New".into(), true), ("Old".into(), false)]);
    }

    #[cfg(unix)]
    #[test]
    fn migration_replaces_a_broken_new_file_and_keeps_an_unusable_old_one() {
        let d = tempfile::tempdir().unwrap();
        legacy(d.path()).save(&acct("Steve", "u1", "tok")).unwrap();
        let a = Accounts::at(d.path());
        fs::create_dir_all(a.dir()).unwrap();
        fs::write(a.dir().join("u1.json"), "{").unwrap();
        fs::set_permissions(a.dir().join("u1.json"), fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Moved("u1".into()));
        assert_eq!(names(&a), [("Steve".into(), true)]);

        // A loose account.json (others may have read its token) is deleted, never moved.
        let d = tempfile::tempdir().unwrap();
        legacy(d.path()).save(&acct("Steve", "u1", "tok")).unwrap();
        fs::set_permissions(d.path().join(LEGACY), fs::Permissions::from_mode(0o644)).unwrap();
        let a = Accounts::at(d.path());
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Discarded);
        assert!(!d.path().join(LEGACY).exists());
        assert!(a.list().unwrap().accounts.is_empty());
        assert!(!a.dir().join("u1.json").exists());

        // So is a broken one, and one that is no regular file (a symlink: only the link goes).
        let d = tempfile::tempdir().unwrap();
        legacy(d.path()).save_bytes(b"{").unwrap();
        let a = Accounts::at(d.path());
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Discarded);
        assert!(!d.path().join(LEGACY).exists());
        let target = d.path().join("elsewhere.json");
        legacy(d.path()).save(&acct("Steve", "u1", "tok")).unwrap();
        fs::rename(d.path().join(LEGACY), &target).unwrap();
        symlink(&target, d.path().join(LEGACY)).unwrap();
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Discarded);
        assert!(fs::symlink_metadata(d.path().join(LEGACY)).is_err());
        assert!(target.exists(), "the link's target is not ours to delete");
    }

    #[test]
    fn removing_the_last_account_deletes_account_json_too() {
        let d = tempfile::tempdir().unwrap();
        let a = Accounts::at(d.path());
        a.new_account().save(&acct("Steve", "u1", "r1")).unwrap();
        a.new_account().save(&acct("Alex", "u2", "r2")).unwrap();
        // A leftover the migration could not take (it was locked out, say).
        legacy(d.path()).save(&acct("Old", "u0", "old")).unwrap();
        a.remove(&held(&a), "u1").unwrap();
        assert!(d.path().join(LEGACY).exists(), "an account is left");
        a.remove(&held(&a), "u2").unwrap();
        assert!(!d.path().join(LEGACY).exists());
        // And with nothing stored at all (the CLI's logout).
        legacy(d.path()).save(&acct("Old", "u0", "old")).unwrap();
        a.forget_legacy(&held(&a)).unwrap();
        assert!(!d.path().join(LEGACY).exists());
    }

    #[test]
    fn migration_refuses_an_old_file_whose_uuid_is_no_file_name() {
        let d = tempfile::tempdir().unwrap();
        legacy(d.path())
            .save(&acct("Steve", "../x", "tok"))
            .unwrap();
        let a = Accounts::at(d.path());
        assert_eq!(a.migrate(&held(&a)).unwrap(), Migrated::Discarded);
        assert!(!d.path().join(LEGACY).exists());
        assert!(!d.path().join("x.json").exists());
        assert!(a.list().unwrap().accounts.is_empty());
    }

    #[tokio::test]
    async fn prepare_migrates_under_the_lock() {
        let d = tempfile::tempdir().unwrap();
        legacy(d.path()).save(&acct("Steve", "u1", "tok")).unwrap();
        let a = Accounts::at(d.path());
        assert_eq!(a.prepare().await.unwrap(), Migrated::Moved("u1".into()));
        assert_eq!(a.prepare().await.unwrap(), Migrated::Nothing);
    }
}
