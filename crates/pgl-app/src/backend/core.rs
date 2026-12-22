//! The real backend: one thread with a tokio runtime that runs pgl-core and reports to the
//! UI through a channel.
//!
//! Everything here is a core call in the order core documents. The sign-in sequence itself
//! (refresh, save, verify) lives in `pgl_core::session`; this file never reads or writes a
//! token, and `clippy.toml` forbids the calls that would.

use pgl_core::os::fs::OpenOptionsExt as _;
use pgl_core::os::{libc, rustix};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pgl_core::instance::{self, DEFAULT_INSTANCE, NotInstalled};
use pgl_core::launch::Stop;
use pgl_core::{
    Accounts, AuthError, Ctx, Error, ErrorKind, HostInfo, InstanceConfig, Result, Session, java,
    launch, qr_matrix, session,
};
use tokio::sync::{Mutex, mpsc};
use tokio::task::{AbortHandle, JoinError, JoinSet};

// Our pre-1.3 servers and the join channel (feature `old-versions`, the rig and the dev build: the old modules' code
// stays private until they are released); the shipped build's stand-in has the same names and no values.
#[path = "core/oldlan_off.rs"]
mod oldlan;

use super::steam::{self, SteamEnv};
use super::{
    Backend, BackendEvent, Cmd, Failure, GAME_CLOSE_BOUND, GameStops, InstalledFor, JavaTile,
    JobKind, Link, NoSettings, Origin, PlayerSummary, RUNTIME_END_BOUND, SkinAction, SkinFailure,
    panic_event, run_child, run_direct,
};
use crate::library::skins as skin_cache;
use crate::probe;
use crate::settings::AppSettings;
use pgl_core::session::SkinOp;
use pgl_core::skin;

/// `launcher.log` is moved aside (one old copy kept) once it is this large at a start.
const LOG_ROTATE_BYTES: u64 = 1024 * 1024;

/// What tests replace: the program the hand-over probe starts (a test cannot start its own
/// binary), the environment's client ID (a test cannot change the environment) and where
/// Steam is (a test never touches the real one).
#[derive(Debug, Clone)]
pub(crate) struct CoreOpts {
    pub probe_exe: PathBuf,
    /// `Some(value)` stands in for `PGL_CLIENT_ID` at sign-in; `None` reads the real one.
    pub client_id_env: Option<Option<String>>,
    pub steam: SteamEnv,
    /// Copy the running launcher to the place Steam starts it from when the backend starts
    /// (adopted ruling F4). Off in the tests that are not about it: they would copy their
    /// stand-in binary into every data folder.
    pub install_self: bool,
    /// Read the profile's skin at start when an account is saved (a silent sign-in). Off in the
    /// tests that count sign-ins.
    pub skin_at_start: bool,
}

/// The handle the UI keeps. Dropping it shuts the backend down (see [`Backend::shutdown`]).
pub struct CoreBackend {
    link: Link,
}

impl Backend for CoreBackend {
    fn send(&self, cmd: Cmd) {
        self.link.send(cmd);
    }

    fn game_running(&self) -> bool {
        self.link.game_running()
    }

    fn shutdown(&self) {
        self.link.shutdown();
    }
}

impl CoreBackend {
    /// Starts the backend thread (a tokio runtime with two workers) and returns the handle
    /// and the events. The thread takes the data folder's lock and holds it until its
    /// runtime has ended; when another launcher or `pgl` has it, every command is answered
    /// with `Failed` of kind `Busy`.
    pub fn start(
        ctx: Ctx,
        host: HostInfo,
        pad_paused: Arc<AtomicBool>,
    ) -> (CoreBackend, async_channel::Receiver<BackendEvent>) {
        let opts = CoreOpts {
            probe_exe: std::env::current_exe().unwrap_or_else(|_| ctx.layout.bin_path()),
            client_id_env: None,
            steam: SteamEnv::real(&ctx.layout),
            install_self: true,
            skin_at_start: true,
        };
        Self::start_with(ctx, host, pad_paused, opts)
    }

    /// [`CoreBackend::start`] with what tests replace.
    pub(crate) fn start_with(
        ctx: Ctx,
        host: HostInfo,
        pad_paused: Arc<AtomicBool>,
        opts: CoreOpts,
    ) -> (CoreBackend, async_channel::Receiver<BackendEvent>) {
        let (tx, cmds) = mpsc::unbounded_channel();
        let (events, rx) = async_channel::unbounded();
        let (stop, game_running) = (Stop::new(), Arc::new(AtomicBool::new(false)));
        let worker = Arc::new(Worker {
            join: oldlan::Join::new(ctx.auth_client.clone(), ctx.ep.session_server.clone()),
            accounts: Accounts::new(&ctx.layout),
            log: Log::at(&ctx),
            lan_watching: AtomicBool::new(false),
            ctx,
            host,
            events,
            pad_paused,
            game_running: game_running.clone(),
            stop: stop.clone(),
            game_stop: GameStops::default(),
            account: Mutex::new(()),
            logouts: AtomicU64::new(0),
            pending_removals: std::sync::Mutex::new(Vec::new()),
            login_epoch: AtomicU64::new(0),
            guests: Default::default(),
            job: Arc::new(std::sync::Mutex::new(None)),
            files: Arc::new(Mutex::new(())),
            probe_exe: opts.probe_exe,
            client_id_env: opts.client_id_env,
            steam: opts.steam,
            install_self: opts.install_self,
            skin_at_start: opts.skin_at_start,
            steam_busy: Arc::new(AtomicBool::new(false)),
            target: std::sync::Mutex::new(DEFAULT_INSTANCE.to_string()),
        });
        let on_thread = worker.clone();
        let started = std::thread::Builder::new()
            .name("backend".into())
            .spawn(move || {
                // Taken before the runtime and released after it has ended: no other
                // launcher or `pgl` changes the folder while a task of ours may still run.
                let lock = on_thread.ctx.layout.lock();
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build();
                match runtime {
                    Ok(rt) => {
                        let locked = match &lock {
                            Ok(_) => {
                                // Only the launcher that holds the folder moves its log.
                                on_thread.log.rotate();
                                Ok(())
                            }
                            Err(e) => {
                                on_thread.log.line(&format!("data folder lock: {e}"));
                                Err(Failure::from(e))
                            }
                        };
                        rt.block_on(serve(on_thread, cmds, locked));
                        rt.shutdown_timeout(RUNTIME_END_BOUND);
                    }
                    Err(e) => on_thread.cannot_start(&e),
                }
                drop(lock);
            });
        let thread = match started {
            Ok(thread) => Some(thread),
            Err(e) => {
                worker.cannot_start(&e);
                None
            }
        };
        let link = Link::new(tx, stop, game_running, thread);
        (CoreBackend { link }, rx)
    }
}

/// The command loop. Sign-in and the jobs run as tasks, so a cancel or a refresh is handled
/// while they wait for the network or for the game. `locked` says whether the thread holds
/// the data folder's lock; without it nothing runs.
///
/// It ends when the handle closes the channel (shutdown, or the handle was dropped): a game
/// that runs is asked to close and waited for, the settings saves already sent are written
/// (within a bound), everything else is dropped where it stands.
async fn serve(
    w: Arc<Worker>,
    mut cmds: mpsc::UnboundedReceiver<Cmd>,
    locked: std::result::Result<(), Failure>,
) {
    if let Err(failure) = &locked {
        w.emit(BackendEvent::Failed(Origin::Backend, *failure));
    }
    // Every task of the backend; a panic in one is reported when it ends.
    let mut tasks: JoinSet<()> = JoinSet::new();
    if locked.is_ok() && w.should_install_self() {
        let w = w.clone();
        tasks.spawn(async move { w.update_installed_copy().await });
    }
    if locked.is_ok() {
        w.migrate_accounts().await;
        let w = w.clone();
        tasks.spawn(async move {
            let log = |line: &str| w.log.line(line);
            steam::migrate_old_flatpak_id(&w.steam, &log).await;
        });
    }
    let mut login: Option<AbortHandle> = None;
    // Saves are applied by one task, in the order they were sent. It is not one of `tasks`:
    // at shutdown it is let finish what was queued (see below).
    let (saves, mut queued) = mpsc::unbounded_channel::<Save>();
    let mut saver = {
        let w = w.clone();
        tokio::spawn(async move {
            while let Some(save) = queued.recv().await {
                // Settings are never dropped: a save waits for a running job.
                let _files = w.files.lock().await;
                match save {
                    Save::Tuning(cfg) => w.save_instance(&cfg),
                    Save::Versions {
                        instance,
                        minecraft,
                        fabric_loader,
                        loader,
                        neoforge,
                        forge,
                    } => w.save_versions(
                        &instance,
                        minecraft,
                        fabric_loader,
                        loader,
                        (neoforge, forge),
                    ),
                }
            }
        })
    };
    let mut saver_runs = true;
    // The profile's skin of a saved account, read once at start (a silent sign-in; offline
    // it fails quietly and the cached one stays).
    if locked.is_ok() && w.skin_at_start && w.accounts.primary_uuid().is_some() {
        let w = w.clone();
        let logouts = w.logouts.load(Ordering::SeqCst);
        tasks.spawn(async move { w.skin(SkinOp::Read, logouts).await });
    }
    loop {
        let cmd = tokio::select! {
            cmd = cmds.recv() => match cmd {
                Some(cmd) => cmd,
                None => break,
            },
            Some(ended) = tasks.join_next() => {
                w.task_ended(&ended);
                continue;
            }
            // Only a panic ends it early.
            ended = &mut saver, if saver_runs => {
                saver_runs = false;
                w.task_ended(&ended);
                continue;
            }
        };
        if let Err(failure) = &locked {
            w.emit(BackendEvent::Failed(Origin::Backend, *failure));
            continue;
        }
        match cmd {
            // The shell hands these to the updates worker; one that arrives here is ignored.
            Cmd::Update(_) => {}
            Cmd::Refresh => {
                let w = w.clone();
                tasks.spawn(async move { w.report().await });
            }
            Cmd::StartLogin | Cmd::StartGuestLogin => {
                let guest = matches!(cmd, Cmd::StartGuestLogin);
                stop(&mut login);
                let epoch = w.login_epoch.fetch_add(1, Ordering::SeqCst) + 1;
                let logouts = w.logouts.load(Ordering::SeqCst);
                let w = w.clone();
                login = Some(tasks.spawn(async move { w.login(epoch, logouts, guest).await }));
            }
            Cmd::CancelLogin => {
                stop(&mut login);
                w.login_epoch.fetch_add(1, Ordering::SeqCst);
            }
            Cmd::LanWatch => w.lan_watch(),
            Cmd::Logout => {
                // Konto's old „Wyloguj”: the primary account leaves this device.
                if let Some(uuid) = w.accounts().first().map(|a| a.uuid.clone()) {
                    w.remove_account(&mut tasks, &mut login, uuid);
                }
            }
            Cmd::RemoveAccount { uuid } => w.remove_account(&mut tasks, &mut login, uuid),
            Cmd::SetPrimary { uuid } => {
                let w = w.clone();
                tasks.spawn(async move { w.set_primary(&uuid).await });
            }
            Cmd::Play { instance } => {
                let logouts = w.logouts.load(Ordering::SeqCst);
                w.start_job(&mut tasks, JobKind::Play, move |w| async move {
                    w.play(logouts, &instance, PlayHow::Online).await
                });
            }
            Cmd::PlayLan { instance, world } => {
                let logouts = w.logouts.load(Ordering::SeqCst);
                w.start_job(&mut tasks, JobKind::Play, move |w| async move {
                    w.play(logouts, &instance, PlayHow::HostLan { world }).await
                });
            }
            Cmd::JoinLan { instance, address } => {
                let logouts = w.logouts.load(Ordering::SeqCst);
                w.start_job(&mut tasks, JobKind::Play, move |w| async move {
                    w.play(logouts, &instance, PlayHow::JoinLan { address })
                        .await
                });
            }
            Cmd::JoinServer { instance, address } => {
                let logouts = w.logouts.load(Ordering::SeqCst);
                w.start_job(&mut tasks, JobKind::Play, move |w| async move {
                    w.play(logouts, &instance, PlayHow::Server { address })
                        .await
                });
            }
            // The system's Javas for Zaawansowane's „Java gry”: a few `java -version` runs, off the command loop.
            Cmd::FindJavas => {
                let w = w.clone();
                tasks.spawn(async move {
                    if let Ok(javas) = tokio::task::spawn_blocking(java::system_javas).await {
                        w.emit(BackendEvent::SystemJavas(javas));
                    }
                });
            }
            Cmd::SplitAllowInput => {
                let w = w.clone();
                tasks.spawn(async move {
                    let failed = allow_input().await.err();
                    if let Some(e) = &failed {
                        w.log.line(&format!("split: input rule: {e}"));
                    }
                    // udev applies the ACL a moment after the trigger: looked at again for up to 3 s.
                    let mut access = pgl_core::split::seats::Access::Missing;
                    for _ in 0..12 {
                        access =
                            crate::state::split_access(std::path::Path::new("/sys/class/input"));
                        if !access.locked() {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    }
                    w.log
                        .line(&format!("split: input access after the rule: {access:?}"));
                    w.emit(BackendEvent::SplitAccess(access, failed));
                });
            }
            Cmd::SplitStart(req) => {
                let logouts = w.logouts.load(Ordering::SeqCst);
                w.start_job(&mut tasks, JobKind::Play, move |w| async move {
                    w.split(logouts, req).await
                });
            }
            Cmd::UpdateJava => {
                w.start_job(&mut tasks, JobKind::UpdateJava, |w| async move {
                    w.update_java().await
                });
            }
            Cmd::Repair => {
                w.start_job(
                    &mut tasks,
                    JobKind::Repair,
                    |w| async move { w.repair().await },
                );
            }
            Cmd::RestoreVersions => {
                w.start_job(&mut tasks, JobKind::RestoreVersions, |w| async move {
                    w.restore_versions().await
                });
            }
            Cmd::HandoverProbe => {
                w.start_job(&mut tasks, JobKind::HandoverProbe, |w| async move {
                    w.handover().await
                });
            }
            Cmd::SaveInstance(cfg) => {
                let _ = saves.send(Save::Tuning(cfg));
            }
            Cmd::SetVersion {
                instance,
                minecraft,
                fabric_loader,
                loader,
                neoforge,
                forge,
            } => {
                let _ = saves.send(Save::Versions {
                    instance,
                    minecraft,
                    fabric_loader,
                    loader,
                    neoforge,
                    forge,
                });
            }
            Cmd::SkinUpload { png, slim } => {
                let w = w.clone();
                let logouts = w.logouts.load(Ordering::SeqCst);
                tasks.spawn(async move { w.skin(SkinOp::Upload { png, slim }, logouts).await });
            }
            Cmd::SkinReset => {
                let w = w.clone();
                let logouts = w.logouts.load(Ordering::SeqCst);
                tasks.spawn(async move { w.skin(SkinOp::Reset, logouts).await });
            }
            Cmd::CapeSet { id } => {
                let w = w.clone();
                let logouts = w.logouts.load(Ordering::SeqCst);
                let op = match id {
                    Some(id) => SkinOp::SetCape { id },
                    None => SkinOp::HideCape,
                };
                tasks.spawn(async move { w.skin(op, logouts).await });
            }
            Cmd::SaveSettings(settings) => {
                // Small and rare: written here, in order, under the folder lock this thread
                // holds. (`AppSettings::save`, called by path: the text scan in the tests
                // looks for an account being saved.)
                if let Err(e) = AppSettings::save(&settings, &w.ctx.layout) {
                    w.log.line(&format!("settings: {e}"));
                    w.emit(BackendEvent::Failed(
                        Origin::SaveSettings,
                        Failure::from(&e),
                    ));
                }
                // A new favourite may change what Home's Play starts (never under a game).
                if !w.game_running.load(Ordering::SeqCst) && w.retarget() {
                    let w = w.clone();
                    tasks.spawn(async move { w.report().await });
                }
            }
            Cmd::SteamApply { restart } => {
                // One at a time: a second press while Steam is closing is dropped.
                if w.steam_busy.swap(true, Ordering::SeqCst) {
                    w.log.line("SteamApply: ignored, one is running");
                    continue;
                }
                let w = w.clone();
                tasks.spawn(async move {
                    let _busy = Busy(w.steam_busy.clone());
                    let event = w.steam_apply(restart).await;
                    w.emit(event);
                });
            }
            Cmd::SteamArtworkOnly => {
                let w = w.clone();
                tasks.spawn(async move { w.steam_artwork().await });
            }
            Cmd::StopGame => w.game_stop.request(),
        }
    }

    // Shutting down. The handle has asked a running game to close; nothing new starts.
    w.stop.request();
    stop(&mut login);
    drop(saves);
    if w.game_running.load(Ordering::SeqCst) {
        let closed = tokio::time::timeout(GAME_CLOSE_BOUND, async {
            while w.game_running.load(Ordering::SeqCst) {
                match tasks.join_next().await {
                    Some(ended) => w.task_ended(&ended),
                    None => break,
                }
            }
        })
        .await;
        if closed.is_err() {
            w.log.line("shutdown: the game did not close in time");
        }
    }
    // Whatever is left (a download, a poll) is dropped at its next await; a job lets go of
    // the files then.
    tasks.shutdown().await;
    // A save that was sent (Zaawansowane closed with the window, or before a signal's
    // shutdown) is written now, within a bound: the queue is closed, so the saver ends.
    if saver_runs {
        match tokio::time::timeout(SAVE_DRAIN_BOUND, &mut saver).await {
            Ok(ended) => w.task_ended(&ended),
            Err(_) => {
                saver.abort();
                w.log
                    .line("shutdown: a settings save did not finish in time");
            }
        }
    }
}

/// How long the shutdown waits for the settings saves that were sent before it.
const SAVE_DRAIN_BOUND: Duration = Duration::from_secs(2);

/// Aborts the running sign-in, if any: the poll is dropped at its next await.
/// A write of an instance's settings, applied in the order sent.
// The settings by value (about 370 bytes since a game's own variables and wrapper): a few a minute, so boxing them
// would only cost every place that matches on it.
#[allow(clippy::large_enum_variant)]
enum Save {
    Tuning(InstanceConfig),
    Versions {
        instance: String,
        minecraft: String,
        fabric_loader: Option<String>,
        loader: pgl_core::instance::LoaderKind,
        neoforge: Option<String>,
        forge: Option<String>,
    },
}

fn stop(login: &mut Option<AbortHandle>) {
    if let Some(task) = login.take() {
        task.abort();
    }
}

/// Marks the job slot free again on every way out of a job (also a panic or an abort).
struct Active(Arc<std::sync::Mutex<Option<JobKind>>>);

impl Drop for Active {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = None;
        }
    }
}

/// Clears a "one is running" flag on every way out of its task (also a panic or an abort).
struct Busy(Arc<AtomicBool>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct Worker {
    ctx: Ctx,
    host: HostInfo,
    /// The stored accounts (`accounts/`, pgl-core): one token file each, the primary first.
    accounts: Accounts,
    events: async_channel::Sender<BackendEvent>,
    pad_paused: Arc<AtomicBool>,
    game_running: Arc<AtomicBool>,
    /// Requested at shutdown: a running game is asked to close, no new one starts.
    stop: Stop,
    /// The running game's own stop (`Cmd::StopGame`).
    game_stop: GameStops,
    /// Held around every step that writes the account (a sign-in's saves, a logout's clear),
    /// so a logout is never undone by a sign-in that was already on its way.
    account: Mutex<()>,
    /// How many logouts were asked for. A Play that sees the number change stops before it
    /// starts the game; a login that sees it change reports nothing.
    logouts: AtomicU64,
    /// Accounts whose removal was asked for and has not removed the file yet: meanwhile they
    /// are not listed, whatever the folder says.
    pending_removals: std::sync::Mutex<Vec<String>>,
    /// Changes with every StartLogin, CancelLogin and Logout: a device-code login saves the
    /// account only while its own number is still the current one.
    login_epoch: AtomicU64,
    /// The guests' sign-ins („Zaloguj się jednorazowo”) by uuid: memory only, for this run.
    guests: std::sync::Mutex<std::collections::HashMap<String, Arc<pgl_core::MemoryStore>>>,
    /// The job (Play, repair, Java update, probe) that runs or waits to; the next one is
    /// refused, not queued.
    job: Arc<std::sync::Mutex<Option<JobKind>>>,
    /// Held by whatever changes the instance's files or owns the screen: the running job, a
    /// refresh while it creates the default instance, a save. The folder lock is ours for
    /// the whole run, so nothing else keeps these apart.
    files: Arc<Mutex<()>>,
    log: Log,
    /// [`Cmd::LanWatch`]'s listener runs (one for the run).
    lan_watching: AtomicBool,
    probe_exe: PathBuf,
    client_id_env: Option<Option<String>>,
    steam: SteamEnv,
    /// See [`CoreOpts::install_self`].
    install_self: bool,
    /// See [`CoreOpts::skin_at_start`].
    skin_at_start: bool,
    /// A `SteamApply` runs (it may wait a minute for Steam to close).
    steam_busy: Arc<AtomicBool>,
    /// The instance Home's events are about ([`super::play_target`], or the one a Play started).
    target: std::sync::Mutex<String>,
    /// The pre-1.6 join channel (`pgl_core::legacyjoin`), one for this run: started with the first game that
    /// carries our join mod, then serving every later one ([`Worker::join_ticket`]).
    join: oldlan::Join,
}

impl Worker {
    /// A join-channel ticket for a game that carries our join mod (`pad::carries_join`): the
    /// game may join online-mode servers as `session` and nothing else; the launcher makes the HTTPS call with the
    /// token, which the game never has. None for every other game, for an offline session, and when the channel
    /// cannot start (logged: the mod then fails closed, the game starts all the same). Dropping the ticket revokes it.
    async fn join_ticket(&self, name: &str, session: &Session) -> Option<oldlan::Ticket> {
        let cfg = instance::load(&self.ctx.layout, name).ok()?;
        match self.join.ticket_for(&self.ctx.layout, &cfg, session).await {
            Ok(t) => t,
            Err(e) => {
                self.log.line(&format!("join channel: {e}"));
                None
            }
        }
    }

    /// A pad bridge ticket attached to `plan` (`pgl_core::padbridge`: on Windows the whole pad, on Linux the helper for
    /// rumble, gyro and axis ranges; None when the bridge cannot start, logged: the game then starts without it).
    /// `pin`: the player's pad, None any.
    fn bridge_ticket(
        &self,
        plan: &mut launch::LaunchPlan,
        pin: Option<&str>,
    ) -> Option<pgl_core::padbridge::Ticket> {
        match pgl_core::padbridge::attach(plan, pin) {
            Ok(t) => {
                if t.is_none()
                    && let Some(e) = pgl_core::padbridge::start_error()
                {
                    self.log.line(&e);
                }
                t
            }
            Err(e) => {
                self.log.line(&format!("pad bridge: {e}"));
                None
            }
        }
    }

    /// [`Cmd::LanWatch`]: one listener thread for the run (a second command changes nothing). A port another
    /// program holds means no LAN list, said once in the log.
    fn lan_watch(&self) {
        if self.lan_watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let events = self.events.clone();
        let log = self.log.clone();
        let spawned = std::thread::Builder::new()
            .name("pgl-lan-listen".into())
            .spawn(move || {
                let mut l = match pgl_core::lan::Listener::bind() {
                    Ok(l) => l,
                    Err(e) => {
                        log.line(&format!(
                            "lan: no LAN list (port {}: {e})",
                            pgl_core::lan::PORT
                        ));
                        return;
                    }
                };
                let mut last: Vec<pgl_core::lan::Game> = Vec::new();
                loop {
                    let now = l.poll();
                    if now != last {
                        last = now.clone();
                        if events.try_send(BackendEvent::LanGames(now)).is_err() {
                            return; // the UI is gone
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            });
        if let Err(e) = spawned {
            self.log.line(&format!("lan: {e}"));
        }
    }

    fn emit(&self, event: BackendEvent) {
        // Unbounded, so this never blocks; an error means the UI is gone.
        let _ = self.events.try_send(event);
    }

    /// The instance Home's events are about.
    fn target(&self) -> String {
        self.target
            .lock()
            .map_or_else(|_| DEFAULT_INSTANCE.to_string(), |t| t.clone())
    }

    /// Makes `instance` the one Home's events are about; tells the UI when that changed.
    fn set_target(&self, instance: &str) -> bool {
        let changed = self.target() != instance;
        if let Ok(mut t) = self.target.lock() {
            *t = instance.to_string();
        }
        if changed {
            self.emit(BackendEvent::Target(instance.to_string()));
        }
        changed
    }

    /// Works out what Home's Play starts now (the favourite in `launcher.toml`, else the last
    /// played, else the default); true when that changed (the UI is told).
    fn retarget(&self) -> bool {
        self.set_target(&super::play_target_saved(&self.ctx.layout))
    }

    /// Logs the error in core's words and makes the event that tells the UI what failed
    /// and what kind of failure it was.
    fn failure(&self, origin: Origin, e: &Error) -> BackendEvent {
        self.log.line(&format!("{origin:?}: {e}"));
        // Narrow offline play is only for sign-in servers that cannot be reached, which Play's sign-in decides itself
        // (review 1.0 F1); a download's network failure (a Modrinth 503) is shown as itself.
        BackendEvent::Failed(origin, Failure::from(e))
    }

    /// Narrow offline play's session: the primary account's cached profile, only when it
    /// signed in on this device (`Accounts::cached_profile`). The one place the launcher makes one.
    fn offline_session(&self) -> Option<Session> {
        let profile = self.accounts.cached_profile(None)?;
        match Session::offline(&profile) {
            Ok(s) => Some(s),
            Err(e) => {
                self.log.line(&format!("offline session: {e}"));
                None
            }
        }
    }

    fn cannot_start(&self, e: &std::io::Error) {
        self.log.line(&format!("backend thread: {e}"));
        self.emit(BackendEvent::Failed(
            Origin::Backend,
            Failure {
                kind: ErrorKind::Other,
                auth: None,
                service: None,
            },
        ));
    }

    // ---- Steam ----

    /// Started from the desktop by another copy than the one Steam starts (a new build in
    /// `~/playergency-launcher`): that copy is brought up to date at once, so gaming mode
    /// never keeps starting an old build until "Dodaj" is pressed again (the updater's own install is never written
    /// over: `selfinstall`). Under Steam the
    /// files are not ours to change (Steam runs the installed copy itself).
    fn should_install_self(&self) -> bool {
        self.install_self
            && !self.steam.flatpak
            && !self.steam.launched_by_steam
            && self.steam.current_exe != self.ctx.layout.bin_path()
            // Windows with the installer's program: the installer and the updater own it; a portable copy
            // started beside it must not overwrite it or lay a second copy into the data folder.
            && crate::update::installed_program().is_none()
    }

    /// [`Worker::should_install_self`]'s copy, off the runtime's workers; a failure is only
    /// logged (the launcher works without it, and "Dodaj" copies again).
    async fn update_installed_copy(&self) {
        let (layout, current) = (self.ctx.layout.clone(), self.steam.current_exe.clone());
        match tokio::task::spawn_blocking(move || {
            pgl_core::selfinstall::install_self(&layout, &current)
        })
        .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => self.log.line(&format!("installed copy: {e}")),
            Err(e) => self.log.line(&format!("installed copy: {e}")),
        }
    }

    /// Adds the launcher to Steam (`steam::add`) and says how it ended.
    async fn steam_apply(&self, restart: bool) -> BackendEvent {
        let file = Log {
            path: self.log.path.clone(),
        };
        let log: steam::Log = std::sync::Arc::new(move |line: &str| file.line(line));
        let art = crate::steam_art::ARTWORK;
        match steam::add(&self.steam, &self.ctx.layout, art, restart, log).await {
            Ok(outcome) => BackendEvent::Steam(outcome),
            Err(e) => self.failure(Origin::Steam, &e),
        }
    }

    /// Refreshes the library pictures of the entry Steam started us from; logged only.
    async fn steam_artwork(&self) {
        let log = |line: &str| self.log.line(line);
        let exe = steam::shortcut_exe(&self.steam, &self.ctx.layout);
        steam::refresh_artwork(&self.steam, &exe, crate::steam_art::ARTWORK, &log).await;
    }

    /// A task of the backend ended; a panic is logged and reported as a failure.
    fn task_ended(&self, ended: &std::result::Result<(), JoinError>) {
        if let Some(event) = panic_event(ended) {
            self.log.line("a backend task panicked");
            self.emit(event);
        }
    }

    /// Runs `job` as a task unless a job is running. A job of another kind is then refused
    /// with `Ignored`; a repeat of the running one (a second press of Play while the first
    /// still installs) is dropped without a word. Both are logged.
    /// Starts a job unless one runs. A job hands back its last events instead of sending
    /// them: they go out only after the job slot and the files are free again, so whatever
    /// the UI sends in answer to "the game exited" or "it failed" is taken, never refused
    /// because the job that said so had not quite ended.
    fn start_job<F, Fut>(self: &Arc<Self>, tasks: &mut JoinSet<()>, kind: JobKind, job: F)
    where
        F: FnOnce(Arc<Worker>) -> Fut,
        Fut: Future<Output = Vec<BackendEvent>> + Send + 'static,
    {
        let running = match self.job.lock() {
            Ok(mut slot) => match *slot {
                Some(running) => Some(running),
                None => {
                    *slot = Some(kind);
                    None
                }
            },
            // Poisoned only if a job panicked while changing the slot: refuse.
            Err(_) => Some(kind),
        };
        if let Some(running) = running {
            self.log
                .line(&format!("{kind:?}: ignored, {running:?} is running"));
            if running != kind {
                self.emit(BackendEvent::Ignored(kind));
            }
            return;
        }
        let active = Active(self.job.clone());
        let (files, job, worker) = (self.files.clone(), job(self.clone()), self.clone());
        tasks.spawn(async move {
            let last = {
                // Freed last, also when the job panics or is dropped.
                let _active = active;
                // Waits only for a refresh that is creating the default instance, or a save.
                let _files = files.lock().await;
                job.await
            };
            // The one word every Play ends with, whatever else it has to say (a panic is `Failed(Origin::Backend)`).
            if kind == JobKind::Play {
                worker.emit(BackendEvent::PlayEnded);
            }
            for event in last {
                worker.emit(event);
            }
        });
    }

    // ---- what the UI shows ----

    /// The stored accounts, from the disk alone, the primary first (the protocol's rule: the
    /// first is the one single play uses). A file that cannot be used is left out (the reason
    /// is logged); Play then asks to sign in again. An account being removed is left out.
    fn accounts(&self) -> Vec<PlayerSummary> {
        let pending = self
            .pending_removals
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();
        match self.accounts.list() {
            Ok(listing) => {
                for problem in &listing.problems {
                    self.log.line(&format!("saved account: {problem}"));
                }
                listing
                    .accounts
                    .into_iter()
                    .filter(|a| !pending.contains(&a.uuid))
                    .map(|a| PlayerSummary {
                        name: a.name,
                        uuid: a.uuid,
                        needs_sign_in: a.needs_sign_in,
                    })
                    .collect()
            }
            Err(e) => {
                self.log.line(&format!("saved accounts: {e}"));
                vec![]
            }
        }
    }

    /// The cached skin faces of the stored accounts (Konto's list).
    fn faces(&self, accounts: &[PlayerSummary]) -> BackendEvent {
        let dir = self.skin_dir();
        BackendEvent::AccountFaces(
            accounts
                .iter()
                .filter_map(|a| {
                    let face = skin_cache::profile_face(&skin_cache::profile_dir(&dir, &a.uuid)?)?;
                    Some((a.uuid.clone(), face))
                })
                .collect(),
        )
    }

    fn gamertags(&self, accounts: &[PlayerSummary]) -> BackendEvent {
        let dir = self.skin_dir();
        BackendEvent::AccountGamertags(
            accounts
                .iter()
                .filter_map(|a| {
                    let tag = skin_cache::gamertag(&skin_cache::profile_dir(&dir, &a.uuid)?)?;
                    Some((a.uuid.clone(), tag))
                })
                .collect(),
        )
    }

    fn editions(&self, accounts: &[PlayerSummary]) -> BackendEvent {
        let dir = self.skin_dir();
        BackendEvent::AccountEditions(
            accounts
                .iter()
                .filter_map(|a| {
                    let (j, b) = skin_cache::editions(&skin_cache::profile_dir(&dir, &a.uuid)?)?;
                    Some((a.uuid.clone(), j, b))
                })
                .collect(),
        )
    }

    /// The old single `account.json` → `accounts/`, and its skin cache → `skin/profiles/<uuid>/`.
    async fn migrate_accounts(&self) {
        match self.accounts.prepare().await {
            Ok(pgl_core::Migrated::Moved(_)) => {
                self.log.line("accounts: account.json moved to accounts/")
            }
            Ok(pgl_core::Migrated::Discarded) => self
                .log
                .line("accounts: an unusable account.json was deleted (sign in again)"),
            Ok(pgl_core::Migrated::Nothing) => {}
            Err(e) => self.log.line(&format!("accounts: {e}")),
        }
        skin_cache::migrate_profile(&self.skin_dir());
    }

    fn tile(&self, accounts: &[PlayerSummary]) -> JavaTile {
        if self.game_running.load(Ordering::SeqCst) {
            return JavaTile::Running;
        }
        // Nobody to play as: no account, or a primary whose saved sign-in Microsoft refused.
        if accounts.first().is_none_or(|a| a.needs_sign_in) {
            return JavaTile::NeedsLogin;
        }
        let layout = &self.ctx.layout;
        let name = self.target();
        match instance::installed(layout, &name) {
            Ok(Some(inst)) => JavaTile::Ready {
                version: inst.minecraft,
            },
            // Never installed, installed for other versions, or installed and damaged.
            Ok(None) => match instance::why_not_installed(layout, &name) {
                Ok(NotInstalled::Never) => JavaTile::InstallNeeded,
                Ok(NotInstalled::OutOfDate) => JavaTile::UpdateAvailable {
                    from: instance::installed_for(layout, &name).map(
                        |(minecraft, fabric_loader)| InstalledFor {
                            minecraft,
                            // Made for another loader (Fabric, now Quilt): its version is no "from" of this one.
                            fabric_loader: fabric_loader
                                .filter(|_| instance::installed_same_loader(layout, &name)),
                        },
                    ),
                },
                Ok(NotInstalled::Broken) => JavaTile::RepairNeeded,
                Err(e) => {
                    self.log.line(&format!("install record: {e}"));
                    JavaTile::InstallNeeded
                }
            },
            Err(e) => {
                self.log.line(&format!("install record: {e}"));
                JavaTile::RepairNeeded
            }
        }
    }

    /// `Accounts`, then `Home`.
    fn home_events(&self) -> Vec<BackendEvent> {
        let accounts = self.accounts();
        let tile = self.tile(&accounts);
        let hints: Vec<(String, String)> = self.accounts.pad_hints().into_iter().collect();
        // The hints only when there are some (most devices never play split screen).
        let hints = (!hints.is_empty()).then_some(BackendEvent::PadHints(hints));
        [BackendEvent::Accounts(accounts)]
            .into_iter()
            .chain(hints)
            .chain([BackendEvent::Home(tile)])
            .collect()
    }

    fn send_home(&self) {
        for event in self.home_events() {
            self.emit(event);
        }
        // Only when there is a face to show (a skin cache changing says so on its own).
        let faces = self.faces(&self.accounts());
        if !matches!(&faces, BackendEvent::AccountFaces(f) if f.is_empty()) {
            self.emit(faces);
        }
        let tags = self.gamertags(&self.accounts());
        if !matches!(&tags, BackendEvent::AccountGamertags(t) if t.is_empty()) {
            self.emit(tags);
        }
        let editions = self.editions(&self.accounts());
        if !matches!(&editions, BackendEvent::AccountEditions(e) if e.is_empty()) {
            self.emit(editions);
        }
        // Only when there are capes to show (the UI forgets them itself when the primary changes).
        let capes = self.capes();
        if matches!(&capes, BackendEvent::Capes(Some(_))) {
            self.emit(capes);
        }
    }

    fn send_instance(&self) {
        self.emit(self.instance_event());
    }

    /// `Instance` for the default instance; `NoInstance` while it has no settings that can
    /// be read, with the reason (never made, or a file nobody can read).
    fn instance_event(&self) -> BackendEvent {
        let layout = &self.ctx.layout;
        let name = self.target();
        let Ok(cfg) = instance::load(layout, &name) else {
            let made = instance::list(layout).is_ok_and(|names| names.contains(&name));
            return BackendEvent::NoInstance(if made {
                NoSettings::Unreadable
            } else {
                NoSettings::NotMade
            });
        };
        let java = instance::installed(layout, &name)
            .ok()
            .flatten()
            .map(|inst| inst.version.java);
        BackendEvent::Instance(cfg, self.host.clone(), java)
    }

    /// When the game last ran, from the newest game log (written until the game exits).
    /// Nothing is said while the game has never run here: the UI starts from "never".
    fn last_played(&self) -> Option<BackendEvent> {
        days_since_last_game(&self.ctx.layout.logs(), &self.target(), SystemTime::now())
            .map(|days| BackendEvent::LastPlayed(Some(days)))
    }

    /// Answers `Refresh`.
    async fn report(&self) {
        // Not under a game: the tile is about the game that runs until it ends.
        if !self.game_running.load(Ordering::SeqCst) {
            self.retarget();
        }
        self.send_home();
        // The default instance is made from the public version lists, so its settings can be
        // shown before anyone has signed in; only on a true first start, never again once the
        // player removed it (`instance::default_wanted`). Best effort: offline, or while a job
        // runs, the instance is shown as it is (or not at all).
        if let Ok(_files) = self.files.try_lock()
            && let Err(e) = instance::ensure_default(&self.ctx).await
        {
            self.log.line(&format!("default instance: {e}"));
        }
        self.send_instance();
        if let Some(event) = self.last_played() {
            self.emit(event);
        }
    }

    // ---- account ----

    /// `epoch` and `logouts` are the numbers when the login was asked for.
    async fn login(&self, epoch: u64, logouts: u64, guest: bool) {
        if let Err(e) = self.login_steps(epoch, logouts, guest).await {
            self.log.line(&format!("sign-in: {e}"));
            // A sign-in that was cancelled or replaced meanwhile has nothing to say: its
            // error would land on a screen that no longer waits for it.
            if self.login_epoch.load(Ordering::SeqCst) == epoch {
                self.emit(BackendEvent::LoginFailed(Failure::from(&e)));
            }
        }
    }

    /// The device-code login, in the order the CLI runs it. The device code itself stays in
    /// `dc`; the event carries only what the user is meant to see.
    async fn login_steps(&self, epoch: u64, logouts: u64, guest: bool) -> Result<()> {
        let auth = match &self.client_id_env {
            Some(env) => session::auth_with(&self.ctx, env.clone()),
            None => session::auth_for(&self.ctx),
        }?;
        let dc = auth.start_device().await?;
        if self.login_epoch.load(Ordering::SeqCst) != epoch {
            // Cancelled while Microsoft answered: no code is shown for a login nobody waits
            // for.
            return Ok(());
        }
        self.emit(BackendEvent::DeviceCode {
            uri: dc.verification_uri.clone(),
            user_code: dc.user_code.clone(),
            qr: qr_matrix(&dc.verification_uri)?,
            expires_at: Instant::now() + Duration::from_secs(dc.expires_in),
        });
        let ms = auth.poll_device(&dc).await?;
        // Aborting this task stops it only at an await; the number settles the rest.
        let _account = self.account.lock().await;
        if self.login_epoch.load(Ordering::SeqCst) != epoch {
            // Cancelled, replaced or logged out at the last moment: nothing is saved.
            return Ok(());
        }
        if guest {
            // „Zaloguj się jednorazowo”: verified like any sign-in, kept in memory only (no file, no index, no skin
            // cache, no Home refresh); gone when the launcher quits.
            let (session, store) = session::sign_in_guest(&auth, &ms).await?;
            self.log
                .line(&skin::sign_in_line(&session, "device code, guest"));
            if let Ok(mut g) = self.guests.lock() {
                g.insert(session.uuid().to_string(), Arc::new(store));
            }
            self.emit(BackendEvent::GuestDone(player(&session)));
            return Ok(());
        }
        // Ownership is verified before anything is saved.
        let session = session::add_account(&self.accounts, &auth, &ms).await?;
        // A logout that came during the verification is waiting for the lock we hold and
        // removes what was just saved; it has already told the UI. Otherwise the account is
        // reported while the lock is still ours, so no logout can slip in between.
        if self.logouts.load(Ordering::SeqCst) == logouts {
            self.log.line(&skin::sign_in_line(&session, "device code"));
            self.emit(BackendEvent::LoginDone(player(&session)));
            self.send_home();
            // The sign-in read the profile: its skin is cached and shown.
            self.log.line("skin read: HTTP 2xx (sign-in profile)");
            self.cache_skin(session.uuid(), session.skins()).await;
            // Xbox's name for the account, when the sign-in could read it (the card omits it otherwise).
            if let Some(dir) = skin_cache::profile_dir(&self.skin_dir(), session.uuid()) {
                skin_cache::save_editions(&dir, session.owns_java(), session.owns_bedrock());
                self.emit(self.editions(&self.accounts()));
            }
            if let Some(tag) = session.gamertag()
                && let Some(dir) = skin_cache::profile_dir(&self.skin_dir(), session.uuid())
            {
                skin_cache::save_gamertag(&dir, tag);
                self.emit(self.gamertags(&self.accounts()));
            }
        }
        Ok(())
    }

    /// „Usuń z tego urządzenia” (and the old „Wyloguj”, the primary): the UI is told at once,
    /// the file goes as soon as a sign-in under way has made its last write (the account
    /// lock). A sign-in running is stopped, as a logout always did. Removing the primary also
    /// stops a Play or a skin call that has not started yet (`logouts`); removing another
    /// account does not touch them.
    fn remove_account(
        self: &Arc<Self>,
        tasks: &mut JoinSet<()>,
        login: &mut Option<AbortHandle>,
        uuid: String,
    ) {
        stop(login);
        self.login_epoch.fetch_add(1, Ordering::SeqCst);
        // Decided before the marker hides the account from the list.
        let was_primary = self.accounts().first().is_some_and(|a| a.uuid == uuid);
        if was_primary {
            self.logouts.fetch_add(1, Ordering::SeqCst);
        }
        if let Ok(mut p) = self.pending_removals.lock() {
            p.push(uuid.clone());
        }
        // Durable at once: a launcher that quits before the file goes (the task below is
        // dropped at shutdown) finishes the removal at its next start.
        if let Err(e) = self.accounts.mark_removed(&uuid) {
            self.log.line(&format!("account removal marker: {e}"));
        }
        self.send_home();
        let w = self.clone();
        tasks.spawn(async move {
            let _account = w.account.lock().await;
            w.finish_removal(&uuid, was_primary).await;
        });
    }

    /// The second half of a removal; the caller holds the account lock. The account's worlds,
    /// settings and skin cache stay.
    async fn finish_removal(&self, uuid: &str, was_primary: bool) {
        let removed = match self.accounts.lock().await {
            Ok(held) => self.accounts.remove(&held, uuid),
            Err(e) => Err(e),
        };
        if let Ok(mut p) = self.pending_removals.lock()
            && let Some(i) = p.iter().position(|u| u == uuid)
        {
            p.remove(i);
        }
        match removed {
            // The UI was told when the removal was asked for (the list without it, the next
            // account first). Home's face is the primary's: another account's now, if any.
            Ok(()) if was_primary && !self.accounts().is_empty() => {
                self.emit(BackendEvent::SkinChanged)
            }
            Ok(()) => {}
            Err(e) => {
                // The account is still there: say so, and show it again.
                if let Err(e) = self.accounts.unmark_removed(uuid) {
                    self.log.line(&format!("account removal marker: {e}"));
                }
                self.emit(self.failure(Origin::Logout, &e));
                self.send_home();
            }
        }
    }

    /// „Ustaw jako główne”.
    async fn set_primary(&self, uuid: &str) {
        let done = match self.accounts.lock().await {
            Ok(held) => self.accounts.set_primary(&held, uuid),
            Err(e) => Err(e),
        };
        if let Err(e) = done {
            self.log.line(&format!("primary account: {e}"));
        }
        self.send_home();
        self.emit(BackendEvent::SkinChanged);
    }

    /// The primary account's store, bound to it, with the accounts lock held while the
    /// caller refreshes (`pgl_core::accounts`).
    async fn primary_store(&self) -> Result<(pgl_core::AccountsLock, pgl_core::AccountStore)> {
        let held = self.accounts.lock().await?;
        let uuid = self.accounts.primary_uuid().ok_or(AuthError::NotSignedIn)?;
        Ok((held, self.accounts.store(&uuid)?))
    }

    // ---- skin ----

    /// `skin/` in the data folder: the profile skin's cache is there (`library::skins`).
    fn skin_dir(&self) -> PathBuf {
        self.ctx.layout.root().join("skin")
    }

    /// A skin read, upload or reset (`logouts`: the count when it was asked for). The sign-in,
    /// the call and the cache are made under the account lock, so a logout waits for them and
    /// then clears what they wrote. A read says nothing when it fails (offline at start: the
    /// cached skin stays); an upload or a reset always answers with [`BackendEvent::Skin`].
    async fn skin(&self, op: SkinOp, logouts: u64) {
        let what = match &op {
            SkinOp::Read => "read",
            SkinOp::Upload { .. } => "upload",
            SkinOp::Reset => "reset",
            SkinOp::SetCape { .. } => "cape",
            SkinOp::HideCape => "cape off",
        };
        let action = match &op {
            SkinOp::Read => None,
            SkinOp::Upload { .. } => Some(SkinAction::Upload),
            SkinOp::Reset => Some(SkinAction::Reset),
            SkinOp::SetCape { .. } => Some(SkinAction::CapeSet),
            SkinOp::HideCape => Some(SkinAction::CapeHide),
        };
        let logged_out = || self.logouts.load(Ordering::SeqCst) != logouts;
        let result = {
            let _account = self.account.lock().await;
            if logged_out() {
                return;
            }
            let uuid = std::sync::Mutex::new(String::new());
            let signed_in = |s: &Session| {
                self.log.line(&skin::sign_in_line(s, "refresh"));
                if let Ok(mut u) = uuid.lock() {
                    *u = s.uuid().to_string();
                }
            };
            let r = match self.primary_store().await {
                Ok((_held, store)) => {
                    let r = session::skin_call(&self.ctx, &store, &op, &signed_in).await;
                    self.log
                        .line(&format!("skin {what}: {}", skin::log_status(&r)));
                    // A cape the profile no longer owns: the list shown was stale, so it is read again (once, never
                    // on a 429).
                    match r {
                        Err(e) if SkinFailure::from(&e) == SkinFailure::CapeNotOwned => {
                            let again =
                                session::skin_call(&self.ctx, &store, &SkinOp::Read, &signed_in)
                                    .await;
                            self.log
                                .line(&format!("skin read: {}", skin::log_status(&again)));
                            if let Ok(skins) = &again {
                                let uuid = uuid.lock().map(|u| u.clone()).unwrap_or_default();
                                self.cache_skin(&uuid, skins).await;
                            }
                            Err(e)
                        }
                        r => r,
                    }
                }
                Err(e) => {
                    let r = Err(e);
                    self.log
                        .line(&format!("skin {what}: {}", skin::log_status(&r)));
                    r
                }
            };
            if let Ok(skins) = &r {
                let uuid = uuid.lock().map(|u| u.clone()).unwrap_or_default();
                self.cache_skin(&uuid, skins).await;
            }
            r
        };
        if logged_out() {
            return;
        }
        if let Err(e) = &result
            && e.kind() == ErrorKind::SignInAgain
        {
            // Microsoft refused the saved sign-in: the card stays, marked to sign in again.
            self.send_home();
        }
        if let Some(action) = action {
            let answer = result.map(|_| ()).map_err(|e| SkinFailure::from(&e));
            self.emit(BackendEvent::Skin(action, answer));
        }
    }

    /// Caches the profile's active skin of account `uuid` (`skin/profiles/<uuid>/profile.*`): the picture is
    /// downloaded only when its URL is new. No active skin forgets the cache. Says
    /// [`BackendEvent::SkinChanged`] when the cache changed.
    async fn cache_skin(&self, uuid: &str, skins: &skin::ProfileSkins) {
        self.cache_capes(uuid, skins).await;
        let Some(dir) = skin_cache::profile_dir(&self.skin_dir(), uuid) else {
            return;
        };
        let old = skin_cache::profile_meta(&dir);
        let Some(active) = &skins.skin else {
            if old.is_some() {
                skin_cache::clear_profile(&dir);
                self.emit(BackendEvent::SkinChanged);
                self.emit(self.faces(&self.accounts()));
            }
            return;
        };
        let meta = skin_cache::ProfileMeta {
            uuid: uuid.to_string(),
            url: active.url.clone(),
            slim: active.slim,
            cape: skins.active_cape().map(|c| c.alias.clone()),
        };
        let have_png = dir.join("profile.png").is_file();
        if old.as_ref() == Some(&meta) && have_png {
            return;
        }
        let same_picture = have_png
            && old
                .as_ref()
                .is_some_and(|o| o.url == meta.url && o.uuid == meta.uuid);
        let png = if same_picture {
            None
        } else {
            let r = skin::texture(&self.ctx, &active.url).await;
            self.log
                .line(&format!("skin picture: {}", skin::log_status(&r)));
            match r {
                Ok(png) => Some(png),
                Err(_) => return,
            }
        };
        match skin_cache::save_profile(&dir, &meta, png.as_deref()) {
            Ok(()) => {
                self.emit(BackendEvent::SkinChanged);
                self.emit(self.faces(&self.accounts()));
            }
            Err(e) => self.log.line(&format!("skin cache: {e}")),
        }
    }

    /// Caches the owned capes of account `uuid` (`skin/profiles/<uuid>/capes.*`): a picture is downloaded only when
    /// its cape is new, its URL changed or its file is gone (a failed download is tried again at the next read).
    /// Says [`BackendEvent::Capes`] when the cache changed.
    async fn cache_capes(&self, uuid: &str, skins: &skin::ProfileSkins) {
        let Some(dir) = skin_cache::profile_dir(&self.skin_dir(), uuid) else {
            return;
        };
        let old = skin_cache::capes_meta(&dir).unwrap_or_default();
        let metas: Vec<skin_cache::CapeMeta> = (skins.capes.iter())
            .map(|c| skin_cache::CapeMeta {
                id: c.id.clone(),
                alias: c.alias.clone(),
                url: c.url.clone(),
                active: c.active,
            })
            .collect();
        let mut pngs = Vec::new();
        for c in &skins.capes {
            let cached = old.iter().any(|o| o.id == c.id && o.url == c.url)
                && skin_cache::cape_png(&dir, &c.id).is_some_and(|p| p.is_file());
            if cached {
                continue;
            }
            let r = skin::cape_texture(&self.ctx, &c.url).await;
            self.log
                .line(&format!("cape picture: {}", skin::log_status(&r)));
            if let Ok(png) = r {
                pngs.push((c.id.clone(), png));
            }
        }
        let listed = skin_cache::capes_meta(&dir).is_some();
        if listed && old == metas && pngs.is_empty() {
            return;
        }
        match skin_cache::save_capes(&dir, &metas, &pngs) {
            Ok(()) => self.emit(self.capes()),
            Err(e) => self.log.line(&format!("cape cache: {e}")),
        }
    }

    /// The primary account's cached capes ([`BackendEvent::Capes`]).
    fn capes(&self) -> BackendEvent {
        let dir = (self.accounts.primary_uuid())
            .and_then(|uuid| skin_cache::profile_dir(&self.skin_dir(), &uuid));
        BackendEvent::Capes(dir.and_then(|d| skin_cache::owned_capes(&d)))
    }

    // ---- play ----

    /// `logouts` is the logout count when Play was asked for. Returns the job's last
    /// events (see `start_job`).
    async fn play(&self, logouts: u64, instance: &str, how: PlayHow) -> Vec<BackendEvent> {
        // An instance that is not there (removed meanwhile, or a bad name) starts nothing.
        // The default counts while it is to be made (a first start); once removed, never.
        let exists = (instance == DEFAULT_INSTANCE && instance::default_wanted(&self.ctx.layout))
            || instance::list(&self.ctx.layout).is_ok_and(|n| n.iter().any(|n| n == instance));
        if !exists {
            let e = Error::Config(format!("no instance named {instance}"));
            return vec![self.failure(Origin::Play, &e)];
        }
        self.set_target(instance);
        // The profile's skin from Play's own sign-in is cached beside the
        // install and the game, never before them (its picture is a download).
        let (signed_in_tx, signed_in_rx) = tokio::sync::oneshot::channel();
        let (last, ()) = tokio::join!(
            self.sign_in_and_play(logouts, instance, &how, signed_in_tx),
            self.cache_skin_from_play(signed_in_rx, logouts),
        );
        last
    }

    /// The profile's skin that Play's sign-in read (`signed_in`: its uuid and skins), cached like
    /// the start read's ([`Self::cache_skin`]) under the account lock. Nothing when Play never
    /// signed in or a logout came first.
    async fn cache_skin_from_play(
        &self,
        signed_in: tokio::sync::oneshot::Receiver<(String, skin::ProfileSkins)>,
        logouts: u64,
    ) {
        let Ok((uuid, skins)) = signed_in.await else {
            return;
        };
        let _account = self.account.lock().await;
        if self.logouts.load(Ordering::SeqCst) != logouts {
            return;
        }
        self.cache_skin(&uuid, &skins).await;
    }

    /// [`Self::play`] after its checks: the sign-in, the install and the game. The first sign-in
    /// that succeeds is handed to `to_skin_cache` and the game goes on at once.
    async fn sign_in_and_play(
        &self,
        logouts: u64,
        instance: &str,
        how: &PlayHow,
        to_skin_cache: tokio::sync::oneshot::Sender<(String, skin::ProfileSkins)>,
    ) -> Vec<BackendEvent> {
        let logged_out = || self.logouts.load(Ordering::SeqCst) != logouts;
        let mut to_skin_cache = Some(to_skin_cache);
        let mut last = Vec::new();
        // A session that expires during a long install is renewed once; a second expiry is
        // an error like any other.
        for attempt in 0..2 {
            let signed_in = {
                let _account = self.account.lock().await;
                if logged_out() {
                    return last;
                }
                // Offline only when the sign-in servers cannot be reached (below; review 1.0 F1): reachable, the game
                // gets a normal session and any other failure shows as itself.
                let r = session::sign_in_account(&self.ctx, &self.accounts, None).await;
                if let Ok(s) = &r
                    && !s.is_offline()
                {
                    self.log.line(&skin::sign_in_line(s, "refresh"));
                }
                r
            };
            // Logged out while signing in: the logout (which waited for the lock) clears
            // what this sign-in saved and reports; no game starts.
            if logged_out() {
                return last;
            }
            let session = match signed_in {
                Ok(session) => session,
                // The sign-in servers cannot be reached: narrow offline play with the primary's cached
                // profile, when it signed in on this device.
                // Never for a LAN game (alpha8): our server checks every player with Mojang's session server.
                Err(e) if pgl_core::auth::unreachable(&e) && how.lan() => {
                    self.log
                        .line(&format!("play, LAN: sign-in unreachable ({e})"));
                    return vec![self.failure(Origin::Play, &e)];
                }
                Err(e) if pgl_core::auth::unreachable(&e) => match self.offline_session() {
                    Some(s) => {
                        self.log
                            .line(&format!("play, sign-in unreachable ({e}): offline play"));
                        s
                    }
                    None => return vec![self.failure(Origin::Play, &e)],
                },
                // No account, or one Microsoft no longer accepts (its card stays, marked): back
                // to the sign-in screen.
                Err(e) if e.kind() == ErrorKind::SignInAgain => {
                    self.log.line(&format!("play, sign-in: {e}"));
                    last.extend(self.home_events());
                    last.push(BackendEvent::LoginFailed(Failure::from(&e)));
                    return last;
                }
                Err(e) => return vec![self.failure(Origin::Play, &e)],
            };
            if session.is_offline() && how.lan() {
                let e = Error::Config(LAN_OFFLINE.into());
                return vec![self.failure(Origin::Play, &e)];
            }
            if session.is_offline() {
                self.emit(BackendEvent::Offline);
            } else if let Some(tx) = to_skin_cache.take() {
                let _ = tx.send((session.uuid().to_string(), session.skins().clone()));
            }
            // The name may have changed since the last sign-in.
            self.emit(BackendEvent::Accounts(self.accounts()));
            match self
                .install_and_run(instance, &session, &logged_out, how)
                .await
            {
                Ok(exited) => {
                    last.extend(exited);
                    break;
                }
                Err(Error::Auth(AuthError::SessionExpired)) if attempt == 0 => {
                    self.log.line("play: the session expired, signing in again");
                }
                // The Java the player chose: the message names its row, not the versions' reset.
                Err(e @ Error::ChosenJava(_)) => {
                    self.log.line(&format!("play: {e}"));
                    last.push(BackendEvent::JavaRefused);
                    break;
                }
                // Offline, a game that is not installed yet cannot be: said plainly, not as a network error.
                Err(e) if session.is_offline() && e.kind() == ErrorKind::Network => {
                    self.log.line(&format!("play offline: {e}"));
                    last.push(BackendEvent::OfflineNotInstalled);
                    break;
                }
                Err(e) => {
                    last.push(self.failure(Origin::Play, &e));
                    break;
                }
            }
        }
        // The game is over: Home's Play is about what it starts now (the favourite, else
        // this one, just played).
        self.retarget();
        last.push(BackendEvent::Home(self.tile(&self.accounts())));
        last.extend(self.last_played());
        // A Play makes the default instance when there was none, and finds out when its
        // settings cannot be read: Zaawansowane shows either.
        last.push(self.instance_event());
        last
    }

    async fn install_and_run(
        &self,
        name: &str,
        session: &Session,
        logged_out: &(dyn Fn() -> bool + Sync),
        how: &PlayHow,
    ) -> Result<Vec<BackendEvent>> {
        let ctx = &self.ctx;
        if name == DEFAULT_INSTANCE && instance::ensure_default(ctx).await?.is_none() {
            return Err(Error::Config(format!("no instance named {name}")));
        }
        // A version move that was interrupted and cannot be undone yet: half a game never starts.
        pgl_core::packmove::recover(&ctx.layout, name)?;
        self.server_precheck(name, how)?;
        // A newer Java runtime, when Mojang has one. A failure here never blocks the game:
        // core keeps the runtime in use, and a missing install is `prepare`'s to make.
        let java = instance::update_java(ctx, name, |p| {
            self.emit(BackendEvent::JavaProgress(p));
        })
        .await;
        match java {
            Ok(_) => self.sweep_runtimes().await,
            Err(e) => self.log.line(&format!("java update at play: {e}")),
        }
        // The JVM's crash file into a folder of ours, never the game folder (it holds the token).
        let crash_dir = self.crash_dir();
        let own_dir = ctx.layout.instance(name)?.join(".minecraft");
        // A crash file an earlier launcher or session left in the game folder loses its token now.
        self.collect_crashes(name, &[own_dir.as_path()], &[]);
        // A pack's heap floor (Najlepsza grafika: 4 GB on a 16 GB machine) where the player set no heap.
        let settings = crate::settings::AppSettings::load(&ctx.layout);
        let opts = launch::PlanOpts {
            heap_floor_mb: (instance::load(&ctx.layout, name).ok())
                .and_then(|c| crate::library::packs::heap_floor_mb(c.pack.as_deref())),
            crash_dir: crash_dir.clone(),
            // The device's „MangoHud” (launcher.toml); core leaves it out where it does not apply.
            mangohud: settings.mangohud,
            // „Rozdzielczość gry” (launcher.toml, by the game): counts in Steam's gaming mode only.
            game_height: settings.game_height.get(name).copied(),
            // No gamescope around the game, whatever an older file of the game says (the option left the settings).
            no_gamescope: true,
            ..launch::PlanOpts::default()
        };
        let mut plan = launch::prepare_with(ctx, name, session, &self.host, &opts, |p| {
            self.emit(BackendEvent::Progress(p));
        })
        .await?;
        // The game's own launch options (Zaawansowane → Opcje uruchamiania) are named in the log: the command line up
        // to java (the wrappers; java's own arguments hold the token) and the variables' names.
        if let Ok(cfg) = instance::load(&ctx.layout, name)
            && (!cfg.wrapper.is_empty() || !cfg.env.is_empty() || !cfg.extra_jvm_args.is_empty())
        {
            self.log.line(&own_options_line(&plan, &cfg));
        }
        // A pre-1.6 game with our join mod joins online-mode servers through the launcher (its key in its
        // environment only, redacted from its log); the ticket is revoked when it is dropped, on every way out.
        let join = self.join_ticket(name, session).await;
        if let Some(t) = &join {
            t.attach(&mut plan);
        }
        // Windows: the game reads its pad through the launcher's pad bridge (any pad: a single game picks
        // the first, as on Linux); its key in its environment only, revoked when this is dropped after the game.
        // Not with the pad's support off (a LAN-only jar binds no pad, so no helper).
        let _bridge = (ctx.layout.instance(name))
            .is_ok_and(|d| pgl_core::pad::pad_active(&d))
            .then(|| self.bridge_ticket(&mut plan, None))
            .flatten();
        // A logout during the install: what was downloaded stays, the game does not start.
        if logged_out() {
            return Ok(Vec::new());
        }
        // Mods that cannot load together: Fabric would stop in a window a pad cannot answer.
        let game_dir = ctx.layout.instance(name)?.join(".minecraft");
        if let Some(blocked) = super::mods_blocked(&ctx.layout, name, &game_dir) {
            self.log
                .line(&format!("play: mods cannot load together: {blocked:?}"));
            return Ok(vec![blocked]);
        }
        self.game_language(name, &[game_dir.as_path()]);
        let warnings = plan.warnings.clone();
        let log = fresh_game_log(&ctx.layout, name, SystemTime::now())?;
        // „Otwórz na LAN” / a LAN game (alpha8): our server for the world, or the announced address, joined at start.
        // Last before the game, so nothing after the server's start can fail before the game and its finish.
        // „Dołącz” on a server: the game started straight into it.
        self.server_play(name, how, &mut plan)?;
        let old_host =
            (self.lan_play(name, session, how, join.is_some(), &game_dir, &mut plan)).await?;
        let (game_stop, forward) = self.game_stop.begin(&self.stop);
        let exited = run_child(
            &self.events,
            &self.pad_paused,
            &self.game_running,
            &game_stop,
            plan,
            &log,
            &[session.access_token()],
        )
        .await;
        if let Some((host, back)) = old_host {
            self.finish_old_server(host, back, "play, LAN").await;
        }
        drop(join);
        forward.abort();
        self.game_stop.end();
        // The game's own full screen, off for a start drawn smaller than the screen („Rozdzielczość gry”), is on again.
        if let Err(e) = pgl_core::split::restore_overrides(&game_dir) {
            self.log.line(&format!("play: options.txt: {e}"));
        }
        let exited = exited?;
        // Fabric's own refusal, read from the game's log, after its exit.
        let why = match &exited {
            Some(BackendEvent::GameExited { code, log }) => {
                super::game_reached(&game_dir, log);
                super::failed_why(*code, log)
            }
            _ => None,
        };
        let mut dirs: Vec<&std::path::Path> = vec![game_dir.as_path()];
        dirs.extend(crash_dir.as_deref());
        let crash = self
            .collect_crashes(name, &dirs, &[session.access_token().expose()])
            .pop()
            .map(BackendEvent::GameCrashReport);
        // What the start could not set up (gamescope) is told once the launcher has the
        // screen back: a toast under the game is never seen.
        Ok(exited
            .into_iter()
            .chain(why)
            .chain(crash)
            .chain((!warnings.is_empty()).then_some(BackendEvent::Warnings(warnings)))
            .collect())
    }

    /// What single Play adds for a LAN game (alpha8), after the plan and the join ticket: for „Otwórz na LAN” our
    /// server for the world `world` of this game, bound to the network and announced, and the game joined to it on
    /// loopback (returned, to be finished after the game); for a LAN game the announced address joined at start.
    /// Refused plainly: a game that is not pre-1.3 with our join mod (`has_join`: it got a ticket), a world or an
    /// address that does not pass the split's own checks, an offline session.
    async fn lan_play(
        &self,
        name: &str,
        session: &Session,
        how: &PlayHow,
        has_join: bool,
        game_dir: &std::path::Path,
        plan: &mut launch::LaunchPlan,
    ) -> Result<Option<(oldlan::Host, PathBuf)>> {
        use pgl_core::split as sp;
        if !how.lan() {
            return Ok(None);
        }
        if session.is_offline() {
            return Err(Error::Config(LAN_OFFLINE.into()));
        }
        if !pgl_core::pad::lan_wanted(self.ctx.layout.root()) {
            return Err(Error::Config(
                "Gra w sieci LAN jest wyłączona w Bibliotece – włącz ją, żeby grać w sieci LAN."
                    .into(),
            ));
        }
        let cfg = instance::load(&self.ctx.layout, name)?;
        if !oldlan::lan_hostable(&cfg.minecraft) || !has_join {
            return Err(Error::Config(format!(
                "Gra w sieci LAN przez launcher jest dla starych wersji (Alfa, Beta, 1.0–1.2.5) z naszym modem \
                 dołączania; „{name}” to Minecraft {}.",
                cfg.minecraft
            )));
        }
        let plain = plain_args(plan);
        let (to, host) = match how {
            PlayHow::HostLan { world } => {
                if !sp::valid_world_folder(world) {
                    return Err(Error::Config("Tego świata nie da się otworzyć.".into()));
                }
                let inst = instance::installed(&self.ctx.layout, name)?
                    .ok_or_else(|| Error::Config(format!("no instance named {name}")))?;
                let who = oldlan::lan_who(&cfg.minecraft, session.name())?;
                let (h, back) = self
                    .start_old_server(name, &inst, &cfg, game_dir, Some(world), who, "play, LAN")
                    .await?;
                (format!("127.0.0.1:{}", oldlan::port(&h)), Some((h, back)))
            }
            PlayHow::JoinLan { address } => {
                if !sp::valid_server_address(address) {
                    return Err(Error::Config("Tego serwera nie da się otworzyć.".into()));
                }
                self.log.line(&format!("play, LAN: joining {address}"));
                (address.clone(), None)
            }
            PlayHow::Online | PlayHow::Server { .. } => return Ok(None),
        };
        let late = self.joins_late(name, &cfg)?;
        let args = server_join_args(&cfg.minecraft, &to, &plain, late)?;
        plan.args.extend(args.into_iter().map(launch::Arg::Plain));
        Ok(host)
    }

    /// Whether game `name` (its settings `cfg`) joins a server through our jar's late join (`pad::joins_late`).
    fn joins_late(&self, name: &str, cfg: &instance::InstanceConfig) -> Result<bool> {
        Ok(pgl_core::pad::joins_late(
            &cfg.minecraft,
            cfg.fabric_loader.as_deref(),
            pgl_core::pad::wanted(&self.ctx.layout.instance(name)?),
        ))
    }

    /// „Dołącz” on a server, before anything is installed: a refusal that does not need the game's arguments (an
    /// address that is no server's, a game that crashes when it connects at start and has no late join) comes before
    /// a download, not after it. The rest is [`Self::server_play`]'s.
    fn server_precheck(&self, name: &str, how: &PlayHow) -> Result<()> {
        let PlayHow::Server { address } = how else {
            return Ok(());
        };
        if !pgl_core::split::valid_server_address(address) {
            return Err(Error::Config(SERVER_UNUSABLE.into()));
        }
        let cfg = instance::load(&self.ctx.layout, name)?;
        if pgl_core::split::connects_too_early(&cfg.minecraft) && !self.joins_late(name, &cfg)? {
            return Err(Error::Config(early_connect_refusal(&cfg.minecraft)));
        }
        Ok(())
    }

    /// „Dołącz” on a server: the game's arguments that start it straight into the server ([`server_join_args`]),
    /// added to `plan`; refused plainly where the game's version takes no server at start.
    fn server_play(&self, name: &str, how: &PlayHow, plan: &mut launch::LaunchPlan) -> Result<()> {
        let PlayHow::Server { address } = how else {
            return Ok(());
        };
        let cfg = instance::load(&self.ctx.layout, name)?;
        let late = self.joins_late(name, &cfg)?;
        let args = server_join_args(&cfg.minecraft, address, &plain_args(plan), late)?;
        self.log.line(&format!("play: joining server {address}"));
        plan.args.extend(args.into_iter().map(launch::Arg::Plain));
        Ok(())
    }

    /// The folder the JVM writes its crash file into (`-XX:ErrorFile`): `$XDG_RUNTIME_DIR/playergency-crash`
    /// (tmpfs, 0700), else `logs/crash-raw` (0700). `None` when neither can be made: the JVM then writes into the
    /// game folder, which [`Self::collect_crashes`] cleans after the game.
    fn crash_dir(&self) -> Option<PathBuf> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("playergency-crash"));
        let fallback = self.ctx.layout.logs().join("crash-raw");
        runtime
            .into_iter()
            .chain([fallback])
            .find(|d| pgl_core::split::make_private_dir(d).is_ok())
    }

    /// Every JVM crash file in `dirs` as a redacted copy in `logs/` (`pgl_core::crashfile::collect`); the copies,
    /// newest last. Failures are logged.
    fn collect_crashes(
        &self,
        name: &str,
        dirs: &[&std::path::Path],
        tokens: &[&str],
    ) -> Vec<PathBuf> {
        let (got, errors) =
            pgl_core::crashfile::collect(dirs, &self.ctx.layout.logs(), name, tokens);
        for e in errors {
            self.log.line(&format!("crash file: {e}"));
        }
        for p in &got {
            self.log.line(&format!(
                "crash file: the JVM crashed; redacted report {}",
                p.display()
            ));
        }
        got
    }

    /// „Język gry” before a start (`pgl_core::gamelang`): a language the player picked in game in any of `dirs`
    /// becomes the pack's setting (saved, and Zaawansowane hears of it), then every folder gets the pack's language
    /// or the launcher's. Never stops a start.
    fn game_language(&self, name: &str, dirs: &[&std::path::Path]) {
        let layout = &self.ctx.layout;
        let Ok(mut cfg) = instance::load(layout, name) else {
            return;
        };
        let launcher = AppSettings::load(layout)
            .with_env_lang(|k| std::env::var(k).ok())
            .lang;
        let (found, errors) = pgl_core::gamelang::prepare(
            dirs,
            cfg.game_lang.as_deref(),
            crate::settings::lang_code(launcher),
            &cfg.minecraft,
        );
        for e in errors {
            self.log.line(&format!("game language: {e}"));
        }
        if let Some(code) = found {
            self.log.line(&format!(
                "game language: {name} keeps {code} (chosen in game)"
            ));
            cfg.game_lang = Some(code);
            match instance::save(layout, &cfg) {
                Ok(()) if name == self.target() => self.send_instance(),
                Ok(()) => {}
                Err(e) => self.log.line(&format!("game language: {e}")),
            }
        }
    }

    /// A split-screen session: the device's tools, every player's session
    /// refreshed one at a time (a failure names its player and nothing starts), the install, each player's folder
    /// and overrides, the session's files, then sway – whose agent starts every game at once – run as a game.
    /// After it: the players' overrides restored, the session folder removed, one summary line per player.
    async fn split(&self, logouts: u64, req: super::SplitRequest) -> Vec<BackendEvent> {
        use pgl_core::split as sp;
        let fail = |player: Option<u8>, message: String| {
            self.log
                .line(&format!("split: player {player:?}: {message}"));
            vec![BackendEvent::SplitFailed { player, message }]
        };
        if req.players.first().is_some_and(|p| p.guest) {
            let lang = AppSettings::load(&self.ctx.layout)
                .with_env_lang(|k| std::env::var(k).ok())
                .lang;
            return fail(
                Some(1),
                crate::i18n::t(lang, crate::i18n::Str::SplitGuestHost).into(),
            );
        }
        // sway and gamescope: the Flatpak's own (/app/bin), the system's (AUR, the installed binary), or a test
        // host's prefix (PGL_SPLIT_TOOLS).
        // The installed binary's own sway (SteamOS and Bazzite have none; their system is read-only).
        // Windows: no compositor; every game places its own window (`split::direct`). Other systems:
        // none.
        if cfg!(not(any(target_os = "linux", windows))) {
            return fail(
                None,
                "Podzielony ekran działa na Linuksie i Windows.".into(),
            );
        }
        #[cfg(target_os = "linux")]
        match crate::sway_bundle::ensure(&self.ctx.layout) {
            Some(Ok(dir)) => sp::set_bundled(&dir),
            Some(Err(e)) => self.log.line(&format!("split: own sway: {e}")),
            None => {}
        }
        if cfg!(target_os = "linux") {
            let path = std::env::var("PATH").unwrap_or_default();
            let found = |tool: &str| {
                let p = sp::tool(tool);
                std::path::Path::new(&p).is_absolute()
                    || pgl_core::preflight::tool_on_path(&p, &path)
            };
            if !found("sway") {
                return fail(None, sp::NEEDS_SWAY.into());
            }
            // splitall: no gamescope per player; an X11 game and the pick screen get their own Xwayland.
            if !found("Xwayland") {
                return fail(None, sp::NEEDS_XWAYLAND.into());
            }
            if old_chain() && !found("gamescope") {
                return fail(None, "Podzielony ekran wymaga programu gamescope.".into());
            }
        }
        let slots: Vec<sp::Slot> = (req.players.iter().enumerate())
            .map(|(i, p)| sp::Slot {
                player: u8::try_from(i + 1).unwrap_or(u8::MAX),
                // The pad's gyro node with it (a DualSense's motion sensors), for the mod's gyro aiming. Windows: the
                // XInput pin alone.
                pad_nodes: if cfg!(windows) {
                    p.pad_nodes.clone()
                } else {
                    sp::with_motion(std::path::Path::new("/sys/class/input"), &p.pad_nodes)
                },
                keyboard_mouse: p.keyboard_mouse,
                kbm_nodes: p.kbm_nodes.clone(),
            })
            .collect();
        if let Err(e) = sp::check_slots(&slots) {
            return fail(None, e);
        }
        if let Err(e) = quick_play(&req.world) {
            return fail(None, e);
        }
        // Windows has no XDG_RUNTIME_DIR: the session folder goes under the launcher's own folder (`run/`).
        let runtime = if cfg!(windows) {
            self.ctx.layout.root().join("run").display().to_string()
        } else {
            let Ok(r) = std::env::var("XDG_RUNTIME_DIR") else {
                return fail(None, "Brak XDG_RUNTIME_DIR.".into());
            };
            r
        };
        // One at a time: up to four refresh tokens rotate here (accounts lock inside).
        let mut sessions = Vec::new();
        for (i, p) in req.players.iter().enumerate() {
            let n = u8::try_from(i + 1).unwrap_or(u8::MAX);
            let _account = self.account.lock().await;
            if self.logouts.load(Ordering::SeqCst) != logouts {
                return Vec::new();
            }
            // A guest refreshes from the memory store its sign-in left (never the accounts folder).
            let guest = (p.guest)
                .then(|| self.guests.lock().ok()?.get(&p.uuid).cloned())
                .flatten();
            let signed = match (p.guest, guest) {
                (true, Some(store)) => session::sign_in_saved(&self.ctx, store.as_ref()).await,
                (true, None) => Err(pgl_core::AuthError::NotSignedIn.into()),
                (false, _) => {
                    session::sign_in_account(&self.ctx, &self.accounts, Some(&p.uuid)).await
                }
            };
            match signed {
                Ok(s) => {
                    self.log.line(&skin::sign_in_line(&s, "split refresh"));
                    sessions.push(s);
                }
                Err(e) => return fail(Some(n), e.to_string()),
            }
        }
        // The pads' ports remember their accounts (preselection next time; never a binding).
        if let Ok(held) = self.accounts.lock().await {
            for p in &req.players {
                if let Some(hint) = p.pad_hint.as_ref().filter(|_| !p.guest)
                    && let Err(e) = self.accounts.remember_pad(&held, hint, &p.uuid)
                {
                    self.log.line(&format!("split: pad hint: {e}"));
                }
            }
            self.emit(BackendEvent::PadHints(
                self.accounts.pad_hints().into_iter().collect(),
            ));
        }
        match self.split_run(&req, &slots, &sessions, &runtime).await {
            Ok(events) => events,
            Err(e) => fail(None, e.to_string()),
        }
    }

    async fn split_run(
        &self,
        req: &super::SplitRequest,
        slots: &[pgl_core::split::Slot],
        sessions: &[Session],
        runtime: &str,
    ) -> Result<Vec<BackendEvent>> {
        use pgl_core::split as sp;
        let ctx = &self.ctx;
        // Player 1's game names the session (its world, the session log); every player runs its own.
        let name = req.host_instance();
        if sessions.len() != req.players.len() || sessions.is_empty() {
            return Err(Error::Config("no players".into()));
        }
        // Every distinct game installed or checked before anything starts, in player order; a failure is its
        // players' cards' (each its own `SplitFailed`), and nothing starts.
        struct Game {
            name: String,
            inst: instance::Installed,
            cfg: InstanceConfig,
            dir: PathBuf,
        }
        let mut games: Vec<Game> = Vec::new();
        for g in req.instances() {
            let of: Vec<u8> = (req.players.iter().enumerate())
                .filter(|(_, p)| p.instance == g)
                .map(|(i, _)| u8::try_from(i + 1).unwrap_or(u8::MAX))
                .collect();
            let first = usize::from(of[0] - 1);
            self.emit(BackendEvent::SplitPreparing(of.clone()));
            let ready = async {
                if g == DEFAULT_INSTANCE && instance::ensure_default(ctx).await?.is_none() {
                    return Err(Error::Config(format!("no instance named {g}")));
                }
                // As in Play: a version move left half undone never starts ([`HALF_MOVED`]).
                if let Err(e) = pgl_core::packmove::recover(&ctx.layout, g) {
                    return Err(match e {
                        Error::HalfMoved { .. } => Error::Config(HALF_MOVED.into()),
                        e => e,
                    });
                }
                let inst = launch::ensure_installed(ctx, g, &sessions[first], |p| {
                    self.emit(BackendEvent::Progress(p));
                })
                .await?;
                let cfg = instance::load(&ctx.layout, g)?;
                let dir = ctx.layout.instance(g)?;
                Ok::<_, Error>((inst, cfg, dir))
            }
            .await;
            match ready {
                Ok((inst, cfg, dir)) => games.push(Game {
                    name: g.to_string(),
                    inst,
                    cfg,
                    dir,
                }),
                Err(e) => {
                    let message = e.to_string();
                    self.log
                        .line(&format!("split: {g} for players {of:?}: {message}"));
                    return Ok((of.into_iter())
                        .map(|n| BackendEvent::SplitFailed {
                            player: Some(n),
                            message: message.clone(),
                        })
                        .collect());
                }
            }
        }
        // Every game ready: no card is preparing any more.
        self.emit(BackendEvent::SplitPreparing(Vec::new()));
        let game_of = |i: usize| -> &Game {
            let wanted = req.players[i].instance.as_str();
            games.iter().find(|g| g.name == wanted).unwrap_or(&games[0])
        };
        // Same version for all: LAN join and the join button as before; different versions meet only on a server.
        let versions: Vec<&str> = (0..req.players.len())
            .map(|i| game_of(i).cfg.minecraft.as_str())
            .collect();
        // A game with our join mod (pre-1.3) plays on our old server (`oldlan::split_who`: which, or the refusal).
        let old = (0..req.players.len())
            .any(|i| pgl_core::pad::carries_join(&ctx.layout, &game_of(i).cfg));
        let old_who = if old {
            Some(oldlan::split_who(
                &versions,
                (0..req.players.len())
                    .all(|i| pgl_core::pad::carries_join(&ctx.layout, &game_of(i).cfg)),
                sessions.iter().all(|s| !s.is_offline()),
                sessions
                    .first()
                    .map(|s| s.name().to_string())
                    .unwrap_or_default(),
                req.lan,
            )?)
        } else {
            None
        };
        let lan = !old && sp::lan_join(&versions);
        if !lan && !old {
            self.log.line(&format!(
                "split: players on {versions:?}: no LAN join this session (a server that takes both)"
            ));
        }
        let primary = self.accounts.primary_uuid();
        let players = u8::try_from(slots.len()).unwrap_or(0);
        let device = sp::Device::of(&self.host);
        let id = format!(
            "{}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            std::process::id()
        );
        let dir = sp::SessionDir::new(std::path::Path::new(runtime), &id).map_err(Error::Config)?;
        // The session folder (its specs hold tokens until each game starts) goes on every way out of here.
        struct Gone(PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _gone = Gone(dir.root.clone());
        let io = |e: std::io::Error| Error::Config(e.to_string());
        // Split is played with pads: the pad profile's first options for each player's own folder.
        let comfort = pgl_core::comfort::defaults(
            pgl_core::comfort::select(true, self.host.is_steam_deck, self.host.gaming_mode),
            self.host.total_ram_mb,
        );
        // Three passes, so no step sees another's half-done state. 1: every folder made and as the player left it
        // (a session that never ended restored; a crash file an earlier start left loses its token now, and is not
        // taken for this session's crash). 2: every non-primary folder gets its own game's pack (its sources in that
        // game's `.minecraft` carry no session override yet), then „Język gry” per game over its players' folders (a
        // change in any is that pack's for all of them). 3, the loop below: the session's overrides and each plan.
        let mut folders = Vec::new();
        for (i, s) in sessions.iter().enumerate() {
            let g = game_of(i);
            let is_primary = primary.as_deref() == Some(s.uuid());
            let game_dir = sp::game_dir(&g.dir, s.uuid(), is_primary).map_err(Error::Config)?;
            sp::make_player_dirs(&g.dir, &game_dir, is_primary).map_err(io)?;
            launch::prepare_game_dir(ctx, &g.inst, &g.cfg, &game_dir, &self.host)?;
            sp::restore_overrides(&game_dir).map_err(io)?;
            self.collect_crashes(&g.name, &[game_dir.as_path()], &[]);
            folders.push((game_dir, is_primary));
        }
        for (i, (game_dir, is_primary)) in folders.iter().enumerate() {
            for e in prepare_player_folder(&game_of(i).dir, game_dir, *is_primary, &comfort) {
                self.log.line(&format!("split: player {}: {e}", i + 1));
            }
        }
        for g in &games {
            let refs: Vec<&std::path::Path> = (folders.iter().enumerate())
                .filter(|(i, _)| game_of(*i).name == g.name)
                .map(|(_, (d, _))| d.as_path())
                .collect();
            self.game_language(&g.name, &refs);
        }
        // The old server (slice 3): installed, the host's world copied in (player 1's picked world; „Nowy świat”
        // and the menu: a new world the server makes, which goes into player 1's saves as „Gra dzielona…” after a
        // clean stop), started and ready before any game starts. Every player's game then connects to it at start.
        // A split set to join a server joins that one (with the players' join tickets), and starts none.
        let mut tickets: Vec<oldlan::Ticket> = Vec::new();
        let mut old_host: Option<(oldlan::Host, PathBuf)> = None;
        if let Some(who) = old_who.filter(|_| !matches!(req.world, super::SplitWorld::Server(_))) {
            let g = game_of(0);
            let world = match quick_play(&req.world).map_err(Error::Config)? {
                Some(sp::QuickPlay::World(folder)) => Some(folder),
                _ => None,
            };
            old_host = Some(
                self.start_old_server(
                    &g.name,
                    &g.inst,
                    &g.cfg,
                    &folders[0].0,
                    world.as_deref(),
                    who,
                    "split",
                )
                .await?,
            );
        }
        let mut players_spec = Vec::new();
        let mut game_dirs = Vec::new();
        for (i, ((slot, s), (game_dir, is_primary))) in
            slots.iter().zip(sessions).zip(&folders).enumerate()
        {
            let g = game_of(i);
            let (n, is_primary) = (slot.player, *is_primary);
            let game_dir = game_dir.clone();
            let o = sp::overrides(device, players);
            sp::apply_overrides(&game_dir, &o, n).map_err(io)?;
            game_dirs.push(game_dir.clone());
            // The table's heap, raised to this player's pack floor where it counts.
            let floor = crate::library::packs::heap_floor_mb(g.cfg.pack.as_deref());
            let opts = launch::PlanOpts {
                game_dir: Some(game_dir.clone()),
                heap_mb: Some(sp::player_heap_mb(o.heap_mb, floor, &self.host)),
                bare: true,
                heap_floor_mb: None,
                // The player's own spec folder: bound into its sandbox only, removed with the session.
                crash_dir: Some(dir.launch_of(n)),
                // Split's sandbox binds the launcher's runtimes only, and no overlay over the tiles.
                mangohud: false,
                java: None,
                // The session's output has the size (`SplitRequest::outer`), its tiles follow.
                game_height: None,
                no_gamescope: true,
            };
            let mut plan = launch::plan_in(&ctx.layout, &g.inst, &g.cfg, s, &self.host, &opts)?;
            if !is_primary {
                // Its own natives folder (`launch::split_natives`), which LWJGL unpacks into.
                let natives = launch::split_natives(
                    &ctx.layout.instance(&g.name)?.join("natives"),
                    &game_dir,
                );
                std::fs::create_dir_all(&natives).map_err(io)?;
            }
            let qp = match &old_host {
                Some((h, _)) => Some(sp::QuickPlay::Server(format!(
                    "127.0.0.1:{}",
                    oldlan::port(h)
                ))),
                None => quick_play(&req.world).map_err(Error::Config)?,
            };
            if let Some(sp::QuickPlay::World(folder)) = &qp
                && n == 1
                && !game_dir.join("saves").join(folder).is_dir()
            {
                return Err(Error::Config(format!("Nie ma świata „{folder}” gracza 1.")));
            }
            let plain: Vec<String> = (plan.args.iter())
                .filter_map(|a| match a {
                    launch::Arg::Plain(v) => Some(v.clone()),
                    launch::Arg::Secret(_) => None,
                })
                .collect();
            if let Some(tile) = sp::layout_in(players, req.outer.0, req.outer.1, req.layout)
                .iter()
                .find(|t| t.player == n)
            {
                plan.args.extend(
                    sp::window_args(tile, &plain)
                        .into_iter()
                        .map(launch::Arg::Plain),
                );
                if cfg!(windows) {
                    // The game places its own borderless window on its tile (a JVM property, before the main class).
                    plan.args
                        .insert(0, launch::Arg::Plain(sp::tile_prop(tile, req.outer)));
                }
            }
            if n == 1 && req.world == super::SplitWorld::NewWorld && !old {
                // „Nowy świat”: the pad mod opens the create-world screen (a JVM property, before the main class; a
                // split plan is `bare`, so its program is java and its first argument the JVM's, as `game_props`).
                plan.args
                    .insert(0, launch::Arg::Plain(sp::new_world_prop()));
            }
            // 1.14–1.16.5 and their snapshots crash when they connect at start: our jar joins after the first
            // resource load (`sp::LATE_JOIN_ARG`); without it such a game is refused, not started into a crash.
            let late = pgl_core::pad::joins_late(
                &g.cfg.minecraft,
                g.cfg.fabric_loader.as_deref(),
                pgl_core::pad::wanted(&g.dir),
            );
            let join = sp::join_args(n, qp.as_ref(), &g.cfg.minecraft, &plain, late);
            if join.is_empty()
                && matches!(qp, Some(sp::QuickPlay::Server(_)))
                && sp::connects_too_early(&g.cfg.minecraft)
            {
                return Err(Error::Config(early_connect_refusal(&g.cfg.minecraft)));
            }
            plan.args.extend(join.into_iter().map(launch::Arg::Plain));
            if old {
                // Its own join ticket: in its environment only, through the exec spec (`ExecSpec::env`); alive until
                // the session ends, so a rejoin's rewritten spec still joins.
                let Some(t) = self.join_ticket(&g.name, s).await else {
                    return Err(Error::Config(format!(
                        "Gracz {n} nie dostał przepustki do serwera (kanał logowania)."
                    )));
                };
                t.attach(&mut plan);
                tickets.push(t);
            }
            let log = fresh_game_log(
                &ctx.layout,
                &format!("{}-gracz{n}", g.name),
                SystemTime::now(),
            )?;
            // The instance's mods and packs as hard links in the player's own folder (the sandbox's read-only binds
            // before stage 4b).
            let t = std::time::Instant::now();
            let m = sp::mirror_shared(&g.dir, &game_dir, is_primary).map_err(io)?;
            if !is_primary {
                self.log.line(&format!(
                    "split: player {n}: shared folders {} kept, {} linked, {} copied, {} removed in {} ms",
                    m.kept,
                    m.linked,
                    m.copied,
                    m.removed,
                    t.elapsed().as_millis()
                ));
            }
            players_spec.push(sp::SessionPlayer {
                slot: slot.clone(),
                plan,
                game_dir,
                game_log: log,
                name: s.name().to_string(),
            });
        }
        let names: Vec<String> = players_spec.iter().map(|p| p.name.clone()).collect();
        let logs: Vec<PathBuf> = players_spec.iter().map(|p| p.game_log.clone()).collect();
        let secrets: Vec<&pgl_core::secret::Secret> =
            sessions.iter().map(|s| s.access_token()).collect();
        let exited = if cfg!(windows) {
            self.split_direct(&dir, players_spec, players, lan, name, &secrets)
                .await
        } else {
            self.split_sway(&dir, players_spec, req, players, lan, name, &secrets)
                .await
        };
        self.split_end(
            exited, old_host, tickets, &dir, players, &names, &logs, &game_dirs, sessions, name,
        )
        .await
    }

    /// Windows: every player's game a direct child (`split::direct`), each with the session's properties
    /// (its XInput pin, its share folder, the ports) before its main class; „Zakończ grę” asks every game at once.
    async fn split_direct(
        &self,
        dir: &pgl_core::split::SessionDir,
        players_spec: Vec<pgl_core::split::SessionPlayer>,
        players: u8,
        lan: bool,
        name: &str,
        secrets: &[&pgl_core::secret::Secret],
    ) -> Result<Option<BackendEvent>> {
        use pgl_core::split as sp;
        let io = |e: std::io::Error| Error::Config(e.to_string());
        dir.create(players).map_err(io)?;
        let port_base = sp::pick_port_base(players);
        let mut bridges: Vec<pgl_core::padbridge::Ticket> = Vec::new();
        let direct: Vec<sp::direct::DirectPlayer> = (players_spec.into_iter())
            .map(|p| {
                let n = p.slot.player;
                let pad = p.slot.pad_nodes.first().map(PathBuf::as_path);
                let mut plan = p.plan;
                let props = sp::game_props(n, pad, &dir.share_of(n), port_base, pad.is_some());
                for (i, v) in props.into_iter().enumerate() {
                    plan.args.insert(i, launch::Arg::Plain(v));
                }
                // Its own pad through the pad bridge, bound to the slot's pad: the game cannot open
                // another player's. The keyboard player gets none.
                if let Some(pin) = pad.and_then(|p| p.to_str()) {
                    bridges.extend(self.bridge_ticket(&mut plan, Some(pin)));
                }
                let share_files = (1..=players)
                    .flat_map(|to| {
                        sp::SHARE_KINDS
                            .iter()
                            .map(move |k| dir.share_of(to).join(format!("{k}-{n}.json")))
                    })
                    .collect();
                sp::direct::DirectPlayer {
                    player: n,
                    plan,
                    log: p.game_log,
                    share_files,
                }
            })
            .collect();
        let log = fresh_game_log(
            &self.ctx.layout,
            &format!("{name}-split"),
            SystemTime::now(),
        )?;
        let (game_stop, forward) = self.game_stop.begin(&self.stop);
        let share = dir.share();
        let exited = run_direct(
            &self.events,
            &self.pad_paused,
            &self.game_running,
            &game_stop,
            direct,
            &dir.state(),
            lan.then_some((share.as_path(), players)),
            &log,
            secrets,
        )
        .await;
        drop(bridges);
        forward.abort();
        exited
    }

    /// Linux: sway, whose agent starts every game at once (each in its gamescope), run as one game.
    #[allow(clippy::too_many_arguments)]
    async fn split_sway(
        &self,
        dir: &pgl_core::split::SessionDir,
        players_spec: Vec<pgl_core::split::SessionPlayer>,
        req: &super::SplitRequest,
        players: u8,
        lan: bool,
        name: &str,
        secrets: &[&pgl_core::secret::Secret],
    ) -> Result<Option<BackendEvent>> {
        use pgl_core::split as sp;
        let ctx = &self.ctx;
        let io = |e: std::io::Error| Error::Config(e.to_string());
        // Linux: each pad player's game reaches the launcher's helper for its own pad only (rumble, gyro and
        // axis ranges for the games without ioctl); the keyboard player gets none. Kept for the whole session, so a
        // rejoin's rewritten spec (the same environment) still works.
        let mut players_spec = players_spec;
        let mut _bridges: Vec<pgl_core::padbridge::Ticket> = Vec::new();
        for p in &mut players_spec {
            if let Some(pin) = p.slot.pad_nodes.first().and_then(|n| n.to_str()) {
                _bridges.extend(self.bridge_ticket(&mut p.plan, Some(pin)));
            }
        }
        let (env, env_remove) = match std::env::var("XDG_CONFIG_HOME") {
            Ok(v) => (vec![("XDG_CONFIG_HOME".to_string(), v)], Vec::new()),
            Err(_) => (Vec::new(), vec!["XDG_CONFIG_HOME".to_string()]),
        };
        let spec = sp::SessionSpec {
            dir: dir.clone(),
            host_root: None,
            players: players_spec,
            outer: req.outer,
            layout: req.layout,
            exe: std::env::current_exe().map_err(io)?,
            sway: sp::tool("sway"),
            gamescope: sp::tool("gamescope"),
            // Each player by its game (splitall); a developer's `PGL_SPLIT_CHAIN=gamescope` the old chain.
            chain: old_chain().then_some(sp::Chain::Gamescope),
            port_base: sp::pick_port_base(players),
            log: None,
            runtime: Some(dir.run()),
            steam_game: None,
            env,
            env_remove,
            render: None,
            // A desktop opens sway as an ordinary window; Gaming Mode's gamescope shows it full screen anyway.
            fullscreen: !self.host.gaming_mode,
            lan,
            // Each own-keyboard player's layout follows the launcher's language.
            keys: sp::seats::KeyLayout::for_lang(crate::settings::lang_code(
                AppSettings::load(&self.ctx.layout)
                    .with_env_lang(|k| std::env::var(k).ok())
                    .lang,
            )),
        };
        let sway = sp::write_session(&spec).map_err(Error::Config)?;
        // A player who left asks for a new start on his tile (`split::rejoin`): by default his tile's pick screen
        // answers; `PGL_SPLIT_REJOIN=auto` answers at once with the same pack and account (the exec spec written
        // again, its token still the session's), `off` asks nobody.
        let mode = sp::rejoin::mode(std::env::var(sp::rejoin::ENV).ok().as_deref());
        let rejoin_watch = (mode != sp::rejoin::Mode::Off).then(|| {
            let (spec, state, log) = (std::sync::Arc::new(spec), dir.state(), self.log.clone());
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    for n in sp::rejoin::pending_asks(&state, players) {
                        // The pick screen's choice is the answer (`pick`); `auto` answers at once.
                        if mode == sp::rejoin::Mode::Pick
                            && sp::rejoin::take_choice(&state, n).is_none()
                        {
                            continue;
                        }
                        let a = match sp::rewrite_spec(&spec, n) {
                            Ok(()) => sp::rejoin::Answer::Go,
                            Err(e) => {
                                log.line(&format!("split: player {n} rejoin: {e}"));
                                sp::rejoin::Answer::No
                            }
                        };
                        log.line(&format!("split: player {n} rejoin {a:?}"));
                        if let Err(e) = sp::rejoin::answer(&state, n, a) {
                            log.line(&format!("split: player {n} rejoin answer: {e}"));
                        }
                    }
                }
            })
        });
        let (program, args) = sway
            .split_first()
            .ok_or_else(|| Error::Config("no sway argv".into()))?;
        let plan = launch::LaunchPlan {
            program: PathBuf::from(program),
            args: args.iter().cloned().map(launch::Arg::Plain).collect(),
            cwd: dir.root.clone(),
            warnings: Vec::new(),
            env: Vec::new(),
            redact: Vec::new(),
            user_env: Vec::new(),
        };
        let log = fresh_game_log(&ctx.layout, &format!("{name}-split"), SystemTime::now())?;
        let (game_stop, forward) = self.game_stop.begin(&self.stop);
        // „Zakończ grę” asks the agent first (it asks every java to save and quit, then closes the gamescopes);
        // the session.s group is closed only after that had its time.
        let group_stop = pgl_core::launch::Stop::new();
        let graceful = {
            let (asked, group, pid_file) = (game_stop.clone(), group_stop.clone(), dir.agent_pid());
            tokio::spawn(async move {
                asked.requested().await;
                let pid = std::fs::read_to_string(&pid_file)
                    .ok()
                    .and_then(|p| p.trim().parse::<i32>().ok())
                    .and_then(rustix::process::Pid::from_raw);
                if let Some(pid) = pid {
                    let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
                    tokio::time::sleep(sp::QUIT_GRACE + std::time::Duration::from_secs(5)).await;
                }
                group.request_within(asked.grace().unwrap_or(launch::STOP_GRACE));
            })
        };
        let exited = run_child(
            &self.events,
            &self.pad_paused,
            &self.game_running,
            &group_stop,
            plan,
            &log,
            secrets,
        )
        .await;
        graceful.abort();
        forward.abort();
        if let Some(w) = rejoin_watch {
            w.abort();
        }
        exited
    }

    /// After either kind of session: the old server stopped (its world back to player 1 after a clean exit), every
    /// player's overrides restored, the summary, the crash files collected before the session folder goes.
    #[allow(clippy::too_many_arguments)]
    async fn split_end(
        &self,
        exited: Result<Option<BackendEvent>>,
        old_host: Option<(oldlan::Host, PathBuf)>,
        tickets: Vec<oldlan::Ticket>,
        dir: &pgl_core::split::SessionDir,
        players: u8,
        names: &[String],
        logs: &[PathBuf],
        game_dirs: &[PathBuf],
        sessions: &[Session],
        name: &str,
    ) -> Result<Vec<BackendEvent>> {
        use pgl_core::split as sp;
        // The old server stops (it saves its world) and its world goes back to player 1's only after a clean exit.
        if let Some((host, back)) = old_host {
            self.finish_old_server(host, back, "split").await;
        }
        drop(tickets);
        self.game_stop.end();
        let states = sp::read_states(&dir.state(), players, logs);
        let lines: Vec<crate::library::Text> = states
            .iter()
            .zip(names)
            .map(|(st, nm)| {
                let o = sp::outcome(st);
                crate::library::Text::new(
                    sp::summary_line(st.player, nm, &o),
                    sp::summary_line_en(st.player, nm, &o),
                )
            })
            .collect();
        // What the screen shows: a game that was simply played is only the player's nick (no status word to say it);
        // a crash, a lost pad or a game that never started keeps its line. The log keeps every full line.
        let shown: Vec<crate::library::Text> = states
            .iter()
            .zip(names)
            .zip(&lines)
            .map(|((st, nm), full)| match sp::outcome(st) {
                o @ sp::Outcome::Played => {
                    let nick = sp::summary_shown(nm, &o).unwrap_or_default();
                    crate::library::Text::new(nick.clone(), nick)
                }
                _ => full.clone(),
            })
            .collect();
        for d in game_dirs {
            if let Err(e) = sp::restore_overrides(d) {
                self.log
                    .line(&format!("split: restore in {}: {e}", d.display()));
            }
        }
        let pl: Vec<&str> = lines.iter().map(|l| l.pl.as_str()).collect();
        self.log.line(&format!("split: {}", pl.join(" | ")));
        // Before the session folder goes: every player's crash file, redacted into logs/.
        let spec_dirs: Vec<PathBuf> = (1..=players).map(|n| dir.launch_of(n)).collect();
        let crash_dirs: Vec<&std::path::Path> = (spec_dirs.iter().chain(game_dirs))
            .map(PathBuf::as_path)
            .collect();
        let tokens: Vec<&str> = sessions.iter().map(|s| s.access_token().expose()).collect();
        let crash = self.collect_crashes(name, &crash_dirs, &tokens).pop();
        let mut out: Vec<BackendEvent> = exited?.into_iter().collect();
        out.push(BackendEvent::SplitSummary(shown));
        out.extend(crash.map(BackendEvent::GameCrashReport));
        Ok(out)
    }

    /// Removes runtime folders nothing uses any more; we hold the folder lock and the job.
    /// It walks and deletes folders, so it runs off the async workers.
    async fn sweep_runtimes(&self) {
        let layout = self.ctx.layout.clone();
        match tokio::task::spawn_blocking(move || java::sweep_unused(&layout)).await {
            Ok(Ok(0)) => {}
            Ok(Ok(n)) => self.log.line(&format!("runtime sweep: removed {n}")),
            Ok(Err(e)) => self.log.line(&format!("runtime sweep: {e}")),
            Err(e) => self.log.line(&format!("runtime sweep: {e}")),
        }
    }

    async fn handover(&self) -> Vec<BackendEvent> {
        let layout = &self.ctx.layout;
        let plan = probe::handover_plan(
            &self.probe_exe,
            self.host.gamemoderun.as_deref(),
            layout.root(),
        );
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let log = probe::handover_log_path(layout, nanos);
        let ran = run_child(
            &self.events,
            &self.pad_paused,
            &self.game_running,
            &self.stop,
            plan,
            &log,
            &[],
        )
        .await;
        match ran {
            Ok(exited) => exited.into_iter().collect(),
            Err(e) => vec![self.failure(Origin::HandoverProbe, &e)],
        }
    }

    // ---- Zaawansowane ----

    /// Writes the tuning of `cfg`. The versions written are the stored ones, whatever `cfg`
    /// says: a save waits for a running job, and a save that was sent while the versions'
    /// reset ran would otherwise put the old versions back after it. (Settings that cannot
    /// be read have no versions to keep: `cfg` is then written as it is.) Whether it worked
    /// or not, the UI is told what is stored now, so a failed save is never shown as saved.
    fn save_instance(&self, cfg: &InstanceConfig) {
        let layout = &self.ctx.layout;
        let cfg = match instance::load(layout, &cfg.name) {
            Ok(stored) => InstanceConfig {
                minecraft: stored.minecraft,
                fabric_loader: stored.fabric_loader,
                ..cfg.clone()
            },
            Err(_) => cfg.clone(),
        };
        if let Err(e) = instance::save(layout, &cfg) {
            self.emit(self.failure(Origin::SaveInstance, &e));
        }
        if cfg.name == self.target() {
            self.send_instance();
        }
    }

    /// Wersja gry's choice for `name`: its versions replaced, its tuning kept. Home hears of it
    /// when it is the instance Home's Play starts (the tile then offers the update).
    fn save_versions(
        &self,
        name: &str,
        minecraft: String,
        fabric_loader: Option<String>,
        loader: pgl_core::instance::LoaderKind,
        (neoforge, forge): (Option<String>, Option<String>),
    ) {
        let layout = &self.ctx.layout;
        let saved = instance::load(layout, name).and_then(|stored| {
            instance::save(
                layout,
                &InstanceConfig {
                    minecraft,
                    fabric_loader,
                    loader,
                    // Always the chosen one: a game moved off NeoForge loses its NeoForge version (else the install
                    // refuses a game with two loaders).
                    neoforge,
                    forge,
                    ..stored
                },
            )
        });
        if let Err(e) = saved {
            self.emit(self.failure(Origin::SaveInstance, &e));
        }
        if name == self.target() {
            self.send_home();
            self.send_instance();
        }
    }

    async fn update_java(&self) -> Vec<BackendEvent> {
        let updated = instance::update_java(&self.ctx, &self.target(), |p| {
            self.emit(BackendEvent::JavaProgress(p));
        })
        .await;
        match updated {
            Ok(changed) => {
                self.sweep_runtimes().await;
                let mut last = vec![BackendEvent::JavaUpdated(changed)];
                if changed {
                    last.push(self.instance_event());
                }
                last
            }
            Err(e) => vec![self.failure(Origin::UpdateJava, &e)],
        }
    }

    async fn repair(&self) -> Vec<BackendEvent> {
        let repaired = instance::repair(&self.ctx, &self.target(), |p| {
            self.emit(BackendEvent::Progress(p));
        })
        .await;
        match repaired {
            Ok(_) => {
                let mut last = vec![BackendEvent::Repaired];
                last.extend(self.home_events());
                last.push(self.instance_event());
                last
            }
            Err(e) => vec![self.failure(Origin::Repair, &e)],
        }
    }

    /// Answers `RestoreVersions`. A failure of the "settings are invalid" kind is told as a
    /// plain failure: its own text sends the player to this very button.
    async fn restore_versions(&self) -> Vec<BackendEvent> {
        match self.default_versions().await {
            Ok(()) => {
                let mut last = vec![BackendEvent::VersionsRestored];
                last.extend(self.home_events());
                last.push(self.instance_event());
                last
            }
            Err(e) => {
                self.log.line(&format!("RestoreVersions: {e}"));
                let mut failure = Failure::from(&e);
                if failure.kind == ErrorKind::LocalConfig {
                    failure.kind = ErrorKind::Other;
                }
                vec![BackendEvent::Failed(Origin::RestoreVersions, failure)]
            }
        }
    }

    /// Puts the default instance on the latest release with the latest stable Fabric. Its
    /// tuning (memory, JVM arguments, GameMode, gamescope) is kept when its settings can
    /// still be read; settings nobody can read are replaced by a fresh instance's.
    async fn default_versions(&self) -> Result<()> {
        let layout = &self.ctx.layout;
        let name = self.target();
        if name != DEFAULT_INSTANCE {
            // A pack's copy: back to the latest release, its tuning kept.
            let (minecraft, fabric_loader) =
                instance::resolve_versions(&self.ctx, "latest", "latest").await?;
            let stored = instance::load(layout, &name)?;
            return instance::save(
                layout,
                &InstanceConfig {
                    minecraft,
                    fabric_loader,
                    ..stored
                },
            );
        }
        if !instance::list(layout)?
            .iter()
            .any(|name| name == DEFAULT_INSTANCE)
        {
            // No settings file at all: made as on a first start.
            return instance::ensure_default(&self.ctx).await.map(|_| ());
        }
        let (minecraft, fabric_loader) =
            instance::resolve_versions(&self.ctx, "latest", "latest").await?;
        let cfg = match instance::load(layout, DEFAULT_INSTANCE) {
            Ok(stored) => InstanceConfig {
                minecraft,
                fabric_loader,
                ..stored
            },
            Err(_) => InstanceConfig {
                fabric_loader,
                ..InstanceConfig::new(DEFAULT_INSTANCE, minecraft)
            },
        };
        instance::save(layout, &cfg)
    }
}

/// What a split player's own game folder gets before a start, as a function of the pack (`inst_dir`) and the
/// player (`game_dir`, `primary`), so a later split where each player picks his own pack calls it per
/// player. The rule (S6.7 audit): what the pack and the launcher define is applied once, the way the
/// pack's own folder got it; what the player changes afterwards stays (`pgl_core::playerdir`). In order: the pack's
/// mod settings (`config/`), the comfortable first options (`comfort`, the tutorial off on a pad), the pack's
/// shader and resource pack choice, first options and mods' own settings such as Najlepsza grafika's crash guards
/// (`packact::apply_to_player`, once per activation key; the files are the pack's, bound read-only), the map key off M, the Playergency server on the list (`servers::seed_default`, a removal kept).
/// The primary's folder is the pack's own and gets all of it from the library. Returns what failed; nothing here
/// blocks a start.
pub(crate) fn prepare_player_folder(
    inst_dir: &std::path::Path,
    game_dir: &std::path::Path,
    primary: bool,
    comfort: &[(&str, String)],
) -> Vec<String> {
    let mut failed = Vec::new();
    if primary {
        return failed;
    }
    if let Err(e) = pgl_core::playerdir::seed_config(inst_dir, game_dir) {
        failed.push(format!("pack config: {e}"));
    }
    if let Err(e) = pgl_core::playerdir::comfort_once(game_dir, comfort) {
        failed.push(format!("first options: {e}"));
    }
    if let Err(e) = pgl_core::packact::apply_to_player(inst_dir, game_dir) {
        failed.push(format!("pack settings: {e}"));
    }
    if let Err(e) =
        pgl_core::modkeys::apply_for_player(&pgl_core::modkeys::XAERO_MAP, inst_dir, game_dir)
    {
        failed.push(format!("map key: {e}"));
    }
    if let Err(e) = crate::library::servers::seed_default(game_dir) {
        failed.push(format!("default server: {e}"));
    }
    failed
}

/// The game's log for a start at `now`: core's `logs/main-<UTC time>.log`, moved on by whole
/// seconds while that name is taken (core refuses to write into an existing file, and a game
/// that exits at once can be started twice in a second).
/// Why a game that crashes when it connects at start (`split::connects_too_early`) is not started into a server: it
/// has no Playergency Pad to join after loading (the pad switched off, or no jar of ours for it).
fn early_connect_refusal(minecraft: &str) -> String {
    format!(
        "Minecraft {minecraft} zawiesza się, gdy łączy się z serwerem przy starcie. Włącz „Gra w sieci LAN” w \
         Bibliotece (nasz mod dołącza po załadowaniu gry, także bez pada) albo uruchom grę i dołącz z menu \
         Multiplayer."
    )
}

/// The split's own words for `Error::HalfMoved` (Play's message is `Str::ErrHalfMoved`).
const HALF_MOVED: &str = "Przejście tej gry na nowszą wersję zostało przerwane, a inny program blokuje jej folder. Pliki są \
                          bezpieczne. Zamknij inne programy i spróbuj ponownie.";

/// Why a server cannot be joined from the launcher: its address is not one a game may be started into
/// (`split::valid_server_address`).
const SERVER_UNUSABLE: &str = "Tego serwera nie da się otworzyć.";

/// The plain words of a plan's game arguments (the secrets left out): what tells which way the game takes a server.
fn plain_args(plan: &launch::LaunchPlan) -> Vec<String> {
    (plan.args.iter())
        .filter_map(|a| match a {
            launch::Arg::Plain(v) => Some(v.clone()),
            launch::Arg::Secret(_) => None,
        })
        .collect()
}

/// The arguments that start Minecraft `minecraft` (its plain game arguments `args`) straight into the server at
/// `address`, the way its version takes one (`split::join_args`: `--quickPlayMultiplayer` from 1.20, `--server`/
/// `--port` 1.6–1.19, our jar's late join for a game that connects too early, `late`); refused plainly where there is
/// no such way (an address that is no server's, a game that would crash, positional arguments before 1.6).
pub(crate) fn server_join_args(
    minecraft: &str,
    address: &str,
    args: &[String],
    late: bool,
) -> Result<Vec<String>> {
    use pgl_core::split as sp;
    if !sp::valid_server_address(address) {
        return Err(Error::Config(SERVER_UNUSABLE.into()));
    }
    let out = sp::join_args(
        1,
        Some(&sp::QuickPlay::Server(address.to_string())),
        minecraft,
        args,
        late,
    );
    if out.is_empty() && sp::connects_too_early(minecraft) {
        return Err(Error::Config(early_connect_refusal(minecraft)));
    }
    if out.is_empty() {
        return Err(Error::Config(format!(
            "Minecraft {minecraft} nie przyjmuje adresu serwera przy starcie."
        )));
    }
    Ok(out)
}

/// The log a game about to start writes: a name no file has. The game's oldest logs go now
/// ([`pgl_core::runlogs::prune_runs`]).
pub(crate) fn fresh_game_log(
    layout: &pgl_core::Layout,
    instance: &str,
    now: SystemTime,
) -> Result<PathBuf> {
    pgl_core::runlogs::prune_runs(layout, instance);
    let mut at = now;
    for _ in 0..120 {
        let path = launch::log_path(layout, instance, at)?;
        if std::fs::symlink_metadata(&path).is_err() {
            return Ok(path);
        }
        at += Duration::from_secs(1);
    }
    launch::log_path(layout, instance, at)
}

/// Whole days between the newest game log of `instance` in `logs` and `now`; `None` without
/// one. The log's own time is used, not its name: the name is when the game started, and a
/// game can run for hours.
pub(crate) fn days_since_last_game(
    logs: &std::path::Path,
    instance: &str,
    now: SystemTime,
) -> Option<u32> {
    let newest = super::last_game(logs, instance)?;
    // A clock that was set back: the game ran "today".
    let ago = now.duration_since(newest).unwrap_or_default();
    Some(u32::try_from(ago.as_secs() / 86_400).unwrap_or(u32::MAX))
}

fn player(session: &Session) -> PlayerSummary {
    PlayerSummary {
        name: session.name().to_string(),
        uuid: session.uuid().to_string(),
        needs_sign_in: false,
    }
}

/// `logs/launcher.log` (0600): one line per failure, in core's own words (its `Display`,
/// which never holds a token).
#[derive(Clone)]
struct Log {
    path: PathBuf,
}

impl Log {
    fn at(ctx: &Ctx) -> Log {
        Log {
            path: ctx.layout.logs().join("launcher.log"),
        }
    }

    /// Moves a large log aside. Only for the launcher that holds the data folder's lock: a
    /// second one that is merely told "busy" must not touch the first one's log.
    fn rotate(&self) {
        let large = std::fs::symlink_metadata(&self.path)
            .is_ok_and(|m| m.is_file() && m.len() > LOG_ROTATE_BYTES);
        if large {
            let _ = std::fs::rename(&self.path, self.path.with_extension("log.1"));
        }
    }

    /// Appends a line. A log that cannot be written must never stop the launcher, so errors
    /// are dropped here.
    fn line(&self, text: &str) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&self.path);
        if let Ok(mut file) = file {
            let _ = writeln!(file, "{secs} {text}");
        }
    }
}

/// The checked quick-play of a split session's start (`None`: title screens).
/// What a single Play starts (alpha8): the game as it is, the same with the primary's cached profile (narrow offline
/// play), or a pre-1.3 game opened to the LAN („Otwórz na LAN” on one of its worlds) or joined to
/// a game another launcher announced.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PlayHow {
    Online,
    HostLan {
        world: String,
    },
    JoinLan {
        address: String,
    },
    /// „Dołącz” on a server of Serwery: the game started straight into `address` (`host[:port]`). Not a LAN game: the
    /// sign-in is Play's own (narrow offline included; an online-mode server refuses an offline session by itself).
    Server {
        address: String,
    },
}

impl PlayHow {
    /// A LAN game: signed-in accounts only, never offline (the server checks every player with the session server).
    fn lan(&self) -> bool {
        matches!(self, PlayHow::HostLan { .. } | PlayHow::JoinLan { .. })
    }
}

/// Why a LAN game does not start offline.
const LAN_OFFLINE: &str =
    "Gra w sieci LAN wymaga zalogowania: serwer sprawdza każdego gracza u Mojang.";

fn quick_play(
    w: &super::SplitWorld,
) -> std::result::Result<Option<pgl_core::split::QuickPlay>, String> {
    use pgl_core::split as sp;
    match w {
        super::SplitWorld::Menu | super::SplitWorld::NewWorld => Ok(None),
        super::SplitWorld::World(f) if sp::valid_world_folder(f) => {
            Ok(Some(sp::QuickPlay::World(f.clone())))
        }
        super::SplitWorld::Server(a) if sp::valid_server_address(a) => {
            Ok(Some(sp::QuickPlay::Server(a.clone())))
        }
        _ => Err("Tego świata ani serwera nie da się otworzyć.".into()),
    }
}

/// A developer's fallback to the split chain before splitall (a gamescope per player): `PGL_SPLIT_CHAIN=gamescope`
/// in the launcher's own environment. Never offered to users.
fn old_chain() -> bool {
    pgl_core::split::Chain::forced_gamescope(
        std::env::var(pgl_core::split::CHAIN_ENV).ok().as_deref(),
    )
}

/// Installs the split keyboards' udev rule through `pkexec` (`pgl_core::split::seats::install_argv`). `Err` holds
/// what to tell the player: the dialog was closed, or the system has no `pkexec`.
async fn allow_input() -> std::result::Result<(), String> {
    let argv = pgl_core::split::seats::install_argv();
    let status = tokio::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(std::process::Stdio::null())
        .status()
        .await
        .map_err(|e| format!("pkexec: {e}"))?;
    match status.code() {
        Some(0) => Ok(()),
        // pkexec: 126 the dialog was dismissed, 127 not authorized.
        Some(126 | 127) => Err("pkexec: not allowed".into()),
        _ => Err(format!("pkexec: {status}")),
    }
}

/// The log's line about a game's own launch options: the programs up to java (gamescope, gamemoderun, MangoHud, the
/// player's wrapper and its words, java), the variables by name only, the player's JVM arguments that are in the plan.
pub(crate) fn own_options_line(
    plan: &launch::LaunchPlan,
    cfg: &pgl_core::InstanceConfig,
) -> String {
    let mut before = vec![plan.program.display().to_string()];
    // Up to java's first own argument, the heap (`launch::plan_in` puts `-Xmx` first).
    for a in &plan.args {
        match a {
            launch::Arg::Plain(w) if w.starts_with("-Xmx") => break,
            launch::Arg::Plain(w) => before.push(w.clone()),
            launch::Arg::Secret(_) => break,
        }
    }
    let names: Vec<&str> = plan.user_env.iter().map(|(k, _)| k.as_str()).collect();
    let jvm: Vec<&str> = (cfg.extra_jvm_args.iter())
        .filter(|a| {
            plan.args
                .iter()
                .any(|p| matches!(p, launch::Arg::Plain(w) if w == *a))
        })
        .map(String::as_str)
        .collect();
    format!(
        "play: own launch options: command {:?}, variables {names:?}, JVM arguments {jvm:?}",
        before.join(" ")
    )
}
