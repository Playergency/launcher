//! The files of an own install and what happens to them: the staged download, the atomic swap with `.prev`,
//! the health mark and the rollback after two failed starts.
//!
//! ```text
//! bin/playergency-launcher          the launcher (what Steam and the menu start)
//! bin/playergency-launcher.prev     the version before the last update (kept for the rollback)
//! bin/install.toml                  the install record (install.sh): kind = "own", channel
//! bin/.update/state.json            the last update and its health (this module)
//! bin/.update/staging/<version>     a download (`.part` while it runs)
//! bin/.update/pending.json          a checked download the next start swaps in (version, sha256)
//! bin/.update/manifest-<channel>.json  the last envelope and its validators (Last-Modified, ETag)
//! bin/media/<file>                  the data files beside the program (the packs' clips; content-named)
//! bin/media/.<file>.part            a data file's download
//! ```
//!
//! Data files are content-named, so a new one is placed before the swap (the running version ignores names it does
//! not know) and an update fetches only the ones not there yet; the ones no version names any more are pruned after
//! the new version is healthy ([`prune_media`]).
//!
//! Every step is a rename in one folder, so a crash or a power cut between two steps leaves a launcher that
//! starts: the old one, the new one, never none.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::Version;
use crate::manifest::MediaFile;

/// After this many starts of a new version without its health mark, the next start reverts to `.prev`.
pub const MAX_FAILED_STARTS: u32 = 2;
/// How long a staged binary gets to answer `--version`.
const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(20);

/// Where an own install keeps its files.
#[derive(Debug, Clone)]
pub struct Paths {
    bin_dir: PathBuf,
    exe_name: String,
}

impl Paths {
    pub fn new(bin_dir: impl Into<PathBuf>, exe_name: impl Into<String>) -> Paths {
        Paths {
            bin_dir: bin_dir.into(),
            exe_name: exe_name.into(),
        }
    }

    /// `<bin>/<name>` — on Windows `name` carries `.exe`.
    pub fn target(&self) -> PathBuf {
        self.bin_dir.join(&self.exe_name)
    }
    pub fn prev(&self) -> PathBuf {
        self.bin_dir.join(format!("{}.prev", self.exe_name))
    }
    pub fn record(&self) -> PathBuf {
        self.bin_dir.join("install.toml")
    }
    pub fn update_dir(&self) -> PathBuf {
        self.bin_dir.join(".update")
    }
    pub fn state_file(&self) -> PathBuf {
        self.update_dir().join("state.json")
    }
    pub fn staging_dir(&self) -> PathBuf {
        self.update_dir().join("staging")
    }
    /// A version's staged binary; the version text is checked to be a version first (no path tricks).
    pub fn staged(&self, version: &Version) -> PathBuf {
        self.staging_dir().join(version.to_string())
    }
    /// A checked download waiting for the next start to swap it in.
    pub fn pending_file(&self) -> PathBuf {
        self.update_dir().join("pending.json")
    }
    pub fn cache_file(&self, channel: &str) -> PathBuf {
        self.update_dir().join(format!("manifest-{channel}.json"))
    }
    /// The data files beside the program (`pgl_app::video::media_dir` reads the same folder).
    pub fn media_dir(&self) -> PathBuf {
        self.bin_dir.join("media")
    }
    /// A data file; its name was checked by the manifest ([`crate::manifest::safe_media_name`]).
    pub fn media_file(&self, file: &str) -> PathBuf {
        self.media_dir().join(file)
    }
    pub fn media_part(&self, file: &str) -> PathBuf {
        self.media_dir().join(format!(".{file}.part"))
    }
}

/// The offer's data files that are not in the media folder with their size and sha256 (those are downloaded).
pub fn media_missing<'a>(paths: &Paths, media: &'a [MediaFile]) -> Vec<&'a MediaFile> {
    media
        .iter()
        .filter(|m| {
            let f = paths.media_file(&m.file);
            !(fs::metadata(&f).is_ok_and(|md| md.len() == m.size)
                && sha256_file(&f).is_ok_and(|h| h == m.sha256))
        })
        .collect()
}

/// Checks a finished data-file download against the manifest and renames it into place (0644). A mismatch
/// deletes it.
pub fn finish_media(paths: &Paths, media: &MediaFile) -> Result<(), InstallError> {
    let part = paths.media_part(&media.file);
    let fail = |e: InstallError| {
        let _ = fs::remove_file(&part);
        Err(e)
    };
    if fs::metadata(&part)?.len() != media.size {
        return fail(InstallError::Size);
    }
    if sha256_file(&part)? != media.sha256 {
        return fail(InstallError::Checksum);
    }
    fs::rename(&part, paths.media_file(&media.file))?;
    Ok(())
}

/// Removes the media folder's files (and stale `.part`s) that `keep` does not name: called once the running version
/// is healthy and its self-completion ran, with the names its own `media.toml` lists. Nothing else is ever touched (only plain files directly
/// in the folder). Returns how many went.
pub fn prune_media(paths: &Paths, keep: &[&str]) -> usize {
    let Ok(dir) = fs::read_dir(paths.media_dir()) else {
        return 0;
    };
    let mut removed = 0;
    for e in dir.flatten() {
        let name = e.file_name();
        // A kept file's unfinished download stays too: self-completion resumes it.
        let keep_it = name.to_str().is_some_and(|n| {
            keep.contains(&n)
                || n.strip_prefix('.')
                    .and_then(|n| n.strip_suffix(".part"))
                    .is_some_and(|f| keep.contains(&f))
        });
        if !keep_it && e.file_type().is_ok_and(|t| t.is_file()) && fs::remove_file(e.path()).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

/// `bin/.update/state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The version the last update installed.
    #[serde(default)]
    pub installed: Option<String>,
    /// The version it replaced (now `.prev`).
    #[serde(default)]
    pub previous: Option<String>,
    /// The installed version reached its shell once.
    #[serde(default)]
    pub healthy: bool,
    /// Starts of the installed version without the health mark.
    #[serde(default)]
    pub failed_starts: u32,
    /// Versions that were rolled back here: never offered again.
    #[serde(default)]
    pub bad: Vec<String>,
    /// A rollback the UI has not told about yet: (the bad version, the one restored).
    #[serde(default)]
    pub rolled_back: Option<(String, String)>,
}

impl State {
    pub fn load(paths: &Paths) -> State {
        fs::read(paths.state_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// [`State::load`] for the start: a file that is there but cannot be read as a state is kept aside as
    /// `state.json.corrupt` (the next save would overwrite it) and named in the second value, for the log.
    pub fn load_at_start(paths: &Paths) -> (State, Option<String>) {
        let file = paths.state_file();
        let bytes = match fs::read(&file) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (State::default(), None),
            Err(e) => return (State::default(), Some(format!("state.json: {e}"))),
        };
        match serde_json::from_slice(&bytes) {
            Ok(state) => (state, None),
            Err(e) => {
                let aside = file.with_extension("json.corrupt");
                let kept = match fs::rename(&file, &aside) {
                    Ok(()) => "kept as state.json.corrupt".to_string(),
                    Err(re) => format!("could not keep it aside: {re}"),
                };
                (
                    State::default(),
                    Some(format!("state.json is not readable ({e}); {kept}")),
                )
            }
        }
    }

    pub fn save(&self, paths: &Paths) -> io::Result<()> {
        let text = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(&paths.state_file(), &text)
    }
}

/// What a start does about the last update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Nothing to do (no update pending, or it is healthy, or it is not this binary).
    Continue,
    /// A new version's start, counted.
    Counted(u32),
    /// Too many failed starts: revert to `.prev`.
    Rollback,
}

/// The pure part of [`on_start`]: the state after this start and what to do.
pub fn decide(mut state: State, current: &Version) -> (State, Decision) {
    let installed = state
        .installed
        .as_deref()
        .and_then(|v| v.parse::<Version>().ok());
    if state.healthy || installed.as_ref() != Some(current) {
        // A pending update that is not this binary: a swap that did not finish, or a manual install over it.
        if !state.healthy && state.installed.is_some() {
            state.installed = None;
            state.previous = None;
            state.failed_starts = 0;
        }
        return (state, Decision::Continue);
    }
    state.failed_starts += 1;
    if state.failed_starts > MAX_FAILED_STARTS {
        return (state, Decision::Rollback);
    }
    let n = state.failed_starts;
    (state, Decision::Counted(n))
}

/// What [`on_start`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    Continue,
    /// The state file could not be read (set aside, see [`State::load_at_start`]); nothing else was done this
    /// start. The text is for the log.
    Unreadable(String),
    /// `.prev` is back in place: the caller starts it instead (same arguments) and exits.
    RolledBack {
        exe: PathBuf,
    },
}

/// The first thing a launcher start does (before any window): counts a new version's start and reverts to
/// `.prev` after [`MAX_FAILED_STARTS`] starts that never reached the health mark. Call it only for a real
/// start that holds the data folder's lock (not `--version`, not a second copy, not the split agent).
pub fn on_start(paths: &Paths, current: &Version) -> io::Result<Started> {
    if !paths.state_file().exists() {
        return Ok(Started::Continue);
    }
    let (before, note) = State::load_at_start(paths);
    if let Some(note) = note {
        return Ok(Started::Unreadable(note));
    }
    let (mut state, decision) = decide(before.clone(), current);
    match decision {
        Decision::Continue => {
            if state != before {
                state.save(paths)?;
            }
            Ok(Started::Continue)
        }
        Decision::Counted(_) => {
            state.save(paths)?;
            Ok(Started::Continue)
        }
        Decision::Rollback => {
            let prev = paths.prev();
            if !prev.is_file() {
                // Nothing to go back to: stop counting, keep the new version.
                state.healthy = true;
                state.failed_starts = 0;
                state.save(paths)?;
                return Ok(Started::Continue);
            }
            let bad = current.to_string();
            let restored = state.previous.clone().unwrap_or_default();
            // Before the rename only the verdict is saved (still unhealthy, the count kept): if the rename fails,
            // this binary's next start counts again and tries the rollback again; a start of the restored binary
            // that finds this state sees a foreign, unhealthy update and clears it (`decide`), keeping `bad`.
            if !state.bad.contains(&bad) {
                state.bad.push(bad.clone());
            }
            state.save(paths)?;
            platform::replace(&prev, &paths.target())?;
            // The rename happened: the restored version is the installed one. Its notice only now, so a failed
            // rename never tells "version X is back".
            state.rolled_back = Some((bad, restored.clone()));
            state.installed = (!restored.is_empty()).then_some(restored);
            state.previous = None;
            state.healthy = true;
            state.failed_starts = 0;
            // The old binary is in place: it starts whatever this save does. Unsaved, the restored binary's start
            // finds a foreign unhealthy update and clears it (`decide`), keeping the verdict; only the notice is lost.
            let _ = state.save(paths);
            Ok(Started::RolledBack {
                exe: paths.target(),
            })
        }
    }
}

/// The running version reached its shell: the update is healthy. Only the version the state names.
pub fn mark_healthy(paths: &Paths, current: &Version) -> io::Result<()> {
    if !paths.state_file().exists() {
        return Ok(());
    }
    let mut state = State::load(paths);
    if state.healthy || state.installed.as_deref() != Some(&current.to_string()) {
        return Ok(());
    }
    state.healthy = true;
    state.failed_starts = 0;
    state.save(paths)
}

/// The rollback the UI should tell about, cleared once read. A failed clear (a full disk) comes back as the
/// second value for the log: the notice then shows again at the next start.
pub fn take_rollback_notice(paths: &Paths) -> Option<((String, String), Option<io::Error>)> {
    let mut state = State::load(paths);
    let notice = state.rolled_back.take()?;
    Some((notice, state.save(paths).err()))
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("the download's checksum does not match the manifest")]
    Checksum,
    #[error("the download's size does not match the manifest")]
    Size,
    #[error("the new version does not start: {0}")]
    Preflight(String),
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// A downloaded, checked binary in the staging folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    pub version: Version,
    pub path: PathBuf,
    /// The data files that came with the update and failed (`file: error`), for the log; the new version's
    /// self-completion fetches them again.
    pub media_failed: Vec<String>,
}

/// Checks a finished download (`<staged>.part`) against the manifest's size and sha256, then renames it to the
/// staged name (mode 0755). A mismatch deletes it.
pub fn finish_staging(
    paths: &Paths,
    version: &Version,
    size: u64,
    sha256: &[u8; 32],
) -> Result<Staged, InstallError> {
    let staged = paths.staged(version);
    let part = part_path(&staged);
    let fail = |e: InstallError| {
        let _ = fs::remove_file(&part);
        Err(e)
    };
    let len = fs::metadata(&part)?.len();
    if len != size {
        return fail(InstallError::Size);
    }
    if sha256_file(&part)? != *sha256 {
        return fail(InstallError::Checksum);
    }
    platform::make_executable(&part)?;
    if let Err(e) = fs::rename(&part, &staged) {
        // Windows: the file under that name may still be mapped as a program (its `--version` check just ended) and
        // can then be neither overwritten nor deleted, only renamed: set aside, gone with the staging folder.
        if !staged.exists() {
            return Err(e.into());
        }
        fs::rename(&staged, free_name(&staged))?;
        fs::rename(&part, &staged)?;
    }
    Ok(Staged {
        version: version.clone(),
        path: staged,
        media_failed: Vec::new(),
    })
}

/// Whether `staged` (a version readied before) is a regular file of exactly `size` bytes whose sha256 is `sha256`:
/// then it is that program and need not be downloaded again. Anything else (missing, other size, other bytes, a
/// read error) is false.
pub fn staged_matches(staged: &Path, size: u64, sha256: &[u8; 32]) -> bool {
    fs::symlink_metadata(staged).is_ok_and(|m| m.is_file() && m.len() == size)
        && sha256_file(staged).is_ok_and(|h| h == *sha256)
}

/// `<path>.part`.
pub fn part_path(staged: &Path) -> PathBuf {
    let mut s = staged.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

pub fn sha256_file(path: &Path) -> io::Result<[u8; 32]> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}

/// Starts the staged binary with `--version` (no shell) and requires `<name> <version>` back: a binary that
/// cannot run here (a missing library, a newer glibc) is never swapped in, because no start of it could ever
/// roll itself back.
pub fn preflight(staged: &Staged) -> Result<(), InstallError> {
    let mut child = Command::new(&staged.path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| InstallError::Preflight(e.to_string()))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > PREFLIGHT_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(InstallError::Preflight("no answer to --version".into()));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut out = String::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = stdout.take(4096).read_to_string(&mut out);
    }
    let reported = out.split_whitespace().nth(1).unwrap_or("");
    if !status.success() || reported != staged.version.to_string() {
        return Err(InstallError::Preflight(format!(
            "--version said {:?}",
            out.lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(120)
                .collect::<String>()
        )));
    }
    Ok(())
}

/// What [`stage_for_next_start`] leaves for the next start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub version: String,
    pub sha256: String,
    /// Starts whose swap failed (a file held by another program, a read-only folder): each start tries again and
    /// the shell tells the player ([`swap_failed`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failed: u32,
    /// The last failed swap's error (for the log).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Leaves a checked, preflighted download for the next start to swap in. Nothing is swapped while this launcher
/// runs: its own binary stays what `/proc/self/exe` names, so a split session or the hand-over probe started
/// later still runs the same build ("install on the next start").
pub fn stage_for_next_start(paths: &Paths, staged: &Staged) -> Result<(), InstallError> {
    let pending = Pending {
        version: staged.version.to_string(),
        sha256: hex::encode(sha256_file(&staged.path)?),
        failed: 0,
        error: None,
    };
    let text = serde_json::to_vec_pretty(&pending).map_err(io::Error::other)?;
    write_atomic(&paths.pending_file(), &text)?;
    Ok(())
}

/// What [`apply_pending`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// Nothing was pending.
    Nothing,
    /// Swapped in: this binary starts in the process's place.
    Swapped(PathBuf),
    /// A pending update that could not be used was removed with its download (why, for the log); the worker
    /// downloads it again when it is still offered.
    Dropped(String),
}

/// The start's half of an update: swaps in what [`stage_for_next_start`] left, after checking it again (still
/// there, still the same bytes, still newer than `current`). Also deletes the old binaries set aside before
/// ([`sweep_aside`]). A failed swap keeps the pending update for the next start and counts it in `pending.json`.
pub fn apply_pending(paths: &Paths, current: &Version) -> Result<Applied, InstallError> {
    sweep_aside(paths);
    let bytes = match fs::read(paths.pending_file()) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Applied::Nothing),
        Err(e) => return Err(e.into()),
    };
    let drop_it = |why: String| {
        let _ = fs::remove_file(paths.pending_file());
        let _ = clean_staging(paths);
        Ok(Applied::Dropped(why))
    };
    let pending: Option<(Pending, Version)> = serde_json::from_slice::<Pending>(&bytes)
        .ok()
        .and_then(|p| p.version.parse().ok().map(|v| (p, v)));
    let Some((mut pending, version)) = pending else {
        return drop_it("pending.json is not readable".into());
    };
    if version <= *current {
        return drop_it(format!("{version} is not newer than {current}"));
    }
    let staged = paths.staged(&version);
    match sha256_file(&staged) {
        Ok(sha) if hex::encode(sha) == pending.sha256 => {}
        Ok(_) => return drop_it(format!("the download of {version} changed on disk")),
        Err(e) => return drop_it(format!("the download of {version}: {e}")),
    }
    if let Err(e) = install(
        paths,
        &Staged {
            version,
            path: staged,
            media_failed: Vec::new(),
        },
        current,
    ) {
        pending.failed = pending.failed.saturating_add(1);
        pending.error = Some(e.to_string());
        if let Ok(text) = serde_json::to_vec_pretty(&pending) {
            let _ = write_atomic(&paths.pending_file(), &text);
        }
        return Err(e);
    }
    let _ = fs::remove_file(paths.pending_file());
    Ok(Applied::Swapped(paths.target()))
}

/// A pending update whose swap failed at a start: (its version, how many starts failed). `None` when there is
/// none, or it never failed.
pub fn swap_failed(paths: &Paths) -> Option<(String, u32)> {
    let p: Pending = serde_json::from_slice(&fs::read(paths.pending_file()).ok()?).ok()?;
    (p.failed > 0).then_some((p.version, p.failed))
}

/// Swaps the staged binary in: the current one becomes `.prev`, the new one takes its name, and the state
/// records the update (not yet healthy). `current` is the running version. Called by [`apply_pending`] at a
/// start, before any window.
pub fn install(paths: &Paths, staged: &Staged, current: &Version) -> Result<(), InstallError> {
    let mut state = State::load(paths);
    state.installed = Some(staged.version.to_string());
    state.previous = Some(current.to_string());
    state.healthy = false;
    state.failed_starts = 0;
    state.rolled_back = None;
    // The state first: until the last rename the target is still the old binary, which the state does not
    // name, so a start in between ignores (and clears) it.
    state.save(paths)?;
    platform::swap(&staged.path, &paths.target(), &paths.prev())?;
    let _ = clean_staging(paths);
    Ok(())
}

/// Removes everything staged (downloads of other versions, a broken `.part`).
pub fn clean_staging(paths: &Paths) -> io::Result<()> {
    match fs::remove_dir_all(paths.staging_dir()) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Writes `bytes` to `path` through a temp file and a rename (the folder is created, 0700 on Unix).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("no parent folder"))?;
    platform::create_private_dir(dir)?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut f = platform::create_private_file(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// A name beside `path` that is not taken: `<name>.old-<n>`. Windows renames a running or held binary aside under
/// it, where a later start deletes it ([`sweep_aside`]).
pub fn free_name(path: &Path) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut n = 0u32;
    loop {
        let mut s = path.as_os_str().to_owned();
        s.push(format!(".old-{nanos}-{n}"));
        let p = PathBuf::from(s);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// The old binaries the swap and the rollback leave beside the program that are no version's any more: the rolled
/// back `.bad` and whatever [`free_name`] set aside (`.prev.old-…`, `.bad.old-…`). The uninstaller and the installer
/// remove them too (`pgl_app::setup::engine`).
pub fn aside_files(bin_dir: &Path, exe_name: &str) -> Vec<PathBuf> {
    let bad = format!("{exe_name}.bad");
    let aside = [format!("{exe_name}.prev.old-"), format!("{bad}.old-")];
    let Ok(dir) = fs::read_dir(bin_dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = dir
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n == bad || aside.iter().any(|a| n.starts_with(a.as_str())))
                && e.file_type().is_ok_and(|t| t.is_file())
        })
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// Deletes [`aside_files`] that are not held any more (a held one stays for a later start). Returns how many went.
pub fn sweep_aside(paths: &Paths) -> usize {
    aside_files(&paths.bin_dir, &paths.exe_name)
        .iter()
        .filter(|p| fs::remove_file(p).is_ok())
        .count()
}

/// Starts `exe` in place of this process with the same arguments. On Unix this is `exec`: the same process id,
/// so Steam (whose reaper waits on it) and gamescope keep the launcher as the same game. On Windows the new
/// process is started and this one exits.
pub fn relaunch(exe: &Path) -> io::Error {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    platform::relaunch(exe, &args)
}

#[cfg(unix)]
mod platform {
    use std::fs;
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    pub fn create_private_dir(dir: &Path) -> io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }

    pub fn create_private_file(path: &Path) -> io::Result<fs::File> {
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
    }

    pub fn make_executable(path: &Path) -> io::Result<()> {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
    }

    /// The old binary is hard-linked as `.prev` (through a temp name and a rename) while it stays in place,
    /// then the new one is renamed over it: at no moment is there no launcher at `target`.
    pub fn swap(new: &Path, target: &Path, prev: &Path) -> io::Result<()> {
        if target.is_file() {
            let mut tmp = prev.as_os_str().to_owned();
            tmp.push(".tmp");
            let tmp = std::path::PathBuf::from(tmp);
            let _ = fs::remove_file(&tmp);
            if fs::hard_link(target, &tmp).is_err() {
                fs::copy(target, &tmp)?;
            }
            fs::rename(&tmp, prev)?;
        }
        fs::rename(new, target)
    }

    /// `from` takes `to`'s name (atomic).
    pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    pub fn relaunch(exe: &Path, args: &[std::ffi::OsString]) -> io::Error {
        use std::os::unix::process::CommandExt;
        std::process::Command::new(exe).args(args).exec()
    }
}

#[cfg(windows)]
mod platform {
    //! Windows cannot overwrite or delete a running .exe, but it can rename it: the running binary is renamed
    //! to `.prev` and the new one takes its name; the next start (the relaunch) runs the new file
    //! ("rename on restart"). Compile-checked only until the Windows stage.
    use super::free_name;
    use std::fs;
    use std::io;
    use std::path::Path;

    pub fn create_private_dir(dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)
    }

    pub fn create_private_file(path: &Path) -> io::Result<fs::File> {
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
    }

    pub fn make_executable(_path: &Path) -> io::Result<()> {
        Ok(())
    }

    pub fn swap(new: &Path, target: &Path, prev: &Path) -> io::Result<()> {
        if prev.exists() && fs::remove_file(prev).is_err() {
            // An older `.prev` still running (a split agent, a second window) cannot be deleted, but it can be
            // renamed: set aside under a free name, deleted by a later start ([`sweep_aside`]).
            fs::rename(prev, free_name(prev))?;
        }
        if target.exists() {
            fs::rename(target, prev)?;
        }
        if let Err(e) = fs::rename(new, target) {
            // Put the old one back under its name.
            let _ = fs::rename(prev, target);
            return Err(e);
        }
        Ok(())
    }

    pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
        // The broken binary is not running (this is the restored one's start, or the guard runs before the
        // window): move it aside, then the old one back.
        let mut aside = to.as_os_str().to_owned();
        aside.push(".bad");
        let aside = std::path::PathBuf::from(aside);
        let _ = fs::remove_file(&aside);
        if aside.exists() {
            // A `.bad` still held (a crashed copy, an antivirus scan): set aside under a free name.
            fs::rename(&aside, free_name(&aside))?;
        }
        let moved = to.exists();
        if moved {
            fs::rename(to, &aside)?;
        }
        if let Err(e) = fs::rename(from, to) {
            // Never no launcher at `to`: the one that was there goes back.
            if moved {
                let _ = fs::rename(&aside, to);
            }
            return Err(e);
        }
        Ok(())
    }

    pub fn relaunch(exe: &Path, args: &[std::ffi::OsString]) -> io::Error {
        match std::process::Command::new(exe).args(args).spawn() {
            Ok(_) => std::process::exit(0),
            Err(e) => e,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        s.parse().unwrap()
    }

    fn media(file: &str, bytes: &[u8]) -> MediaFile {
        MediaFile {
            file: file.into(),
            url: format!("https://g/{file}"),
            sha256: Sha256::digest(bytes).into(),
            size: bytes.len() as u64,
        }
    }

    #[test]
    fn media_already_there_is_kept_and_only_the_rest_is_fetched() {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path(), "playergency-launcher");
        let (a, b, c) = (
            media("a.webm", b"aaa"),
            media("b.png", b"bbb"),
            media("c.webm", b"ccc"),
        );
        fs::create_dir_all(p.media_dir()).unwrap();
        fs::write(p.media_file("a.webm"), b"aaa").unwrap();
        fs::write(p.media_file("b.png"), b"bbX").unwrap(); // same size, other bytes
        let all = [a.clone(), b.clone(), c.clone()];
        let missing: Vec<_> = media_missing(&p, &all)
            .into_iter()
            .map(|m| m.file.as_str())
            .collect();
        assert_eq!(missing, ["b.png", "c.webm"]);
        // A good download goes into place; a bad one is deleted and refused.
        fs::write(p.media_part("c.webm"), b"ccc").unwrap();
        finish_media(&p, &c).unwrap();
        assert_eq!(fs::read(p.media_file("c.webm")).unwrap(), b"ccc");
        fs::write(p.media_part("b.png"), b"bbX").unwrap();
        assert!(matches!(finish_media(&p, &b), Err(InstallError::Checksum)));
        assert!(!p.media_part("b.png").exists());
        fs::write(p.media_part("b.png"), b"bb").unwrap();
        assert!(matches!(finish_media(&p, &b), Err(InstallError::Size)));
        assert_eq!(
            fs::read(p.media_file("b.png")).unwrap(),
            b"bbX",
            "the old file untouched"
        );
        // Pruning keeps what the running version names, removes the rest and stale parts, never a folder.
        // A kept file's unfinished download stays (self-completion resumes it).
        fs::write(p.media_part("old.webm"), b"x").unwrap();
        fs::write(p.media_part("a.webm"), b"x").unwrap();
        fs::create_dir(p.media_dir().join("sub")).unwrap();
        assert_eq!(prune_media(&p, &["a.webm", "c.webm"]), 2);
        let mut left: Vec<_> = fs::read_dir(p.media_dir())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, [".a.webm.part", "a.webm", "c.webm", "sub"]);
        assert_eq!(prune_media(&Paths::new(d.path().join("none"), "x"), &[]), 0);
    }

    fn pending(installed: &str, previous: &str) -> State {
        State {
            installed: Some(installed.into()),
            previous: Some(previous.into()),
            ..Default::default()
        }
    }

    #[test]
    fn two_failed_starts_then_rollback() {
        let s = pending("0.2.0", "0.1.0");
        let (s, d) = decide(s, &v("0.2.0"));
        assert_eq!(d, Decision::Counted(1));
        let (s, d) = decide(s, &v("0.2.0"));
        assert_eq!(d, Decision::Counted(2));
        let (_, d) = decide(s, &v("0.2.0"));
        assert_eq!(d, Decision::Rollback);
    }

    #[test]
    fn a_healthy_or_foreign_binary_changes_nothing() {
        let healthy = State {
            healthy: true,
            ..pending("0.2.0", "0.1.0")
        };
        assert_eq!(
            decide(healthy.clone(), &v("0.2.0")),
            (healthy, Decision::Continue)
        );
        // The swap did not finish (still 0.1.0 running): the pending record is dropped, the bad list kept.
        let mut s = pending("0.2.0", "0.1.0");
        s.bad = vec!["0.1.5".into()];
        let (after, d) = decide(s, &v("0.1.0"));
        assert_eq!(d, Decision::Continue);
        assert_eq!(after.installed, None);
        assert_eq!(after.bad, vec!["0.1.5".to_string()]);
        assert_eq!(decide(State::default(), &v("0.1.0")).1, Decision::Continue);
    }

    fn fake_bin(path: &Path, text: &str) {
        fs::write(path, text).unwrap();
    }

    #[test]
    fn install_keeps_prev_and_rollback_restores_it() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), "playergency-launcher");
        fake_bin(&paths.target(), "old");
        let staged_path = paths.staged(&v("0.2.0"));
        fs::create_dir_all(staged_path.parent().unwrap()).unwrap();
        fake_bin(&staged_path, "new");
        let staged = Staged {
            version: v("0.2.0"),
            path: staged_path,
            media_failed: Vec::new(),
        };
        install(&paths, &staged, &v("0.1.0")).unwrap();
        assert_eq!(fs::read_to_string(paths.target()).unwrap(), "new");
        assert_eq!(fs::read_to_string(paths.prev()).unwrap(), "old");
        assert!(!paths.staging_dir().exists());

        // Two starts that never reach the shell, then the third reverts.
        assert_eq!(on_start(&paths, &v("0.2.0")).unwrap(), Started::Continue);
        assert_eq!(on_start(&paths, &v("0.2.0")).unwrap(), Started::Continue);
        assert_eq!(
            on_start(&paths, &v("0.2.0")).unwrap(),
            Started::RolledBack {
                exe: paths.target()
            }
        );
        assert_eq!(fs::read_to_string(paths.target()).unwrap(), "old");
        let state = State::load(&paths);
        assert_eq!(state.bad, vec!["0.2.0".to_string()]);
        assert!(state.healthy);
        // The restored version's own start changes nothing; the notice is told once.
        assert_eq!(on_start(&paths, &v("0.1.0")).unwrap(), Started::Continue);
        let (notice, err) = take_rollback_notice(&paths).unwrap();
        assert_eq!(notice, ("0.2.0".to_string(), "0.1.0".to_string()));
        assert!(err.is_none());
        assert!(take_rollback_notice(&paths).is_none());
    }

    #[test]
    fn a_staged_update_is_swapped_in_only_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), "playergency-launcher");
        fake_bin(&paths.target(), "old");
        let ver = v("0.2.0");
        let path = paths.staged(&ver);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fake_bin(&path, "new");
        let staged = Staged {
            version: ver.clone(),
            path: path.clone(),
            media_failed: Vec::new(),
        };
        stage_for_next_start(&paths, &staged).unwrap();
        assert_eq!(
            fs::read_to_string(paths.target()).unwrap(),
            "old",
            "nothing swapped yet"
        );
        // A staged file changed afterwards is refused and removed.
        fake_bin(&path, "evil");
        assert!(matches!(
            apply_pending(&paths, &v("0.1.0")).unwrap(),
            Applied::Dropped(_)
        ));
        assert!(!paths.pending_file().exists() && !path.exists());
        assert_eq!(fs::read_to_string(paths.target()).unwrap(), "old");
        // A good one is swapped in at the start, with .prev and the state.
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fake_bin(&path, "new");
        stage_for_next_start(&paths, &staged).unwrap();
        // Not for a binary that is already as new (installed by hand meanwhile).
        assert!(matches!(
            apply_pending(&paths, &v("0.2.0")).unwrap(),
            Applied::Dropped(_)
        ));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fake_bin(&path, "new");
        stage_for_next_start(&paths, &staged).unwrap();
        assert_eq!(
            apply_pending(&paths, &v("0.1.0")).unwrap(),
            Applied::Swapped(paths.target())
        );
        assert_eq!(fs::read_to_string(paths.target()).unwrap(), "new");
        assert_eq!(fs::read_to_string(paths.prev()).unwrap(), "old");
        assert_eq!(State::load(&paths).installed.as_deref(), Some("0.2.0"));
        assert!(!paths.pending_file().exists());
    }

    /// A folder where nothing can be renamed (a read-only install folder, an antivirus lock): its write bit off,
    /// `.update/` (a separate folder) stays writable. `None` when this user ignores the bit (root).
    #[cfg(unix)]
    fn read_only(dir: &Path) -> Option<impl Drop> {
        use std::os::unix::fs::PermissionsExt;
        struct Back(PathBuf);
        impl Drop for Back {
            fn drop(&mut self) {
                let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
            }
        }
        fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
        let back = Back(dir.to_path_buf());
        let probe = dir.join(".probe");
        if fs::write(&probe, b"").is_ok() {
            let _ = fs::remove_file(&probe);
            return None;
        }
        Some(back)
    }

    #[cfg(unix)]
    #[test]
    fn a_rollback_whose_rename_fails_is_tried_again_and_never_counted_healthy() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        let paths = Paths::new(&bin, "playergency-launcher");
        fake_bin(&paths.target(), "new");
        fake_bin(&paths.prev(), "old");
        let mut s = pending("0.2.0", "0.1.0");
        s.failed_starts = MAX_FAILED_STARTS;
        s.save(&paths).unwrap();
        {
            let Some(_guard) = read_only(&bin) else {
                return;
            };
            assert!(on_start(&paths, &v("0.2.0")).is_err());
            assert_eq!(fs::read_to_string(paths.target()).unwrap(), "new");
            let state = State::load(&paths);
            assert!(!state.healthy, "a failed put-back is not a healthy install");
            assert_eq!(state.installed.as_deref(), Some("0.2.0"));
            assert_eq!(
                state.rolled_back, None,
                "no notice of a rollback that did not happen"
            );
            assert_eq!(state.bad, vec!["0.2.0".to_string()]);
        }
        // The next start of the broken version tries again, and now it works.
        assert_eq!(
            on_start(&paths, &v("0.2.0")).unwrap(),
            Started::RolledBack {
                exe: paths.target()
            }
        );
        assert_eq!(fs::read_to_string(paths.target()).unwrap(), "old");
        let state = State::load(&paths);
        assert!(state.healthy);
        assert_eq!(state.installed.as_deref(), Some("0.1.0"));
        assert_eq!(
            state.rolled_back,
            Some(("0.2.0".to_string(), "0.1.0".to_string()))
        );
    }

    #[test]
    fn the_restored_binary_clears_a_rollback_whose_last_save_was_lost() {
        // The rename happened, the state after it was not written: what the old binary finds.
        let mut s = pending("0.2.0", "0.1.0");
        s.failed_starts = MAX_FAILED_STARTS + 1;
        s.bad = vec!["0.2.0".into()];
        let (after, d) = decide(s, &v("0.1.0"));
        assert_eq!(d, Decision::Continue);
        assert_eq!(after.installed, None);
        assert_eq!(after.failed_starts, 0);
        assert_eq!(after.bad, vec!["0.2.0".to_string()], "the verdict stays");
    }

    #[test]
    fn a_corrupt_state_is_kept_aside_and_named() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), "playergency-launcher");
        fs::create_dir_all(paths.update_dir()).unwrap();
        fs::write(paths.state_file(), b"{ \"installed\": ").unwrap();
        match on_start(&paths, &v("0.2.0")).unwrap() {
            Started::Unreadable(note) => assert!(note.contains("state.json.corrupt"), "{note}"),
            other => panic!("{other:?}"),
        }
        assert!(!paths.state_file().exists());
        assert!(paths.state_file().with_extension("json.corrupt").is_file());
        assert_eq!(on_start(&paths, &v("0.2.0")).unwrap(), Started::Continue);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_swap_stays_pending_and_is_counted() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        // `.update/` elsewhere is not possible (it is in bin), so the target's folder is made read-only after
        // staging: the swap's renames in bin fail, `.update/` (its own folder) stays writable.
        let paths = Paths::new(&bin, "playergency-launcher");
        fake_bin(&paths.target(), "old");
        let ver = v("0.2.0");
        let path = paths.staged(&ver);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fake_bin(&path, "new");
        let staged = Staged {
            version: ver,
            path,
            media_failed: Vec::new(),
        };
        stage_for_next_start(&paths, &staged).unwrap();
        assert_eq!(swap_failed(&paths), None);
        {
            let Some(_guard) = read_only(&bin) else {
                return;
            };
            assert!(apply_pending(&paths, &v("0.1.0")).is_err());
            assert!(apply_pending(&paths, &v("0.1.0")).is_err());
        }
        assert_eq!(swap_failed(&paths), Some(("0.2.0".to_string(), 2)));
        assert_eq!(fs::read_to_string(paths.target()).unwrap(), "old");
        // This start's guard clears the state the failed swap wrote (it names a binary that is not this one).
        assert_eq!(on_start(&paths, &v("0.1.0")).unwrap(), Started::Continue);
        assert_eq!(State::load(&paths).installed, None);
        // Once the folder is writable again the next start swaps it in.
        assert_eq!(
            apply_pending(&paths, &v("0.1.0")).unwrap(),
            Applied::Swapped(paths.target())
        );
        assert_eq!(fs::read_to_string(paths.target()).unwrap(), "new");
        assert_eq!(swap_failed(&paths), None);
    }

    /// A `.prev` that still runs (a split agent, a second window) cannot be deleted on Windows: the swap sets it
    /// aside instead of failing every start.
    #[cfg(windows)]
    #[test]
    fn a_running_prev_is_set_aside_and_the_swap_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), "playergency-launcher.exe");
        fake_bin(&paths.target(), "cur");
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        fs::copy(format!(r"{system}\System32\PING.EXE"), paths.prev()).unwrap();
        let mut held = Command::new(paths.prev())
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            fs::remove_file(paths.prev()).is_err(),
            "a running image cannot be deleted"
        );
        let staged = dir.path().join("new.exe");
        fake_bin(&staged, "new");
        let swapped = platform::swap(&staged, &paths.target(), &paths.prev());
        let _ = held.kill();
        let _ = held.wait();
        swapped.unwrap();
        assert_eq!(fs::read_to_string(paths.target()).unwrap(), "new");
        assert_eq!(fs::read_to_string(paths.prev()).unwrap(), "cur");
        assert_eq!(aside_files(dir.path(), "playergency-launcher.exe").len(), 1);
        assert_eq!(sweep_aside(&paths), 1, "deleted once it no longer runs");
    }

    #[test]
    fn old_binaries_set_aside_are_swept_and_listed() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), "playergency-launcher");
        fake_bin(&paths.target(), "cur");
        fake_bin(&paths.prev(), "prev");
        let aside = free_name(&paths.prev());
        fake_bin(&aside, "older");
        let bad = dir.path().join("playergency-launcher.bad");
        fake_bin(&bad, "bad");
        fake_bin(&dir.path().join("other.prev.old-1"), "not ours");
        assert_ne!(free_name(&paths.prev()), paths.prev());
        assert_eq!(
            aside_files(dir.path(), "playergency-launcher"),
            vec![bad.clone(), aside.clone()]
        );
        assert_eq!(sweep_aside(&paths), 2);
        assert!(paths.target().is_file() && paths.prev().is_file());
        assert!(dir.path().join("other.prev.old-1").is_file());
    }

    #[test]
    fn the_health_mark_stops_the_count() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), "playergency-launcher");
        pending("0.2.0", "0.1.0").save(&paths).unwrap();
        assert_eq!(on_start(&paths, &v("0.2.0")).unwrap(), Started::Continue);
        // Another version's mark does nothing.
        mark_healthy(&paths, &v("0.1.0")).unwrap();
        assert!(!State::load(&paths).healthy);
        mark_healthy(&paths, &v("0.2.0")).unwrap();
        for _ in 0..5 {
            assert_eq!(on_start(&paths, &v("0.2.0")).unwrap(), Started::Continue);
        }
        let s = State::load(&paths);
        assert!(s.healthy);
        assert_eq!(s.failed_starts, 0);
    }

    #[test]
    fn staging_checks_size_and_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), "playergency-launcher");
        let ver = v("0.2.0");
        let part = part_path(&paths.staged(&ver));
        fs::create_dir_all(part.parent().unwrap()).unwrap();
        let body = b"binary";
        let sha: [u8; 32] = Sha256::digest(body).into();
        fs::write(&part, b"binarx").unwrap();
        assert!(matches!(
            finish_staging(&paths, &ver, 6, &sha),
            Err(InstallError::Checksum)
        ));
        assert!(!part.exists(), "a tampered download is deleted");
        fs::write(&part, b"bin").unwrap();
        assert!(matches!(
            finish_staging(&paths, &ver, 6, &sha),
            Err(InstallError::Size)
        ));
        fs::write(&part, body).unwrap();
        let staged = finish_staging(&paths, &ver, 6, &sha).unwrap();
        assert_eq!(fs::read(&staged.path).unwrap(), body);
    }

    #[cfg(unix)]
    #[test]
    fn preflight_needs_the_manifest_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake");
        // A test stand-in for a launcher binary.
        fs::write(
            &path,
            "#!/bin/sh\necho playergency-launcher 0.2.0 '(abc)'\n",
        )
        .unwrap();
        platform::make_executable(&path).unwrap();
        let staged = |s: &str| Staged {
            version: v(s),
            path: path.clone(),
            media_failed: Vec::new(),
        };
        preflight(&staged("0.2.0")).unwrap();
        assert!(preflight(&staged("0.2.1")).is_err());
        fs::write(&path, b"\x7fELF garbage").unwrap();
        assert!(preflight(&staged("0.2.0")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn state_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), "playergency-launcher");
        State::default().save(&paths).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&paths.state_file()), 0o600);
        assert_eq!(mode(&paths.update_dir()), 0o700);
    }
}
