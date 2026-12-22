//! The launcher's own updates in the app (stage 4 A): who updates this copy,
//! the worker thread that checks and installs, the start guard (rollback) and the restart.
//!
//! The worker owns the [`UpdateBackend`] and a small tokio runtime of its own; the shell sends it
//! [`Request`]s (as `Cmd::Update`) and feeds its [`Event`]s to the state. Nothing downloads or installs while a
//! game runs: the shell tells the worker ([`Request::GameRunning`]), a check that falls due meanwhile waits for
//! the game's end, and a running download pauses (resumed with a Range request afterwards).
//!
//! Self-completion (pgl_update::complete): once the shell is up, the worker makes this install what this version
//! requires – its data files, its install record, its one-off finishing steps – whatever updater installed it, and only
//! then prunes files no version names any more. It runs in the worker's thread (never in the way of the window or a
//! game start), waits while a game runs, and tries again later when the channel cannot serve a file yet.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pgl_core::Layout;
use pgl_update::backend::{PackageNotice, SelfUpdater, Sources};
use pgl_update::complete::{self, Finished, MediaReq, Step};
use pgl_update::http::{FetchError, Source, Token};
use pgl_update::install::{self, InstallError, Paths, Started};
use pgl_update::manifest::ManifestError;
use pgl_update::schedule::{self, Schedule};
use pgl_update::{
    Channel, Found, InstallKind, Mode, Offer, PublicKey, UpdateBackend, UpdateError, Version,
};

use crate::settings::AppSettings;

/// The first check after a start waits this long (the shell and the backend's own first work come first).
const START_DELAY: Duration = Duration::from_secs(8);
/// After a game ends, a check or a download it held back starts this much later (short in tests).
const AFTER_GAME: Duration = if cfg!(test) {
    Duration::from_millis(50)
} else {
    Duration::from_secs(5)
};

/// What the UI asks the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// „Sprawdź aktualizacje” (`manual`) or the schedule's own check.
    Check { manual: bool },
    /// „Aktualizuj”: download, check and swap in the offered version.
    Install,
    /// The player changed the mode or the channel.
    Prefs { mode: Mode, channel: Channel },
    /// A game started or ended (from the backend's `GameStarted` / `GameExited`).
    GameRunning(bool),
    /// The shell drew its first frame: the running version is healthy.
    Healthy,
    /// „Uruchom ponownie”: the shell quits and `main` starts the new binary in this process's place.
    Restart,
}

/// Why something failed, as the UI words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    /// No connection, a timeout, a server error.
    Network,
    /// The manifest's signature or content is not right: refused.
    Signature,
    /// The download does not match the manifest: refused and deleted.
    Checksum,
    /// The new version does not start on this machine: not installed.
    Preflight,
    /// No updater for this copy.
    NotAvailable,
    /// The Flatpak portal refused the update: the player denied its one-time question, or the session has no dialog
    /// to ask it in (Gaming Mode). A pull that fails after it was allowed is [`Fail::Network`].
    Portal,
    /// A file could not be written.
    Disk,
}

/// What the worker tells the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Who updates this copy and the channel in use (the first event).
    Kind {
        kind: InstallKind,
        channel: Channel,
    },
    Checking,
    UpToDate,
    Available {
        version: String,
        changelog_pl: String,
        changelog_en: String,
        size: u64,
    },
    /// The newest version rolled back here before: not offered again.
    KnownBad {
        version: String,
    },
    /// Too old to update directly: install the new version by hand.
    TooOld {
        latest: String,
    },
    Downloading {
        pct: u8,
    },
    /// A game started: the download waits for its end.
    Paused,
    /// Swapped in; it runs from the next start (`auto`: installed by „Automatycznie”, nobody asked).
    Installed {
        version: String,
        auto: bool,
    },
    Failed {
        fail: Fail,
        manual: bool,
    },
    /// The last update did not start twice and the previous version is back.
    RolledBack {
        bad: String,
        restored: String,
    },
    /// Self-completion placed data files (the packs' clips): the cards look for them again.
    MediaAdded,
    /// A readied update could not be swapped in at this start (a file held, a folder read-only); the next start
    /// tries again.
    SwapFailed {
        version: String,
    },
}

/// The shell's end of the worker.
#[derive(Clone)]
pub struct Handle {
    tx: async_channel::Sender<Request>,
    restart_exe: Option<PathBuf>,
    /// The worker's "a game runs" flag, which is also a running download's pause: set here at once, because the
    /// worker reads no requests while it downloads.
    game: Arc<AtomicBool>,
}

impl Handle {
    pub fn send(&self, req: Request) {
        let _ = self.tx.try_send(req);
    }

    /// A game started or ended: the flag first (a download in flight pauses at its next chunk), then the request
    /// (what was held back runs after the game).
    pub fn game_running(&self, running: bool) {
        self.game.store(running, Ordering::SeqCst);
        self.send(Request::GameRunning(running));
    }

    /// What „Uruchom ponownie” starts (`None`: this copy cannot restart itself into a new version).
    pub fn restart_exe(&self) -> Option<&Path> {
        self.restart_exe.as_deref()
    }
}

/// The version this build is: `PGL_VERSION` at build time (scripts/release.sh), else the crate's.
pub fn current_version() -> Option<Version> {
    crate::release_version().parse().ok()
}

#[cfg(not(windows))]
fn paths(layout: &Layout) -> Paths {
    Paths::new(layout.root().join("bin"), crate::EXE_NAME)
}

/// Windows: the installer puts the program where the player chose (by default
/// `%LOCALAPPDATA%\Programs\Playergency Launcher`) with its install record beside it, so the updater works in the
/// running program's own folder when a record is there; anything else keeps the data folder's `bin` (an unmanaged
/// copy: no record, no updates). The name carries `.exe`, as the swap and Steam need.
#[cfg(windows)]
fn paths(layout: &Layout) -> Paths {
    match installed_here() {
        Some(dir) => Paths::new(dir, crate::setup::plan::EXE),
        None => Paths::new(layout.root().join("bin"), crate::setup::plan::EXE),
    }
}

/// The running program's folder when it is an install (its record beside it).
#[cfg(windows)]
fn installed_here() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let dir = exe.parent()?;
    let named = exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(crate::setup::plan::EXE));
    (named && dir.join(crate::setup::plan::RECORD).is_file()).then(|| dir.to_path_buf())
}

/// The installed program the "Installed apps" entry names (Windows only; elsewhere `None`): Steam's shortcut starts it
/// and no copy of the launcher goes into the data folder beside it.
pub fn installed_program() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        crate::setup::sys::installed()
            .map(|i| i.dir.join(crate::setup::plan::EXE))
            .or_else(crate::testsplit::old_place_program)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The install record (`bin/install.toml`, written by scripts/install.sh): `kind` and `channel`.
fn record(layout: &Layout) -> Option<toml::Table> {
    let text = std::fs::read_to_string(paths(layout).record()).ok()?;
    toml::from_str(&text).ok()
}

/// Who updates this copy (pgl_update::channel::detect on the real machine).
pub fn detect_kind(layout: &Layout) -> InstallKind {
    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .unwrap_or_default();
    let own_bin = paths(layout).target();
    let own_bin = own_bin.canonicalize().unwrap_or(own_bin);
    let record = record(layout);
    let kind = record
        .as_ref()
        .and_then(|r| r.get("kind"))
        .and_then(|k| k.as_str());
    let env = |k: &str| std::env::var(k).ok();
    let exists = |p: &Path| p.exists();
    pgl_update::channel::detect(&pgl_update::channel::Probe {
        env: &env,
        exists: &exists,
        exe: &exe,
        own_bin: &own_bin,
        record_kind: kind,
    })
}

/// The channel: the player's choice, else the install record's, else stable.
pub fn channel(_layout: &Layout, _settings: &AppSettings) -> Channel {
    // The build's identity decides its channel (`pgl_core::identity`): the test build reads the
    // test channel only, production the stable channel only. A production build following the test channel would
    // swap a test build into production's place (and the test build would then take production's folder for its old
    // place). The saved choice and the record's channel of older versions are not read any more.
    identity_channel()
}

/// The channel this build's identity reads.
pub fn identity_channel() -> Channel {
    Channel::from_code(crate::IDENTITY.channel).unwrap_or_default()
}

/// The one-off finishing steps of this version's install (pgl_update::complete::Step), in order: a release that needs
/// its install changed once (a file moved, a layout renamed) adds an item here instead of changing the updater. Each is
/// idempotent and a no-op on a fresh install; its id is never reused.
const FINISHING_STEPS: &[Step] = &[
    // 1.0.0-test.11: the test build's own place (crate::testsplit; a no-op in production and on a fresh install).
    crate::testsplit::STEP,
];

/// The data files this version requires beside the program (media.toml's still and tile of each clip), only when the
/// folder the clips are read from is this install's own (`video::media_dir`: not a Flatpak or a package, whose files
/// their package brings, and not `PGL_MEDIA_DIR`'s rig or test folder).
fn media_requirements(paths: &Paths) -> Vec<MediaReq> {
    let read = crate::video::media_dir();
    if !read
        .as_deref()
        .is_some_and(|d| same_dir(d, &paths.media_dir()))
    {
        return Vec::new();
    }
    crate::library::packs::shipped_media_files()
        .iter()
        .filter_map(|(file, sha, size)| MediaReq::new(file, sha, *size))
        .collect()
}

/// Whether two folders are one (either may not exist yet: their parents are compared).
fn same_dir(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| {
        let parent = p.parent()?.canonicalize().ok()?;
        Some(parent.join(p.file_name()?))
    };
    canon(a).is_some_and(|a| Some(a) == canon(b))
}

/// The first thing a real start does (`main`, before any window): counts a new version's start and, after two
/// that never reached the shell, puts `.prev` back. Returns the binary to start in this process's place.
/// Only for our own install, and only when this start gets the data folder's lock (a second copy or the
/// split agent never counts).
pub fn on_start(layout: &Layout) -> Option<PathBuf> {
    if detect_kind(layout) != InstallKind::Own {
        return None;
    }
    let current = current_version()?;
    let _lock = layout.lock().ok()?;
    // A download readied last run ("Aktualizuj", "Automatycznie") is swapped in now, before any window, and the
    // new binary starts in this process's place (its own start is then counted below, in that process).
    match install::apply_pending(&paths(layout), &current) {
        Ok(install::Applied::Swapped(exe)) => {
            crate::diag::launcher_log_line(
                layout,
                &format!("update: the readied version replaces {current}"),
            );
            return Some(exe);
        }
        Ok(install::Applied::Nothing) => {}
        Ok(install::Applied::Dropped(why)) => crate::diag::launcher_log_line(
            layout,
            &format!("update: the readied update was dropped: {why}"),
        ),
        // Kept for the next start; the shell tells the player (Event::SwapFailed).
        Err(e) => crate::diag::launcher_log_line(layout, &format!("update: swap at start: {e}")),
    }
    match install::on_start(&paths(layout), &current) {
        Ok(Started::RolledBack { exe }) => {
            crate::diag::launcher_log_line(
                layout,
                &format!(
                    "update: {current} did not reach its shell twice; the previous version is back"
                ),
            );
            Some(exe)
        }
        Ok(Started::Continue) => None,
        Ok(Started::Unreadable(note)) => {
            crate::diag::launcher_log_line(layout, &format!("update: start guard: {note}"));
            None
        }
        // A GUI build on Windows has no console: the launcher's log.
        Err(e) => {
            crate::diag::launcher_log_line(layout, &format!("update: start guard: {e}"));
            None
        }
    }
}

static RESTART: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Asks `main` to start `exe` once the app has quit.
pub fn request_restart(exe: &Path) {
    if let Ok(mut r) = RESTART.lock() {
        *r = Some(exe.to_path_buf());
    }
}

/// What [`request_restart`] asked for.
pub fn take_restart() -> Option<PathBuf> {
    RESTART.lock().ok().and_then(|mut r| r.take())
}

/// Each channel's update source (pgl_update::update_host: stable on GitHub Releases, a private channel only where the build names its folder) and the read
/// token, `<data>/update-token` (0600, written by install.sh; a missing file means no token), which goes only to a
/// private host. `update_url` in config.toml reads every channel from that one private folder instead (a mirror, the
/// rig), with `update_token_file`.
fn sources(layout: &Layout) -> Option<Sources> {
    let config: Option<toml::Table> = std::fs::read_to_string(layout.config_file())
        .ok()
        .and_then(|t| toml::from_str(&t).ok());
    let get = |k: &str| {
        config
            .as_ref()
            .and_then(|c| c.get(k))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    let token_file = get("update_token_file")
        .map(PathBuf::from)
        .unwrap_or_else(|| layout.root().join("update-token"));
    let token = std::fs::read_to_string(token_file)
        .ok()
        .and_then(Token::new);
    let ua = pgl_core::net::user_agent();
    if let Some(url) = get("update_url") {
        let host = pgl_update::UpdateHost::private(&url);
        return Some(Sources::all(Source::open(&host, token, &ua, false)?));
    }
    let mut out = Vec::new();
    for channel in [Channel::Stable, Channel::Test] {
        // A channel this build has no host for (a public build's test channel) simply cannot check.
        let Some(host) = pgl_update::update_host(channel) else {
            continue;
        };
        out.push((channel, Source::open(&host, token.clone(), &ua, false)?));
    }
    Some(Sources::per_channel(out))
}

/// How often the Flatpak's update worker reads the portal monitor's word.
const PORTAL_LOOK: Duration = Duration::from_secs(300);

/// The backend for this copy; `None` for an unmanaged one (and when the build's key or version is unusable).
fn backend(layout: &Layout, kind: InstallKind) -> Option<Box<dyn UpdateBackend>> {
    let own = || -> Option<SelfUpdater> {
        Some(SelfUpdater {
            sources: sources(layout)?,
            paths: paths(layout),
            key: PublicKey::parse(pgl_update::pubkey_text()).ok()?,
            current: current_version()?,
        })
    };
    match kind {
        InstallKind::Own => Some(Box::new(own()?)),
        InstallKind::Package => Some(Box::new(PackageNotice(own()?))),
        #[cfg(target_os = "linux")]
        InstallKind::Flatpak => Some(Box::new(crate::flatpak_portal::Portal::new(
            current_version()?,
        ))),
        // No Flatpak outside Linux.
        #[cfg(not(target_os = "linux"))]
        InstallKind::Flatpak => None,
        InstallKind::Unmanaged => None,
    }
}

/// Starts the worker for the real launcher (not a demo, not the dev build: they get no handle).
pub fn spawn(layout: &Layout, settings: &AppSettings) -> (Handle, async_channel::Receiver<Event>) {
    let kind = detect_kind(layout);
    let backend = backend(layout, kind);
    let restart_exe = backend.as_ref().and_then(|b| b.restart_exe());
    let channel = channel(layout, settings);
    let (req_tx, req_rx) = async_channel::unbounded();
    let (ev_tx, ev_rx) = async_channel::unbounded();
    let game = Arc::new(AtomicBool::new(false));
    let media = if kind == InstallKind::Own {
        media_requirements(&paths(layout))
    } else {
        Vec::new()
    };
    let worker = Worker {
        layout: layout.clone(),
        backend,
        kind,
        paths: paths(layout),
        media,
        steps: FINISHING_STEPS,
        pruned: false,
        mode: settings.update_mode,
        channel,
        rx: req_rx,
        tx: ev_tx,
        game: game.clone(),
    };
    let spawned = std::thread::Builder::new()
        .name("pgl-update".into())
        .spawn(move || worker.run());
    if let Err(e) = spawned {
        eprintln!("update: worker thread: {e}");
    }
    (
        Handle {
            tx: req_tx,
            restart_exe,
            game,
        },
        ev_rx,
    )
}

struct Worker {
    /// For `logs/launcher.log` (what the updater did, never a token).
    layout: Layout,
    backend: Option<Box<dyn UpdateBackend>>,
    kind: InstallKind,
    paths: Paths,
    /// The data files this version requires in its own media folder (empty: none of its own).
    media: Vec<MediaReq>,
    steps: &'static [Step],
    /// This run's self-completion pruned the media folder already.
    pruned: bool,
    mode: Mode,
    channel: Channel,
    rx: async_channel::Receiver<Request>,
    tx: async_channel::Sender<Event>,
    /// Set while a game runs: also the download's pause flag.
    game: Arc<AtomicBool>,
}

/// What the worker holds back until a game ends.
#[derive(Default)]
struct Owed {
    check: bool,
    install: bool,
    /// Self-completion fell due (or was paused) while a game ran.
    complete: bool,
}

/// What woke the worker.
enum Wake {
    Req(Request),
    /// The schedule's own check.
    Check,
    /// Self-completion is due.
    Finish,
}

/// How a self-completion round ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Finish {
    /// Everything this version requires is in place.
    Complete,
    /// Something is still missing or failed: tried again later.
    Retry,
    /// A game started.
    Paused,
}

/// The channel file of this platform is not there (404 or 410: GitHub's answer for a missing asset): the channel has
/// no release for this platform yet. Every other status, a refused signature or a cut connection stays a failure.
fn no_release(e: &UpdateError) -> bool {
    matches!(e, UpdateError::Fetch(FetchError::Status(404 | 410)))
}

fn fail_of(e: &UpdateError) -> Fail {
    match e {
        UpdateError::NotAvailable | UpdateError::NotInstallable => Fail::NotAvailable,
        UpdateError::Manifest(ManifestError::Malformed(_) | ManifestError::Signature) => {
            Fail::Signature
        }
        UpdateError::Manifest(_) => Fail::Signature,
        UpdateError::Fetch(FetchError::Io(_)) => Fail::Disk,
        UpdateError::Fetch(FetchError::TooLarge) => Fail::Checksum,
        UpdateError::Fetch(_) => Fail::Network,
        UpdateError::Install(InstallError::Checksum | InstallError::Size) => Fail::Checksum,
        UpdateError::Install(InstallError::Preflight(_)) => Fail::Preflight,
        UpdateError::Install(InstallError::Io(_)) => Fail::Disk,
        UpdateError::Portal(_) => Fail::Portal,
    }
}

/// The shell is up: the running version `v` marked healthy; `false` when the mark could not be written (logged).
fn mark_healthy(layout: &Layout, paths: &Paths, v: &Version) -> bool {
    let log = |text: String| crate::diag::launcher_log_line(layout, &format!("update: {text}"));
    let marked = install::mark_healthy(paths, v);
    if let Err(e) = &marked {
        log(format!("health mark: {e}"));
    }
    // Windows: "Installed apps" shows the version that runs now, also after a self-update.
    #[cfg(windows)]
    if let Some(dir) = paths.target().parent()
        && let Err(e) = crate::setup::sys::refresh_entry(dir, &v.to_string())
    {
        log(format!("installed apps entry: {e}"));
    }
    marked.is_ok()
}

impl Worker {
    fn send(&self, e: Event) {
        let _ = self.tx.try_send(e);
    }

    fn log(&self, text: &str) {
        crate::diag::launcher_log_line(&self.layout, &format!("update: {text}"));
    }

    fn run(self) {
        // Which copy this is and who updates it: the Windows install check reads this line.
        #[cfg(windows)]
        self.log(&format!(
            "{:?} install, channel {}, program {}",
            self.kind,
            self.channel.code(),
            self.paths.target().display()
        ));
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("update: runtime: {e}");
                return;
            }
        };
        rt.block_on(async move {
            self.send(Event::Kind {
                kind: self.kind,
                channel: self.channel,
            });
            if self.kind == InstallKind::Own
                && let Some(((bad, restored), err)) = install::take_rollback_notice(&self.paths)
            {
                if let Some(e) = err {
                    self.log(&format!("rollback notice: could not clear it: {e}"));
                }
                self.send(Event::RolledBack { bad, restored });
            }
            if self.kind == InstallKind::Own
                && let Some((version, starts)) = install::swap_failed(&self.paths)
            {
                self.log(&format!(
                    "{version} is readied but its swap failed at {starts} start(s); tried again at the next"
                ));
                self.send(Event::SwapFailed { version });
            }
            self.work().await;
        });
    }

    /// [`Worker::serve`], with the health mark written the moment the shell says so: `serve` reads no request while it
    /// checks or downloads, and a mark that waited for that would count a good version's quick quits as starts that
    /// never reached the shell.
    async fn work(mut self) {
        let (tx, rx) = async_channel::unbounded();
        let requests = std::mem::replace(&mut self.rx, rx);
        let own = (self.kind == InstallKind::Own)
            .then(current_version)
            .flatten();
        let (layout, paths) = (self.layout.clone(), self.paths.clone());
        let pass_on = async move {
            while let Ok(r) = requests.recv().await {
                if matches!(r, Request::Healthy)
                    && let Some(v) = &own
                    && !mark_healthy(&layout, &paths, v)
                {
                    continue;
                }
                if tx.send(r).await.is_err() {
                    return;
                }
            }
        };
        tokio::join!(pass_on, self.serve());
    }

    async fn serve(&mut self) {
        let never = || tokio::time::Instant::now() + Duration::from_secs(365 * 24 * 3600);
        let soon = |d: Duration| tokio::time::Instant::now() + d;
        let mut schedule = Schedule::default();
        let mut next = if self.backend.is_some() && self.mode != Mode::Manual {
            soon(START_DELAY)
        } else {
            never()
        };
        let mut offer: Option<Offer> = None;
        let mut owed = Owed::default();
        // The version swapped in this run: the channel offers it until the next start, but it is not installed again.
        let mut readied: Option<String> = None;
        // A channel with no release for this platform yet said so once this run (see `no_release`).
        let mut no_release_said = false;
        // Self-completion: due once the shell is up (the health mark first), then again on its own backoff while
        // something is missing.
        let mut finish_at = never();
        let mut finish_schedule = Schedule::default();
        loop {
            let wake = tokio::select! {
                r = self.rx.recv() => match r {
                    Ok(r) => Wake::Req(r),
                    Err(_) => return,
                },
                _ = tokio::time::sleep_until(next) => Wake::Check,
                _ = tokio::time::sleep_until(finish_at) => Wake::Finish,
            };
            let req = match wake {
                Wake::Req(r) => Some(r),
                Wake::Check => None,
                Wake::Finish => {
                    finish_at = never();
                    if self.game.load(Ordering::SeqCst) {
                        owed.complete = true;
                        continue;
                    }
                    match self.finish().await {
                        Finish::Complete => {}
                        Finish::Retry => finish_at = soon(finish_schedule.failed()),
                        Finish::Paused => owed.complete = true,
                    }
                    continue;
                }
            };
            let (check, manual, install) = match req {
                None => {
                    next = never();
                    if self.mode == Mode::Manual {
                        continue;
                    }
                    if self.game.load(Ordering::SeqCst) {
                        owed.check = true;
                        continue;
                    }
                    (true, false, false)
                }
                Some(Request::Check { manual }) => (true, manual, false),
                Some(Request::Install) => (false, false, true),
                Some(Request::Prefs { mode, channel }) => {
                    let changed = channel != self.channel;
                    self.mode = mode;
                    self.channel = channel;
                    if changed {
                        offer = None;
                    }
                    next = if self.mode == Mode::Manual || self.backend.is_none() {
                        never()
                    } else if changed {
                        soon(Duration::from_secs(1))
                    } else {
                        next.min(soon(schedule::EVERY))
                    };
                    continue;
                }
                Some(Request::GameRunning(running)) => {
                    self.game.store(running, Ordering::SeqCst);
                    if !running && std::mem::take(&mut owed.complete) {
                        finish_at = soon(AFTER_GAME);
                    }
                    if !running && (owed.check || owed.install) {
                        let (c, i) = (owed.check, owed.install);
                        (owed.check, owed.install) = (false, false);
                        tokio::time::sleep(AFTER_GAME).await;
                        if self.game.load(Ordering::SeqCst) {
                            (owed.check, owed.install) = (c, i);
                            continue;
                        }
                        (c && !i, false, i)
                    } else {
                        continue;
                    }
                }
                Some(Request::Healthy) => {
                    // Marked already ([`Worker::work`]): this version now makes its install complete (then prunes).
                    if self.kind == InstallKind::Own && current_version().is_some() {
                        finish_at = soon(Duration::ZERO);
                    }
                    continue;
                }
                // The shell's own work.
                Some(Request::Restart) => continue,
            };
            let Some(backend) = self.backend.as_deref() else {
                if manual {
                    self.send(Event::Failed {
                        fail: Fail::NotAvailable,
                        manual,
                    });
                }
                continue;
            };
            if check {
                if self.game.load(Ordering::SeqCst) && !manual {
                    owed.check = true;
                    continue;
                }
                self.send(Event::Checking);
                match backend.check(self.channel).await {
                    Ok(found) => {
                        // The Flatpak's check only reads what the portal's update monitor said (no request of
                        // ours), so it looks again every few minutes; ours fetches the manifest every 6 h.
                        next = soon(if self.kind == InstallKind::Flatpak {
                            schedule.succeeded().min(PORTAL_LOOK)
                        } else {
                            schedule.succeeded()
                        });
                        offer = None;
                        match found {
                            Found::UpToDate => self.send(Event::UpToDate),
                            Found::KnownBad(v) => self.send(Event::KnownBad {
                                version: v.to_string(),
                            }),
                            Found::TooOld { latest, .. } => self.send(Event::TooOld {
                                latest: latest.to_string(),
                            }),
                            Found::Available(o) if readied == Some(o.version.to_string()) => {
                                self.send(Event::Installed {
                                    version: o.version.to_string(),
                                    auto: true,
                                });
                            }
                            Found::Available(o) => {
                                self.log(&format!(
                                    "{} offered on {}",
                                    o.version,
                                    self.channel.code()
                                ));
                                self.send(Event::Available {
                                    version: o.version.to_string(),
                                    changelog_pl: o.changelog.pl.clone(),
                                    changelog_en: o.changelog.en.clone(),
                                    size: o.size,
                                });
                                let auto = self.mode == Mode::Auto && backend.can_install();
                                offer = Some(o);
                                if auto {
                                    owed.install =
                                        !self.install(backend, &offer, true, &mut readied).await;
                                }
                            }
                        }
                    }
                    Err(e) if no_release(&e) => {
                        // The channel has no file for this platform (404): nothing to update to, not a failure.
                        // A release may ship Linux only: a Windows install made from a privately handed setup
                        // then reads no stable-windows-x86_64.json until a later release lists it. Up to date, one
                        // log line per run, the normal 6 h rhythm.
                        if !std::mem::replace(&mut no_release_said, true) {
                            self.log(&format!(
                                "check ({}): no release for {} on this channel yet ({e})",
                                self.channel.code(),
                                pgl_update::TARGET
                            ));
                        }
                        next = soon(schedule.succeeded());
                        offer = None;
                        self.send(Event::UpToDate);
                    }
                    Err(e) => {
                        self.log(&format!("check ({}): {e}", self.channel.code()));
                        let fail = fail_of(&e);
                        next = soon(schedule.failed());
                        self.send(Event::Failed { fail, manual });
                    }
                }
            }
            if install {
                let auto = self.mode == Mode::Auto;
                owed.install = !self.install(backend, &offer, auto, &mut readied).await;
            }
        }
    }

    /// One round of self-completion (after the health mark): the install record, the finishing steps not yet marked,
    /// the required data files (from the channel's signed manifest when any is missing), the marker, then the prune of
    /// files this version does not name. Every failure is logged.
    async fn finish(&mut self) -> Finish {
        let Some(current) = current_version() else {
            return Finish::Complete;
        };
        let mut finished = Finished::load(&self.paths);
        if finished.version != current.to_string() {
            finished.version = current.to_string();
            finished.complete = false;
        }
        match complete::fix_record(&self.paths, &current) {
            Ok(true) => self.log(&format!("install record now names {current}")),
            Ok(false) => {}
            Err(e) => self.log(&format!("install record: {e}")),
        }
        let failed = complete::run_steps(&self.paths, &mut finished, self.steps);
        for (id, e) in &failed {
            self.log(&format!("finishing step {id}: {e}"));
        }
        let mut done = failed.is_empty();
        if !complete::missing_media(&self.paths, &self.media).is_empty() {
            let got = match self.backend.as_deref() {
                Some(b) => b.complete(self.channel, &self.media, &self.game).await,
                None => Err(UpdateError::NotAvailable),
            };
            match got {
                Ok(c) => {
                    if !c.fetched.is_empty() {
                        self.log(&format!(
                            "media: {} files this version ships were missing and are in place now",
                            c.fetched.len()
                        ));
                        crate::video::media_changed();
                        self.send(Event::MediaAdded);
                    }
                    for e in &c.errors {
                        self.log(&format!("media: {e}"));
                    }
                    if !c.complete() {
                        self.log(&format!(
                            "media: still missing (tried again later): {}",
                            c.missing.join(", ")
                        ));
                        done = false;
                    }
                }
                Err(e) if e.is_pause() => return Finish::Paused,
                Err(e) => {
                    self.log(&format!(
                        "media: the files this version ships could not be fetched ({}): {e}",
                        self.channel.code()
                    ));
                    done = false;
                }
            }
        }
        finished.complete = done;
        if let Err(e) = finished.save(&self.paths) {
            self.log(&format!("completion marker: {e}"));
        }
        // The data files this version does not require (an older version's), once per run (a later round must not
        // remove what an update readied meanwhile for the next version); never everything when its list is empty (no
        // media folder of its own, or media.toml unreadable), and a kept file's unfinished download stays.
        if !std::mem::replace(&mut self.pruned, true) && !self.media.is_empty() {
            let keep: Vec<&str> = self.media.iter().map(|m| m.file.as_str()).collect();
            let n = install::prune_media(&self.paths, &keep);
            if n > 0 {
                self.log(&format!("media: {n} files no longer shipped removed"));
            }
        }
        if done {
            Finish::Complete
        } else {
            Finish::Retry
        }
    }

    /// Downloads and swaps in `offer` (then `readied`). Returns false when a game paused it (to be resumed after it).
    async fn install(
        &self,
        backend: &dyn UpdateBackend,
        offer: &Option<Offer>,
        auto: bool,
        readied: &mut Option<String>,
    ) -> bool {
        let Some(offer) = offer else {
            return true;
        };
        if self.game.load(Ordering::SeqCst) {
            self.send(Event::Paused);
            return false;
        }
        let last = Mutex::new(u8::MAX);
        let tx = self.tx.clone();
        let progress = move |done: u64, all: u64| {
            let pct = (done.saturating_mul(100) / all.max(1)).min(100) as u8;
            if let Ok(mut l) = last.lock()
                && *l != pct
            {
                *l = pct;
                let _ = tx.try_send(Event::Downloading { pct });
            }
        };
        let staged = match backend.download(offer, &self.game, &progress).await {
            Ok(s) => {
                for f in &s.media_failed {
                    self.log(&format!("clip with {}: {f}", offer.version));
                }
                s
            }
            Err(e) if e.is_pause() => {
                self.send(Event::Paused);
                return false;
            }
            Err(e) => {
                self.log(&format!("download of {}: {e}", offer.version));
                self.send(Event::Failed {
                    fail: fail_of(&e),
                    manual: !auto,
                });
                return true;
            }
        };
        match backend.install(&staged) {
            Ok(()) => {
                self.log(&format!(
                    "{} installed (runs from the next start)",
                    offer.version
                ));
                *readied = Some(offer.version.to_string());
                self.send(Event::Installed {
                    version: offer.version.to_string(),
                    auto,
                })
            }
            Err(e) => {
                self.log(&format!("install of {}: {e}", offer.version));
                self.send(Event::Failed {
                    fail: fail_of(&e),
                    manual: !auto,
                });
            }
        }
        true
    }
}

/// Where the worker stands, as the Aktualizacje screen says it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading(u8),
    Paused,
    Installed,
    Failed(Fail),
    KnownBad(String),
    TooOld(String),
}

/// The offered version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferView {
    pub version: String,
    pub changelog_pl: String,
    pub changelog_en: String,
}

/// A message about updates waiting for a quiet moment (Home, no other message, no game).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    /// „Dostępna nowa wersja X” (mode „Pytaj”).
    Offer,
    /// „Aktualizuj” finished: restart now?
    Ready,
    /// „Aktualizuj” of a Flatpak that the portal did not deploy ([`Fail::Portal`]): the way on, at once (the
    /// status line alone sits in Ustawienia, away from Home's offer where it was pressed).
    PortalRefused,
    RolledBack {
        bad: String,
        restored: String,
    },
    /// The readied version did not go in at this start.
    SwapFailed {
        version: String,
    },
}

/// The updates part of the app's state (pure).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpdateView {
    /// Who updates this copy; `None` while the worker has not spoken, and always without a worker (a demo,
    /// the dev build).
    pub kind: Option<InstallKind>,
    pub mode: Mode,
    pub channel: Channel,
    /// The player's own choice of channel (saved); `None` follows the install record.
    pub channel_choice: Option<Channel>,
    pub status: Status,
    pub offer: Option<OfferView>,
    /// A version swapped in this run (runs from the next start).
    pub installed: Option<String>,
    pub prompt: Option<Prompt>,
    /// The offer the player answered „Później” this run: not offered again until another version appears.
    pub postponed: Option<String>,
}

impl UpdateView {
    pub fn new(settings: &AppSettings) -> UpdateView {
        UpdateView {
            mode: settings.update_mode,
            channel: identity_channel(),
            channel_choice: settings.update_channel,
            ..Default::default()
        }
    }

    /// Whether this copy installs updates itself (a Flatpak through the portal, in Gaming Mode too: neither SteamOS
    /// nor Bazzite updates Flatpaks by itself; the portal asks once, „Zezwól”).
    pub fn can_install(&self) -> bool {
        matches!(self.kind, Some(InstallKind::Own | InstallKind::Flatpak))
    }

    /// Whether the screen's button can check now.
    pub fn can_check(&self) -> bool {
        matches!(
            self.kind,
            Some(InstallKind::Own | InstallKind::Package | InstallKind::Flatpak)
        ) && !matches!(
            self.status,
            Status::Checking | Status::Downloading(_) | Status::Installed
        )
    }

    /// Takes the worker's word. Returns whether a toast should say an automatic install happened.
    pub fn on_event(&mut self, event: Event) -> Option<String> {
        match event {
            Event::Kind { kind, channel } => {
                self.kind = Some(kind);
                if self.channel_choice.is_none() {
                    self.channel = channel;
                }
            }
            Event::Checking => self.status = Status::Checking,
            Event::UpToDate => {
                self.status = Status::UpToDate;
                self.offer = None;
            }
            Event::Available {
                version,
                changelog_pl,
                changelog_en,
                ..
            } => {
                let fresh = self.postponed.as_deref() != Some(&version)
                    && self.offer.as_ref().map(|o| &o.version) != Some(&version);
                self.status = Status::Available;
                self.offer = Some(OfferView {
                    version,
                    changelog_pl,
                    changelog_en,
                });
                // „Pytaj” offers it once per version and run; „Automatycznie” installs without a word;
                // „Tylko ręcznie” only shows it on the screen. A package only tells.
                if fresh
                    && self.mode == Mode::Ask
                    && matches!(
                        self.kind,
                        Some(InstallKind::Own | InstallKind::Package | InstallKind::Flatpak)
                    )
                    && self.installed.is_none()
                {
                    self.prompt = Some(Prompt::Offer);
                }
            }
            Event::KnownBad { version } => self.status = Status::KnownBad(version),
            Event::TooOld { latest } => self.status = Status::TooOld(latest),
            Event::Downloading { pct } => self.status = Status::Downloading(pct),
            Event::Paused => self.status = Status::Paused,
            Event::Installed { version, auto } => {
                self.status = Status::Installed;
                // Said already (a later check found the readied version again): the status only.
                if self.installed.replace(version.clone()).as_ref() == Some(&version) {
                    return None;
                }
                if self.prompt == Some(Prompt::Offer) {
                    self.prompt = None;
                }
                if auto {
                    return Some(version);
                }
                self.prompt = Some(Prompt::Ready);
            }
            Event::Failed { fail, manual } => {
                self.status = Status::Failed(fail);
                if fail == Fail::Portal && manual {
                    self.prompt = Some(Prompt::PortalRefused);
                }
            }
            Event::RolledBack { bad, restored } => {
                self.prompt = Some(Prompt::RolledBack { bad, restored });
            }
            Event::SwapFailed { version } => {
                self.prompt = Some(Prompt::SwapFailed { version });
            }
            // The clips' own refresh (video::media_changed); nothing to show here.
            Event::MediaAdded => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn available(v: &str) -> Event {
        Event::Available {
            version: v.into(),
            changelog_pl: "Nowe".into(),
            changelog_en: "New".into(),
            size: 10,
        }
    }

    fn own(mode: Mode) -> UpdateView {
        let mut u = UpdateView {
            mode,
            ..Default::default()
        };
        u.on_event(Event::Kind {
            kind: InstallKind::Own,
            channel: Channel::Test,
        });
        u
    }

    #[test]
    fn a_flatpak_installs_through_the_portal_in_gaming_mode_too() {
        // Neither SteamOS nor Bazzite updates Flatpaks by itself: „Pytaj” offers it and „Aktualizuj” goes to the
        // portal wherever the launcher runs; a refused or impossible portal update says the way on.
        let mut u = UpdateView {
            mode: Mode::Ask,
            ..Default::default()
        };
        u.on_event(Event::Kind {
            kind: InstallKind::Flatpak,
            channel: Channel::Stable,
        });
        u.on_event(available("0.2.0"));
        assert!(u.can_install());
        assert_eq!(u.prompt, Some(Prompt::Offer));
        assert_eq!(
            fail_of(&UpdateError::Portal("No portal support found".into())),
            Fail::Portal
        );
        // Gaming Mode's sessions have no Access dialog for the portal's one-time question: „Aktualizuj” fails, and
        // the player is told the way on at once.
        u.prompt = None;
        u.on_event(Event::Failed {
            fail: Fail::Portal,
            manual: true,
        });
        assert_eq!(u.status, Status::Failed(Fail::Portal));
        assert_eq!(u.prompt, Some(Prompt::PortalRefused));
    }

    #[test]
    fn ask_offers_once_per_version() {
        let mut u = own(Mode::Ask);
        assert_eq!(u.channel, Channel::Test, "the install record's channel");
        u.on_event(available("0.2.0"));
        assert_eq!(u.prompt, Some(Prompt::Offer));
        // „Później”.
        u.prompt = None;
        u.postponed = Some("0.2.0".into());
        u.on_event(available("0.2.0"));
        assert_eq!(u.prompt, None);
        u.on_event(available("0.2.1"));
        assert_eq!(u.prompt, Some(Prompt::Offer));
    }

    #[test]
    fn auto_and_manual_never_ask() {
        for mode in [Mode::Auto, Mode::Manual] {
            let mut u = own(mode);
            u.on_event(available("0.2.0"));
            assert_eq!(u.prompt, None, "{mode:?}");
            assert_eq!(u.status, Status::Available);
        }
        let mut u = own(Mode::Auto);
        assert_eq!(
            u.on_event(Event::Installed {
                version: "0.2.0".into(),
                auto: true
            }),
            Some("0.2.0".into())
        );
        assert_eq!(u.prompt, None);
        assert!(!u.can_check());
    }

    #[test]
    fn a_failed_swap_is_told_on_home() {
        let mut u = own(Mode::Auto);
        u.on_event(Event::SwapFailed {
            version: "0.2.0".into(),
        });
        assert_eq!(
            u.prompt,
            Some(Prompt::SwapFailed {
                version: "0.2.0".into()
            })
        );
    }

    #[test]
    fn asked_install_offers_the_restart() {
        let mut u = own(Mode::Ask);
        u.on_event(available("0.2.0"));
        u.on_event(Event::Downloading { pct: 40 });
        assert_eq!(u.status, Status::Downloading(40));
        u.on_event(Event::Installed {
            version: "0.2.0".into(),
            auto: false,
        });
        assert_eq!(u.prompt, Some(Prompt::Ready));
        assert_eq!(u.installed.as_deref(), Some("0.2.0"));
    }

    #[test]
    fn the_players_channel_wins_and_unmanaged_cannot_check() {
        let mut u = UpdateView {
            channel_choice: Some(Channel::Stable),
            ..Default::default()
        };
        assert!(!u.can_check(), "no worker yet");
        u.on_event(Event::Kind {
            kind: InstallKind::Unmanaged,
            channel: Channel::Test,
        });
        assert_eq!(u.channel, Channel::Stable);
        assert!(!u.can_check());
        // A Flatpak can ask (and hears "not yet"); a package is told, never asked to install.
        u.on_event(Event::Kind {
            kind: InstallKind::Package,
            channel: Channel::Stable,
        });
        assert!(u.can_check() && !u.can_install());
    }

    /// A backend whose download takes a while and stops at its pause flag, as the real one does per chunk.
    struct Slow {
        installed: Arc<AtomicBool>,
    }

    impl UpdateBackend for Slow {
        fn kind(&self) -> InstallKind {
            InstallKind::Own
        }
        fn can_install(&self) -> bool {
            true
        }
        fn check(
            &self,
            _: Channel,
        ) -> pgl_update::backend::BoxFuture<'_, Result<Found, UpdateError>> {
            Box::pin(async {
                Ok(Found::Available(Offer {
                    channel: "test".into(),
                    version: "0.2.0".parse().unwrap(),
                    url: "https://u.example/b".into(),
                    sha256: [0; 32],
                    size: 100,
                    media: Vec::new(),
                    changelog: pgl_update::manifest::Changelog {
                        pl: "x".into(),
                        en: "x".into(),
                    },
                }))
            })
        }
        fn download<'a>(
            &'a self,
            offer: &'a Offer,
            pause: &'a AtomicBool,
            progress: &'a pgl_update::backend::ProgressFn<'a>,
        ) -> pgl_update::backend::BoxFuture<'a, Result<pgl_update::install::Staged, UpdateError>>
        {
            Box::pin(async move {
                for i in 0..100u64 {
                    progress(i, 100);
                    if pause.load(Ordering::SeqCst) {
                        return Err(UpdateError::Fetch(FetchError::Paused));
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Ok(pgl_update::install::Staged {
                    version: offer.version.clone(),
                    path: PathBuf::from("/nonexistent"),
                    media_failed: Vec::new(),
                })
            })
        }
        fn install(&self, _: &pgl_update::install::Staged) -> Result<(), UpdateError> {
            self.installed.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn restart_exe(&self) -> Option<PathBuf> {
            None
        }
    }

    /// A game started while the download runs: the download pauses at once (the worker reads no requests
    /// meanwhile, so the shell's flag is what stops it), nothing is installed, and it resumes after the game.
    #[test]
    fn a_game_pauses_a_running_download() {
        let dir = tempfile::tempdir().unwrap();
        let installed = Arc::new(AtomicBool::new(false));
        let (req_tx, req_rx) = async_channel::unbounded();
        let (ev_tx, ev_rx) = async_channel::unbounded();
        let game = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            layout: Layout::new(dir.path()),
            backend: Some(Box::new(Slow {
                installed: installed.clone(),
            })),
            kind: InstallKind::Own,
            paths: Paths::new(dir.path().join("bin"), "playergency-launcher"),
            media: Vec::new(),
            steps: &[],
            pruned: false,
            mode: Mode::Manual,
            channel: Channel::Test,
            rx: req_rx,
            tx: ev_tx,
            game: game.clone(),
        };
        let thread = std::thread::spawn(move || worker.run());
        let handle = Handle {
            tx: req_tx,
            restart_exe: None,
            game,
        };
        let next = || {
            ev_rx
                .recv_blocking()
                .unwrap_or_else(|_| panic!("the worker ended"))
        };
        let until = |want: &dyn Fn(&Event) -> bool| loop {
            let e = next();
            if want(&e) {
                return e;
            }
        };
        handle.send(Request::Check { manual: true });
        until(&|e| matches!(e, Event::Available { .. }));
        handle.send(Request::Install);
        until(&|e| matches!(e, Event::Downloading { pct } if *pct >= 10));
        handle.game_running(true);
        until(&|e| matches!(e, Event::Paused));
        assert!(
            !installed.load(Ordering::SeqCst),
            "never installed under a game"
        );
        handle.game_running(false);
        let done = until(&|e| matches!(e, Event::Installed { .. } | Event::Failed { .. }));
        assert_eq!(
            done,
            Event::Installed {
                version: "0.2.0".into(),
                auto: false
            }
        );
        assert!(installed.load(Ordering::SeqCst));
        drop(handle);
        thread.join().unwrap();
    }

    /// The first frame of a new version comes while the start's own check already downloads the next one (a slow start,
    /// „Automatycznie”): the health mark is written at once, not after the download. Two quick quits during it must
    /// not count as two starts that never reached the shell, which would roll a good version back.
    #[tokio::test(start_paused = true)]
    async fn the_health_mark_does_not_wait_for_a_download() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("bin"), "playergency-launcher");
        let state = install::State {
            installed: current_version().map(|v| v.to_string()),
            failed_starts: 1,
            ..install::State::default()
        };
        state.save(&paths).unwrap();
        let (req_tx, req_rx) = async_channel::unbounded();
        let (ev_tx, ev_rx) = async_channel::unbounded();
        let worker = Worker {
            layout: Layout::new(dir.path()),
            backend: Some(Box::new(Slow {
                installed: Arc::new(AtomicBool::new(false)),
            })),
            kind: InstallKind::Own,
            paths: paths.clone(),
            media: Vec::new(),
            steps: &[],
            pruned: false,
            mode: Mode::Auto,
            channel: Channel::Test,
            rx: req_rx,
            tx: ev_tx,
            game: Arc::new(AtomicBool::new(false)),
        };
        let until = async |least: u8| loop {
            match ev_rx.recv().await.unwrap() {
                Event::Downloading { pct } if pct >= least => return,
                _ => {}
            }
        };
        tokio::join!(worker.work(), async {
            until(10).await;
            req_tx.send(Request::Healthy).await.unwrap();
            until(50).await;
            let now = install::State::load(&paths);
            assert!(now.healthy && now.failed_starts == 0, "{now:?}");
            // Its other half, the install completed, still comes in its turn.
            while !matches!(ev_rx.recv().await.unwrap(), Event::Installed { .. }) {}
            while !Finished::load(&paths).complete {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            req_tx.close();
        });
    }

    /// „Automatycznie”: the version it readied is still the channel's newest at the next check (it runs only from the
    /// next start). It is not fetched, swapped in or announced again; the screen still says it is installed.
    #[test]
    fn a_readied_update_is_not_installed_again_at_the_next_check() {
        let dir = tempfile::tempdir().unwrap();
        let (req_tx, req_rx) = async_channel::unbounded();
        let (ev_tx, ev_rx) = async_channel::unbounded();
        let game = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            layout: Layout::new(dir.path()),
            backend: Some(Box::new(Slow {
                installed: Default::default(),
            })),
            kind: InstallKind::Own,
            paths: Paths::new(dir.path().join("bin"), "playergency-launcher"),
            media: Vec::new(),
            steps: &[],
            pruned: false,
            mode: Mode::Auto,
            channel: Channel::Test,
            rx: req_rx,
            tx: ev_tx,
            game: game.clone(),
        };
        let thread = std::thread::spawn(move || worker.run());
        let handle = Handle {
            tx: req_tx,
            restart_exe: None,
            game,
        };
        let mut view = own(Mode::Auto);
        let (mut said, mut downloads) = (0, 0);
        for _ in 0..3 {
            handle.send(Request::Check { manual: false });
            loop {
                let e = ev_rx.recv_blocking().expect("the worker ended");
                downloads += usize::from(e == Event::Downloading { pct: 0 });
                let last = matches!(e, Event::Installed { .. });
                said += usize::from(view.on_event(e).is_some());
                if last {
                    break;
                }
            }
            assert_eq!(view.status, Status::Installed);
            assert_eq!(view.prompt, None);
        }
        assert_eq!((downloads, said), (1, 1), "fetched and announced once");
        drop(handle);
        thread.join().unwrap();
    }

    /// A channel that answers the check with an HTTP status (no file for this platform: 404).
    struct Answers(u16);

    impl UpdateBackend for Answers {
        fn kind(&self) -> InstallKind {
            InstallKind::Own
        }
        fn can_install(&self) -> bool {
            true
        }
        fn check(
            &self,
            _: Channel,
        ) -> pgl_update::backend::BoxFuture<'_, Result<Found, UpdateError>> {
            let s = self.0;
            Box::pin(async move { Err(UpdateError::Fetch(FetchError::Status(s))) })
        }
        fn download<'a>(
            &'a self,
            _: &'a Offer,
            _: &'a AtomicBool,
            _: &'a pgl_update::backend::ProgressFn<'a>,
        ) -> pgl_update::backend::BoxFuture<'a, Result<pgl_update::install::Staged, UpdateError>>
        {
            Box::pin(async { Err(UpdateError::NotAvailable) })
        }
        fn install(&self, _: &pgl_update::install::Staged) -> Result<(), UpdateError> {
            Ok(())
        }
        fn restart_exe(&self) -> Option<PathBuf> {
            None
        }
        fn complete<'a>(
            &'a self,
            _: Channel,
            _: &'a [MediaReq],
            _: &'a AtomicBool,
        ) -> pgl_update::backend::BoxFuture<'a, Result<complete::Completion, UpdateError>> {
            Box::pin(async { Err(UpdateError::NotAvailable) })
        }
    }

    /// A release without Windows: a channel with no file for this platform (404) is "up to date", quietly: no failure for the UI, one log line per run however often it is checked. Any
    /// other status stays a failure.
    #[test]
    fn a_channel_without_this_platform_is_up_to_date_and_said_once() {
        for (status, quiet) in [(404, true), (410, true), (500, false), (403, false)] {
            let dir = tempfile::tempdir().unwrap();
            let (req_tx, req_rx) = async_channel::unbounded();
            let (ev_tx, ev_rx) = async_channel::unbounded();
            let game = Arc::new(AtomicBool::new(false));
            let worker = Worker {
                layout: Layout::new(dir.path()),
                backend: Some(Box::new(Answers(status))),
                kind: InstallKind::Own,
                paths: Paths::new(dir.path().join("bin"), "playergency-launcher"),
                media: Vec::new(),
                steps: &[],
                pruned: false,
                mode: Mode::Auto,
                channel: Channel::Stable,
                rx: req_rx,
                tx: ev_tx,
                game: game.clone(),
            };
            let thread = std::thread::spawn(move || worker.run());
            let handle = Handle {
                tx: req_tx,
                restart_exe: None,
                game,
            };
            for _ in 0..3 {
                handle.send(Request::Check { manual: false });
                let outcome = loop {
                    let e = ev_rx.recv_blocking().expect("the worker ended");
                    if matches!(e, Event::UpToDate | Event::Failed { .. }) {
                        break e;
                    }
                };
                if quiet {
                    assert_eq!(outcome, Event::UpToDate, "{status}");
                } else {
                    assert!(
                        matches!(outcome, Event::Failed { .. }),
                        "{status}: {outcome:?}"
                    );
                }
            }
            drop(handle);
            thread.join().unwrap();
            let log =
                std::fs::read_to_string(dir.path().join("logs/launcher.log")).unwrap_or_default();
            let lines = log.lines().filter(|l| l.contains("check (stable)")).count();
            assert_eq!(lines, if quiet { 1 } else { 3 }, "{status}: {log}");
            if quiet {
                assert!(log.contains("no release for"), "{log}");
            }
        }
    }

    /// Self-completion's stand-in: each call counts; the first "downloads" (10 ms chunks) until the pause flag stops
    /// it, as the real one does per chunk; a later one places the required files.
    struct Filler {
        calls: Arc<std::sync::atomic::AtomicUsize>,
        paths: Paths,
        body: &'static [u8],
    }

    impl UpdateBackend for Filler {
        fn kind(&self) -> InstallKind {
            InstallKind::Own
        }
        fn can_install(&self) -> bool {
            true
        }
        fn check(
            &self,
            _: Channel,
        ) -> pgl_update::backend::BoxFuture<'_, Result<Found, UpdateError>> {
            Box::pin(async { Ok(Found::UpToDate) })
        }
        fn download<'a>(
            &'a self,
            _: &'a Offer,
            _: &'a AtomicBool,
            _: &'a pgl_update::backend::ProgressFn<'a>,
        ) -> pgl_update::backend::BoxFuture<'a, Result<pgl_update::install::Staged, UpdateError>>
        {
            Box::pin(async { Err(UpdateError::NotAvailable) })
        }
        fn install(&self, _: &pgl_update::install::Staged) -> Result<(), UpdateError> {
            Ok(())
        }
        fn restart_exe(&self) -> Option<PathBuf> {
            None
        }
        fn complete<'a>(
            &'a self,
            _: Channel,
            media: &'a [MediaReq],
            pause: &'a AtomicBool,
        ) -> pgl_update::backend::BoxFuture<'a, Result<complete::Completion, UpdateError>> {
            Box::pin(async move {
                // The first call runs until a game pauses it (bounded), so the test never races its own timing.
                if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    for _ in 0..1000 {
                        if pause.load(Ordering::SeqCst) {
                            return Err(UpdateError::Fetch(FetchError::Paused));
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }
                std::fs::create_dir_all(self.paths.media_dir()).unwrap();
                for m in media {
                    std::fs::write(self.paths.media_file(&m.file), self.body).unwrap();
                }
                Ok(complete::Completion {
                    fetched: media.iter().map(|m| m.file.clone()).collect(),
                    missing: Vec::new(),
                    errors: Vec::new(),
                })
            })
        }
    }

    /// An install an old updater left without this version's files: once the shell is up, the worker names this
    /// version in the record, fetches the files (a game starting pauses it, its end resumes it), marks the install
    /// complete, and a complete install asks nothing more.
    #[test]
    fn self_completion_after_the_health_mark_and_never_under_a_game() {
        use sha2::Digest as _;
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("bin"), "playergency-launcher");
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        std::fs::write(
            paths.record(),
            "kind = \"own\"\nchannel = \"test\"\ninstalled = \"0.0.1\"\n",
        )
        .unwrap();
        let body: &'static [u8] = b"clip";
        let sha = hex::encode(sha2::Sha256::digest(body));
        let media = vec![MediaReq::new("a-tile-1.webm", &sha, 4).unwrap()];
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (req_tx, req_rx) = async_channel::unbounded();
        let (ev_tx, ev_rx) = async_channel::unbounded();
        let game = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            layout: Layout::new(dir.path()),
            backend: Some(Box::new(Filler {
                calls: calls.clone(),
                paths: paths.clone(),
                body,
            })),
            kind: InstallKind::Own,
            paths: paths.clone(),
            media,
            steps: &[],
            pruned: false,
            mode: Mode::Manual,
            channel: Channel::Test,
            rx: req_rx,
            tx: ev_tx,
            game: game.clone(),
        };
        let thread = std::thread::spawn(move || worker.run());
        let handle = Handle {
            tx: req_tx,
            restart_exe: None,
            game,
        };
        let wait_for = |what: &str, ok: &dyn Fn() -> bool| {
            let give_up = std::time::Instant::now() + Duration::from_secs(10);
            while !ok() {
                assert!(std::time::Instant::now() < give_up, "{what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // Nothing before the shell is up.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "never before the health mark"
        );
        // A game already runs at the mark: it waits.
        handle.game_running(true);
        handle.send(Request::Healthy);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "never under a game");
        // The game ends: it starts; a game starting meanwhile pauses it, its end resumes it.
        handle.game_running(false);
        wait_for("started after the game", &|| {
            calls.load(Ordering::SeqCst) == 1
        });
        handle.game_running(true);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(!paths.media_file("a-tile-1.webm").exists(), "paused");
        handle.game_running(false);
        loop {
            match ev_rx.recv_blocking().expect("the worker ended") {
                Event::MediaAdded => break,
                _ => continue,
            }
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(
            std::fs::read(paths.media_file("a-tile-1.webm")).unwrap(),
            body
        );
        let current = current_version().unwrap().to_string();
        wait_for("marked complete", &|| {
            let f = Finished::load(&paths);
            f.complete && f.version == current
        });
        assert!(
            std::fs::read_to_string(paths.record())
                .unwrap()
                .contains(&format!("installed = \"{current}\"")),
            "the record names the running version"
        );
        // Complete: another health mark (a later start) asks nothing.
        handle.send(Request::Healthy);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        drop(handle);
        thread.join().unwrap();
    }
}
