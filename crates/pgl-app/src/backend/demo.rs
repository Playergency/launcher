//! The `--demo` backend: canned answers, so every screen can be shown (and photographed by
//! the rig) without an account, a network or an install. It never reads or writes the account
//! and installs nothing; the only thing it starts is the hand-over probe, as the "game".
//!
//! `--demo <scenario>` ([`Scenario`]) is a pure script instead: each command gets the
//! scenario's fixed answer, time stands still (see [`frozen_clock`]), no timer runs and no
//! process is started. The test rig uses it to hold every screen state still for a shot, and
//! switches scenarios without a restart (SIGUSR1, [`Script::apply_scenario_file`]).

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pgl_core::instance::DEFAULT_INSTANCE;
use pgl_core::steam::shortcut::{UserProblem, UserReport};
use pgl_core::{
    AuthError, ErrorKind, HostInfo, InstanceConfig, Layout, Phase, Progress, qr_matrix,
};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::{
    Backend, BackendEvent, Cmd, Failure, GAME_CLOSE_BOUND, InstalledFor, JavaTile, Link,
    NoSettings, Origin, PlayerSummary, RUNTIME_END_BOUND, SkinAction, SkinFailure, SteamAccount,
    SteamOutcome, run_child,
};
use crate::probe;
use pgl_core::launch::{LaunchWarning, Stop};

/// Where the Steam scenarios' made-up accounts live, and the appid of their shortcut.
const DEMO_STEAM_USERDATA: &str = "/home/demo/.local/share/Steam/userdata";
const DEMO_STEAM_APPID: u32 = 3_805_000_649;
/// The launcher's fixed place on the made-up home, as the Steam answers name it.
const DEMO_STEAM_EXE: &str =
    "/home/demo/.local/share/playergency-launcher/bin/playergency-launcher";

/// The code the demo sign-in shows.
pub const DEMO_USER_CODE: &str = "ABCD-EFGH";
/// The address the demo sign-in shows, also as a QR code.
pub const DEMO_VERIFICATION_URI: &str = "https://www.microsoft.com/link";
/// The game version the demo pretends to install.
pub const DEMO_MINECRAFT: &str = "26.3";
/// The mod loader of the scenarios' instance.
pub const DEMO_FABRIC: &str = "0.20.1";
/// The game version the `update-available` and `updating-…` scenarios have on disk.
pub const DEMO_UPDATE_FROM: &str = "26.2";

/// The player the demo is signed in as.
pub fn demo_player() -> PlayerSummary {
    PlayerSummary {
        name: "Gracz_Demo".into(),
        uuid: "00000000-0000-0000-0000-000000000000".into(),
        needs_sign_in: false,
    }
}

/// The second stored account of the `accounts` scenario (fake: no token anywhere).
pub fn demo_second_player() -> PlayerSummary {
    PlayerSummary {
        name: "Kasia_Demo".into(),
        uuid: "00000000-0000-0000-0000-000000000001".into(),
        needs_sign_in: false,
    }
}

/// A made-up 8×8 face for a demo account: skin, hair, eyes; `hair` tints it apart.
pub fn demo_face(hair: u32) -> Vec<u32> {
    (0..64)
        .map(|i| {
            let (x, y) = (i % 8, i / 8);
            0xff00_0000
                | match (x, y) {
                    (_, 0 | 1) | (0 | 7, 2) => hair,
                    (1 | 2 | 5 | 6, 4) if x == 2 || x == 5 => 0x3b_5dc9,
                    (1 | 6, 4) => 0xff_ffff,
                    (3 | 4, 6) => 0x6a_3e2a,
                    _ => 0xc6_9a7c,
                }
        })
        .collect()
}

/// How long the demo code claims to be valid.
const CODE_LIFETIME: Duration = Duration::from_secs(900);
/// Progress events per fake install phase (after the one at zero).
const PHASE_STEPS: usize = 4;
const PHASES: [Phase; 5] = [
    Phase::Metadata,
    Phase::Libraries,
    Phase::Assets,
    Phase::Runtime,
    Phase::Finishing,
];

/// How long the demo's steps take, and what it starts as the "game".
#[derive(Debug, Clone)]
pub(crate) struct DemoOpts {
    /// The sign-in is refused (as not approved) this long after the code is shown.
    pub login_fails_after: Duration,
    /// How long each of the five install phases takes.
    pub phase: Duration,
    /// The program started with `--handover-probe`.
    pub game_exe: PathBuf,
}

/// The handle the UI keeps. Dropping it shuts the demo down (see [`Backend::shutdown`]).
pub struct DemoBackend {
    link: Link,
    switch: mpsc::UnboundedSender<()>,
}

/// Makes a scenario demo read its scenario file again (see [`DemoBackend::switcher`]).
#[derive(Clone)]
pub struct ScenarioSwitch(mpsc::UnboundedSender<()>);

impl ScenarioSwitch {
    /// Asks the demo thread to read the scenario file and start over with the scenario named
    /// there. Safe from any thread (the SIGUSR1 watcher calls it).
    pub fn reread(&self) {
        let _ = self.0.send(());
    }
}

impl Backend for DemoBackend {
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

impl DemoBackend {
    /// Starts the demo thread: signed in as [`demo_player`], a new sign-in is refused after
    /// 10 s, each install phase takes 1 s, and the "game" is this binary's hand-over probe.
    pub fn start(
        layout: Layout,
        host: HostInfo,
        pad_paused: Arc<AtomicBool>,
    ) -> (DemoBackend, async_channel::Receiver<BackendEvent>) {
        let opts = DemoOpts {
            login_fails_after: Duration::from_secs(10),
            phase: Duration::from_secs(1),
            game_exe: std::env::current_exe().unwrap_or_else(|_| layout.bin_path()),
        };
        Self::start_with(layout, host, pad_paused, opts)
    }

    /// Starts the demo thread on a named scenario: every command gets the scenario's answer,
    /// nothing runs by itself. `file` is where [`ScenarioSwitch::reread`] reads the next
    /// scenario's name from (`PGL_RIG_SCENARIO_FILE`).
    pub fn start_scenario(
        layout: Layout,
        host: HostInfo,
        pad_paused: Arc<AtomicBool>,
        scenario: Scenario,
        file: Option<PathBuf>,
    ) -> (DemoBackend, async_channel::Receiver<BackendEvent>) {
        let opts = DemoOpts {
            login_fails_after: Duration::ZERO,
            phase: Duration::ZERO,
            game_exe: PathBuf::new(),
        };
        Self::start_inner(
            layout,
            host,
            pad_paused,
            opts,
            Some(Script::new(scenario, file)),
        )
    }

    /// The handle that makes a scenario demo read its scenario file again; it does nothing
    /// for a live demo or once the demo has shut down.
    pub fn switcher(&self) -> ScenarioSwitch {
        ScenarioSwitch(self.switch.clone())
    }

    pub(crate) fn start_with(
        layout: Layout,
        host: HostInfo,
        pad_paused: Arc<AtomicBool>,
        opts: DemoOpts,
    ) -> (DemoBackend, async_channel::Receiver<BackendEvent>) {
        Self::start_inner(layout, host, pad_paused, opts, None)
    }

    fn start_inner(
        layout: Layout,
        host: HostInfo,
        pad_paused: Arc<AtomicBool>,
        opts: DemoOpts,
        script: Option<Script>,
    ) -> (DemoBackend, async_channel::Receiver<BackendEvent>) {
        let (tx, cmds) = mpsc::unbounded_channel();
        let (switch, switches) = mpsc::unbounded_channel();
        let (events, rx) = async_channel::unbounded();
        let (stop, running) = (Stop::new(), Arc::new(AtomicBool::new(false)));
        let demo = Arc::new(Demo {
            layout,
            host,
            events,
            pad_paused,
            running: running.clone(),
            stop: stop.clone(),
            game_stop: super::GameStops::default(),
            signed_in: AtomicBool::new(true),
            busy: AtomicBool::new(false),
            played: AtomicBool::new(false),
            instance: std::sync::Mutex::new(InstanceConfig::new(DEFAULT_INSTANCE, DEMO_MINECRAFT)),
            opts,
        });
        let on_thread = demo.clone();
        let started = std::thread::Builder::new()
            .name("demo-backend".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match runtime {
                    Ok(rt) => {
                        match script {
                            Some(script) => {
                                rt.block_on(serve_script(on_thread, script, cmds, switches))
                            }
                            None => rt.block_on(serve(on_thread, cmds)),
                        }
                        rt.shutdown_timeout(RUNTIME_END_BOUND);
                    }
                    Err(_) => on_thread.emit(BackendEvent::Failed(Origin::Backend, OTHER)),
                }
            });
        let thread = match started {
            Ok(thread) => Some(thread),
            Err(_) => {
                demo.emit(BackendEvent::Failed(Origin::Backend, OTHER));
                None
            }
        };
        let link = Link::new(tx, stop, running, thread);
        (DemoBackend { link, switch }, rx)
    }
}

const OTHER: Failure = Failure {
    kind: ErrorKind::Other,
    auth: None,
    service: None,
};

async fn serve(d: Arc<Demo>, mut cmds: mpsc::UnboundedReceiver<Cmd>) {
    let mut login: Option<JoinHandle<()>> = None;
    let mut game: Option<JoinHandle<()>> = None;
    while let Some(cmd) = cmds.recv().await {
        match cmd {
            Cmd::Update(_) => {}
            Cmd::Refresh => {
                d.send_home();
                d.send_instance();
            }
            // The demo's guest sign-in is its sign-in: a code, then the same refusal (no Microsoft here).
            Cmd::StartLogin | Cmd::StartGuestLogin => {
                stop(&mut login);
                let d = d.clone();
                login = Some(tokio::spawn(async move { d.login().await }));
            }
            Cmd::CancelLogin => stop(&mut login),
            // The demo has no network.
            Cmd::LanWatch => {}
            Cmd::Logout | Cmd::RemoveAccount { .. } => {
                stop(&mut login);
                d.signed_in.store(false, SeqCst);
                d.send_home();
            }
            Cmd::Play { .. }
            | Cmd::PlayLan { .. }
            | Cmd::JoinLan { .. }
            | Cmd::JoinServer { .. }
            | Cmd::HandoverProbe => {
                let play = !matches!(cmd, Cmd::HandoverProbe);
                if play && !d.signed_in.load(SeqCst) {
                    // As the real backend answers a Play without an account.
                    d.send_home();
                    d.emit(BackendEvent::LoginFailed(Failure {
                        kind: ErrorKind::SignInAgain,
                        auth: Some(AuthError::NotSignedIn),
                        service: None,
                    }));
                } else if !d.busy.swap(true, SeqCst) {
                    // One game at a time, as in the real backend.
                    let (d, install) = (d.clone(), play);
                    game = Some(tokio::spawn(async move { d.play(install).await }));
                }
            }
            Cmd::SaveInstance(cfg) => {
                if let Ok(mut current) = d.instance.lock() {
                    *current = cfg;
                }
                d.send_instance();
            }
            // The demo's game is one instance: its versions as chosen.
            Cmd::SetVersion {
                minecraft,
                fabric_loader,
                loader,
                neoforge,
                forge,
                ..
            } => {
                if let Ok(mut current) = d.instance.lock() {
                    current.minecraft = minecraft;
                    current.fabric_loader = fabric_loader;
                    current.loader = loader;
                    current.neoforge = neoforge;
                    current.forge = forge;
                }
                d.send_instance();
            }
            Cmd::UpdateJava => d.emit(BackendEvent::JavaUpdated(false)),
            Cmd::Repair => d.emit(BackendEvent::Repaired),
            // The demo's game is always on the default versions.
            Cmd::RestoreVersions => {
                d.emit(BackendEvent::VersionsRestored);
                d.send_instance();
            }
            // Nothing is written to Steam in a demo: "done, on no account".
            Cmd::SteamApply { .. } => d.emit(BackendEvent::Steam(SteamOutcome::Applied {
                accounts: vec![],
                flatpak: false,
                restarted: false,
                exe: PathBuf::from(DEMO_STEAM_EXE),
            })),
            // A demo never writes: its data folder is thrown away, the real one is not ours.
            Cmd::SteamArtworkOnly | Cmd::SaveSettings(_) | Cmd::SetPrimary { .. } => {}
            // A demo's Javas are its own (never the machine's): the showcase's three.
            Cmd::FindJavas => d.emit(BackendEvent::SystemJavas(
                crate::ui::screens::settings::showcase_javas(),
            )),
            Cmd::StopGame => d.game_stop.request(),
            // No Minecraft account in a demo.
            Cmd::SkinUpload { .. } => d.emit(BackendEvent::Skin(
                SkinAction::Upload,
                Err(SkinFailure::Unavailable),
            )),
            Cmd::SkinReset => d.emit(BackendEvent::Skin(
                SkinAction::Reset,
                Err(SkinFailure::Unavailable),
            )),
            Cmd::CapeSet { id } => d.emit(BackendEvent::Skin(
                match id {
                    Some(_) => SkinAction::CapeSet,
                    None => SkinAction::CapeHide,
                },
                Err(SkinFailure::Unavailable),
            )),
            // No accounts to sign in in a demo.
            Cmd::SplitStart(_) => d.emit(BackendEvent::SplitFailed {
                player: None,
                message: "Podzielony ekran nie działa w pokazie.".into(),
            }),
            Cmd::SplitAllowInput => d.emit(BackendEvent::SplitAccess(
                pgl_core::split::seats::Access::Ready,
                None,
            )),
        }
    }
    // Shutting down: the probe is asked to close and waited for; a fake install or a fake
    // sign-in is simply dropped.
    d.stop.request();
    stop(&mut login);
    if let Some(mut game) = game {
        if !d.running.load(SeqCst) {
            game.abort();
        }
        let _ = tokio::time::timeout(GAME_CLOSE_BOUND, &mut game).await;
    }
}

fn stop(task: &mut Option<JoinHandle<()>>) {
    if let Some(task) = task.take() {
        task.abort();
    }
}

struct Demo {
    layout: Layout,
    host: HostInfo,
    events: async_channel::Sender<BackendEvent>,
    pad_paused: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    stop: Stop,
    /// The running game's own stop (`Cmd::StopGame`).
    game_stop: super::GameStops,
    /// Signed in as [`demo_player`] until a logout; the demo sign-in never succeeds.
    signed_in: AtomicBool,
    /// A fake install or the "game" runs. Cleared before the game's last events go out, as
    /// the real backend frees its job slot first.
    busy: AtomicBool,
    /// A fake install has run: the tile says ready.
    played: AtomicBool,
    /// The instance settings, kept in memory only.
    instance: std::sync::Mutex<InstanceConfig>,
    opts: DemoOpts,
}

impl Demo {
    fn emit(&self, event: BackendEvent) {
        let _ = self.events.try_send(event);
    }

    fn tile(&self) -> JavaTile {
        if self.running.load(SeqCst) {
            JavaTile::Running
        } else if !self.signed_in.load(SeqCst) {
            JavaTile::NeedsLogin
        } else if self.played.load(SeqCst) {
            JavaTile::Ready {
                version: DEMO_MINECRAFT.into(),
            }
        } else {
            JavaTile::InstallNeeded
        }
    }

    /// `Accounts`, then `Home`.
    fn send_home(&self) {
        let accounts = if self.signed_in.load(SeqCst) {
            vec![demo_player()]
        } else {
            vec![]
        };
        self.emit(BackendEvent::Accounts(accounts));
        self.emit(BackendEvent::Home(self.tile()));
    }

    fn send_instance(&self) {
        if let Ok(cfg) = self.instance.lock() {
            self.emit(BackendEvent::Instance(cfg.clone(), self.host.clone(), None));
        }
    }

    /// A code nobody can use, then the answer every sign-in gets until Mojang approves the
    /// launcher.
    async fn login(&self) {
        let Ok(qr) = qr_matrix(DEMO_VERIFICATION_URI) else {
            return self.emit(BackendEvent::LoginFailed(OTHER));
        };
        self.emit(BackendEvent::DeviceCode {
            uri: DEMO_VERIFICATION_URI.into(),
            user_code: DEMO_USER_CODE.into(),
            qr,
            expires_at: Instant::now() + CODE_LIFETIME,
        });
        tokio::time::sleep(self.opts.login_fails_after).await;
        self.emit(BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::AppNotApproved,
            auth: Some(AuthError::AppNotApproved),
            service: None,
        }));
    }

    /// The five install phases (for Play), then the hand-over probe as the game.
    async fn play(&self, install: bool) {
        if install {
            for phase in PHASES {
                self.emit(BackendEvent::Progress(Progress::step(
                    phase,
                    0,
                    PHASE_STEPS,
                )));
                for done in 1..=PHASE_STEPS {
                    tokio::time::sleep(self.opts.phase / PHASE_STEPS as u32).await;
                    self.emit(BackendEvent::Progress(Progress::step(
                        phase,
                        done,
                        PHASE_STEPS,
                    )));
                }
            }
            self.played.store(true, SeqCst);
        }
        let plan = probe::handover_plan(
            &self.opts.game_exe,
            self.host.gamemoderun.as_deref(),
            self.layout.root(),
        );
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let log = probe::handover_log_path(&self.layout, nanos);
        // The probe's working directory; the real backend's lock creates it.
        let _ = std::fs::create_dir_all(self.layout.root());
        let (game_stop, forward) = self.game_stop.begin(&self.stop);
        let ran = run_child(
            &self.events,
            &self.pad_paused,
            &self.running,
            &game_stop,
            plan,
            &log,
            &[],
        )
        .await;
        forward.abort();
        self.game_stop.end();
        self.busy.store(false, SeqCst);
        // "Played today" is true only of a game that was really started.
        let played = install && matches!(ran, Ok(Some(_)));
        match ran {
            Ok(exited) => exited.into_iter().for_each(|e| self.emit(e)),
            Err(e) => {
                let origin = if install {
                    Origin::Play
                } else {
                    Origin::HandoverProbe
                };
                self.emit(BackendEvent::Failed(origin, Failure::from(&e)));
            }
        }
        self.emit(BackendEvent::Home(self.tile()));
        if played {
            self.emit(BackendEvent::LastPlayed(Some(0)));
        }
    }
}

// ---- named scenarios (the test rig) ----

/// What the countdown of [`Scenario::LoginCode`] says, whenever it is looked at: 14:59.
pub const FROZEN_CODE_LEFT: Duration = Duration::from_secs(14 * 60 + 59);
/// The log a crashed scenario game names (it is never written).
pub const SCENARIO_CRASH_LOG: &str = "logs/main-demo.log";
/// The exit code of [`Scenario::ErrorCrash`]'s game.
pub const SCENARIO_CRASH_CODE: i32 = 1;

/// The one moment a scenario demo lives in: the sign-in code's expiry is counted from it, and
/// the state's clock is pinned to it (`AppState::begin_scenario`), so nothing on screen moves.
pub fn frozen_clock() -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now)
}

/// A named demo scenario: what the backend answers, frozen, so the rig can photograph every
/// state of every screen. The pad still walks to the screen; the scenario decides only what
/// the backend says. Names: [`Scenario::fmt`] (lower case, `-` between words).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scenario {
    /// No account, no instance: the empty states.
    Fresh,
    /// Signed in, the game installed, never played here.
    Ready,
    /// As [`Scenario::Ready`], last played this many whole days ago (`ready-played-<days>`).
    ReadyPlayed { days: u32 },
    /// Signed in, never installed: Play installs first.
    InstallNeeded,
    /// Signed in, the install damaged: Play repairs first.
    RepairNeeded,
    /// An install held still at `phase`, `pct` per cent (`installing-<phase>-<pct>`).
    Installing { phase: Phase, pct: u8 },
    /// Signed in, a game update waiting: Play updates first.
    UpdateAvailable,
    /// An update held still at `phase`, `pct` per cent (`updating-<phase>-<pct>`).
    Updating { phase: Phase, pct: u8 },
    /// A repair held still at `phase`, `pct` per cent (`repairing-<phase>-<pct>`).
    Repairing { phase: Phase, pct: u8 },
    /// Ready; the bundled Java is being updated (12 of 80 files).
    JavaUpdate,
    /// Ready; the game was started and its window is not up yet.
    Launching,
    /// Ready; the game is running.
    Running,
    /// Ready; the game was played and ended normally (code 0).
    AfterGame,
    /// Ready; a launch warning is showing (a launch option left out).
    Warning,
    /// Ready, two stored accounts (the primary first), both with a skin face: Konto's list.
    Accounts,
    /// No account; a sign-in waits for its code for ever.
    LoginStarting,
    /// No account; a sign-in shows the code, its countdown at 14:59.
    LoginCode,
    /// No account; a sign-in is refused because Mojang has not approved the launcher.
    WaitingApproval,
    /// No account; this build has no client ID.
    NotConfigured,
    /// Ready; Play (and a sign-in) fails for want of a network.
    ErrorNetwork,
    /// A Play that went on offline, its game starting: the tile says „Gra offline – …”.
    OfflineLaunching,
    /// Ready; the game starts and exits with code 1.
    ErrorCrash,
    /// Ready; Play fails with a full disk.
    ErrorDisk,
    /// Ready, a first start from the desktop: the launcher offers to add itself to Steam,
    /// and adding works (two accounts). Like every `steam-…` scenario it plays a start from
    /// the desktop whatever the real one was ([`Scenario::desktop_start`]); nothing is ever
    /// written to a Steam.
    SteamOffer,
    /// Ready; adding to Steam first needs Steam closed, then works (one account).
    SteamRunning,
    /// Ready; adding to Steam never answers: the Steam screen at work.
    SteamWorking,
    /// Ready; adding to Steam first needs Steam closed, and closing it never ends: the Steam
    /// screen at work, closing Steam.
    SteamClosing,
    /// Ready; added on one account, two others had a problem.
    SteamProblems,
    /// Ready; added on one account, and a Flatpak Steam (not supported) is there too.
    SteamFlatpak,
    /// Ready; only a Flatpak Steam is there, which is not supported.
    SteamFlatpakOnly,
    /// Ready; added on two accounts, one of which also has an older entry of ours.
    SteamDuplicate,
    /// Ready; Steam has no account on this device.
    SteamNoAccount,
    /// Ready; started from Steam's own window on the desktop: adding is refused.
    SteamDesktopOnly,
    /// Ready; no Steam on this device.
    SteamNone,
    /// Ready; Steam runs and does not close when asked.
    SteamTimeout,
    /// Another launcher holds the data folder.
    Busy,
}

const PHASE_NAMES: [(Phase, &str); 5] = [
    (Phase::Metadata, "metadata"),
    (Phase::Libraries, "libraries"),
    (Phase::Assets, "assets"),
    (Phase::Runtime, "runtime"),
    (Phase::Finishing, "finishing"),
];

/// The scenarios without a parameter, by name.
const PLAIN: [(Scenario, &str); 32] = [
    (Scenario::Fresh, "fresh"),
    (Scenario::Ready, "ready"),
    (Scenario::InstallNeeded, "install-needed"),
    (Scenario::RepairNeeded, "repair-needed"),
    (Scenario::LoginStarting, "login-starting"),
    (Scenario::LoginCode, "login-code"),
    (Scenario::WaitingApproval, "waiting-approval"),
    (Scenario::NotConfigured, "not-configured"),
    (Scenario::ErrorNetwork, "error-network"),
    (Scenario::OfflineLaunching, "offline-launching"),
    (Scenario::ErrorCrash, "error-crash"),
    (Scenario::ErrorDisk, "error-disk"),
    (Scenario::SteamOffer, "steam-offer"),
    (Scenario::SteamRunning, "steam-running"),
    (Scenario::SteamWorking, "steam-working"),
    (Scenario::SteamClosing, "steam-closing"),
    (Scenario::SteamProblems, "steam-problems"),
    (Scenario::SteamFlatpak, "steam-flatpak"),
    (Scenario::SteamFlatpakOnly, "steam-flatpak-only"),
    (Scenario::SteamDuplicate, "steam-duplicate"),
    (Scenario::SteamNoAccount, "steam-no-account"),
    (Scenario::SteamDesktopOnly, "steam-desktop-only"),
    (Scenario::SteamNone, "steam-none"),
    (Scenario::SteamTimeout, "steam-timeout"),
    (Scenario::Busy, "busy"),
    (Scenario::UpdateAvailable, "update-available"),
    (Scenario::JavaUpdate, "java-update"),
    (Scenario::Launching, "launching"),
    (Scenario::Running, "running"),
    (Scenario::AfterGame, "after-game"),
    (Scenario::Warning, "warning"),
    (Scenario::Accounts, "accounts"),
];

/// The scenarios held still in the middle of a job, by their name's first word.
const WORK: [&str; 3] = ["installing", "updating", "repairing"];

impl Scenario {
    /// The job and its place for the scenarios of [`WORK`].
    fn work(self) -> Option<(&'static str, Phase, u8)> {
        match self {
            Scenario::Installing { phase, pct } => Some((WORK[0], phase, pct)),
            Scenario::Updating { phase, pct } => Some((WORK[1], phase, pct)),
            Scenario::Repairing { phase, pct } => Some((WORK[2], phase, pct)),
            _ => None,
        }
    }

    fn at_work(job: &str, phase: Phase, pct: u8) -> Scenario {
        match job {
            "updating" => Scenario::Updating { phase, pct },
            "repairing" => Scenario::Repairing { phase, pct },
            _ => Scenario::Installing { phase, pct },
        }
    }
}

impl fmt::Display for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((job, phase, pct)) = self.work() {
            let name = PHASE_NAMES
                .iter()
                .find(|(p, _)| *p == phase)
                .map_or("metadata", |(_, n)| n);
            return write!(f, "{job}-{name}-{pct}");
        }
        match self {
            Scenario::ReadyPlayed { days } => write!(f, "ready-played-{days}"),
            plain => {
                let name = PLAIN
                    .iter()
                    .find(|(s, _)| s == plain)
                    .map_or("ready", |(_, n)| n);
                f.write_str(name)
            }
        }
    }
}

impl FromStr for Scenario {
    type Err = String;

    fn from_str(text: &str) -> Result<Scenario, String> {
        let unknown = || {
            format!(
                "unknown demo scenario: {text} (one of {}, ready-played-<days>, installing-<phase>-<pct>, \
                 updating-<phase>-<pct>, repairing-<phase>-<pct>)",
                PLAIN.map(|(_, n)| n).join(", ")
            )
        };
        if let Some((plain, _)) = PLAIN.iter().find(|(_, n)| *n == text) {
            return Ok(*plain);
        }
        if let Some(days) = text.strip_prefix("ready-played-") {
            // Digits only: "+3" or " 3" would not print back the same.
            if !days.bytes().all(|b| b.is_ascii_digit()) {
                return Err(unknown());
            }
            let days = days.parse().map_err(|_| unknown())?;
            return Ok(Scenario::ReadyPlayed { days });
        }
        let at_work = WORK
            .iter()
            .find_map(|job| Some((*job, text.strip_prefix(job)?.strip_prefix('-')?)));
        if let Some((job, rest)) = at_work {
            let (name, pct) = rest.rsplit_once('-').ok_or_else(unknown)?;
            let (phase, _) = PHASE_NAMES
                .iter()
                .find(|(_, n)| *n == name)
                .ok_or_else(unknown)?;
            if !pct.bytes().all(|b| b.is_ascii_digit()) {
                return Err(unknown());
            }
            let pct: u8 = pct.parse().map_err(|_| unknown())?;
            if pct > 100 {
                return Err(format!("{text}: the per cent is 0 to 100"));
            }
            return Ok(Scenario::at_work(job, *phase, pct));
        }
        Err(unknown())
    }
}

/// A scripted answer: each event after its delay (counted from the one before).
pub type Answer = Vec<(Duration, BackendEvent)>;

fn now(event: BackendEvent) -> (Duration, BackendEvent) {
    (Duration::ZERO, event)
}

fn failure(kind: ErrorKind, auth: Option<AuthError>) -> Failure {
    Failure {
        kind,
        auth,
        service: None,
    }
}

impl Scenario {
    /// One of each scenario (the parameters at a sample value): for tests and listings.
    pub fn samples() -> Vec<Scenario> {
        let mut all: Vec<Scenario> = PLAIN.iter().map(|(s, _)| *s).collect();
        all.push(Scenario::ReadyPlayed { days: 3 });
        for job in WORK {
            all.extend(
                PHASE_NAMES
                    .iter()
                    .map(|(phase, _)| Scenario::at_work(job, *phase, 44)),
            );
        }
        all
    }

    /// The name the Steam offer shows for the account it adds to, for the scenario of a device with several Steam
    /// accounts: Kuba's, as the add's answer below (only the account signed in last gets the shortcut).
    pub fn steam_target(self) -> Option<&'static str> {
        (self == Scenario::SteamOffer).then_some("Blokowy Kuba")
    }

    /// `Some` for the scenarios of the Steam flow: they play a start from the desktop,
    /// outside Steam (the Steam screen opens only there), `true` when it is the first one,
    /// before the launcher was ever added. The state takes this in place of the real start
    /// (`AppState::stage`), so the test rig, which runs the launcher the way gaming mode
    /// does, reaches the screen. Every other scenario keeps the real start.
    pub fn desktop_start(self) -> Option<bool> {
        match self {
            Scenario::SteamOffer => Some(true),
            Scenario::SteamRunning
            | Scenario::SteamWorking
            | Scenario::SteamClosing
            | Scenario::SteamProblems
            | Scenario::SteamFlatpak
            | Scenario::SteamFlatpakOnly
            | Scenario::SteamDuplicate
            | Scenario::SteamNoAccount
            | Scenario::SteamDesktopOnly
            | Scenario::SteamNone
            | Scenario::SteamTimeout => Some(false),
            _ => None,
        }
    }

    /// The answer to "add to Steam"; `None` when the scenario never answers. The accounts
    /// are made-up folder numbers on a made-up home, with made-up names. (Public for the
    /// snapshot test's quick look at one Steam state.)
    pub fn steam(self, restart: bool) -> Option<SteamOutcome> {
        let account = |id: &str, name: Option<&str>, problem: Option<UserProblem>| SteamAccount {
            report: UserReport {
                user_dir: PathBuf::from(DEMO_STEAM_USERDATA).join(id),
                appid: problem.is_none().then_some(DEMO_STEAM_APPID),
                created: problem.is_none(),
                problem,
            },
            name: name.map(str::to_string),
            duplicates: 0,
        };
        let applied = |accounts: Vec<SteamAccount>, flatpak| SteamOutcome::Applied {
            accounts,
            flatpak,
            restarted: restart,
            exe: PathBuf::from(DEMO_STEAM_EXE),
        };
        let kuba = || account("11111111", Some("Blokowy Kuba"), None);
        let ania = || account("22222222", Some("Ania_MC"), None);
        Some(match self {
            Scenario::SteamWorking => return None,
            Scenario::SteamRunning | Scenario::SteamClosing | Scenario::SteamTimeout
                if !restart =>
            {
                SteamOutcome::NeedsRestart
            }
            Scenario::SteamClosing => return None,
            Scenario::SteamTimeout => SteamOutcome::ShutdownTimedOut,
            Scenario::SteamRunning => applied(vec![kuba()], false),
            Scenario::SteamFlatpak => applied(vec![kuba()], true),
            Scenario::SteamFlatpakOnly => SteamOutcome::FlatpakOnly {
                exe: PathBuf::from(DEMO_STEAM_EXE),
            },
            Scenario::SteamOffer => applied(vec![kuba()], false),
            Scenario::SteamDuplicate => applied(
                vec![
                    kuba(),
                    SteamAccount {
                        duplicates: 1,
                        ..ania()
                    },
                ],
                false,
            ),
            Scenario::SteamProblems => applied(
                vec![
                    kuba(),
                    account(
                        "22222222",
                        Some("Ania_MC"),
                        Some(UserProblem::CorruptVdf("demo".into())),
                    ),
                    account("33333333", None, Some(UserProblem::Io("demo".into()))),
                ],
                false,
            ),
            Scenario::SteamDesktopOnly => SteamOutcome::DesktopOnly,
            Scenario::SteamNone => SteamOutcome::NoSteam,
            // Every other scenario: Steam is there and has no account.
            _ => applied(vec![], false),
        })
    }

    fn signed_in(self) -> bool {
        !matches!(
            self,
            Scenario::Fresh
                | Scenario::LoginStarting
                | Scenario::LoginCode
                | Scenario::WaitingApproval
                | Scenario::NotConfigured
        )
    }

    fn tile(self) -> JavaTile {
        match self {
            _ if !self.signed_in() => JavaTile::NeedsLogin,
            Scenario::InstallNeeded | Scenario::Installing { .. } => JavaTile::InstallNeeded,
            Scenario::RepairNeeded | Scenario::Repairing { .. } => JavaTile::RepairNeeded,
            // The install on disk is for the game version before the demo's.
            Scenario::UpdateAvailable | Scenario::Updating { .. } => JavaTile::UpdateAvailable {
                from: Some(InstalledFor {
                    minecraft: DEMO_UPDATE_FROM.into(),
                    fabric_loader: Some(DEMO_FABRIC.into()),
                }),
            },
            _ => JavaTile::Ready {
                version: DEMO_MINECRAFT.into(),
            },
        }
    }

    /// The instance every scenario but [`Scenario::Fresh`] has: the demo's game with Fabric,
    /// on [`demo_host`].
    fn instance() -> BackendEvent {
        let config = InstanceConfig {
            fabric_loader: Some(DEMO_FABRIC.into()),
            ..InstanceConfig::new(DEFAULT_INSTANCE, DEMO_MINECRAFT)
        };
        BackendEvent::Instance(config, demo_host(), None)
    }

    /// The answer to a Refresh: where things stand.
    pub fn events(&self) -> Answer {
        if *self == Scenario::Busy {
            return vec![now(BackendEvent::Failed(
                Origin::Backend,
                failure(ErrorKind::Busy, None),
            ))];
        }
        let accounts = match *self {
            // The second one's saved sign-in was refused: Konto marks it „Zaloguj ponownie”.
            Scenario::Accounts => vec![
                demo_player(),
                PlayerSummary {
                    needs_sign_in: true,
                    ..demo_second_player()
                },
            ],
            _ if self.signed_in() => vec![demo_player()],
            _ => vec![],
        };
        let mut events = vec![
            now(BackendEvent::Accounts(accounts)),
            now(BackendEvent::Home(self.tile())),
        ];
        // The real backend always says how the settings stand: there they are, or (a
        // launcher that has not fetched the version lists yet) that none were made. Without
        // that word Zaawansowane would say "Sprawdzanie…" for ever.
        events.push(now(if *self == Scenario::Fresh {
            BackendEvent::NoInstance(NoSettings::NotMade)
        } else {
            Self::instance()
        }));
        match *self {
            Scenario::ReadyPlayed { days } => {
                events.push(now(BackendEvent::LastPlayed(Some(days))));
            }
            Scenario::Installing { phase, pct }
            | Scenario::Updating { phase, pct }
            | Scenario::Repairing { phase, pct } => {
                // As core reports a phase: the ones that fetch files count them; checking the
                // versions and recording the install are one step, "0 of 1".
                let (done, total) = match phase {
                    Phase::Metadata | Phase::Finishing => (0, 1),
                    Phase::Libraries | Phase::Assets | Phase::Runtime => (usize::from(pct), 100),
                };
                events.push(now(BackendEvent::Progress(Progress::step(
                    phase, done, total,
                ))));
            }
            Scenario::JavaUpdate => {
                events.push(now(BackendEvent::JavaProgress(Progress::step(
                    Phase::Runtime,
                    12,
                    80,
                ))));
            }
            Scenario::Launching => events.push(now(BackendEvent::GameStarted)),
            Scenario::OfflineLaunching => {
                events.extend([now(BackendEvent::Offline), now(BackendEvent::GameStarted)])
            }
            Scenario::Running => events.extend([
                now(BackendEvent::GameStarted),
                now(BackendEvent::GameWindowUp),
            ]),
            Scenario::AfterGame => events.extend([
                now(BackendEvent::GameStarted),
                now(BackendEvent::GameExited {
                    code: Some(0),
                    log: PathBuf::from(SCENARIO_CRASH_LOG),
                }),
                now(BackendEvent::LastPlayed(Some(0))),
            ]),
            Scenario::Accounts => events.push(now(BackendEvent::AccountFaces(vec![
                (demo_player().uuid, demo_face(0x4a_2f1b)),
                (demo_second_player().uuid, demo_face(0xd9_a441)),
            ]))),
            Scenario::Warning => events.push(now(BackendEvent::Warnings(vec![
                LaunchWarning::OptionLeftOut,
            ]))),
            _ => {}
        }
        // Signed in, the demo account shows its skin's face and Xbox name, as a real one does.
        if self.signed_in() && *self != Scenario::Accounts {
            let uuid = demo_player().uuid;
            events.push(now(BackendEvent::AccountFaces(vec![(
                uuid.clone(),
                demo_face(0x4a_2f1b),
            )])));
            events.push(now(BackendEvent::AccountGamertags(vec![(
                uuid.clone(),
                "GraczDemo".into(),
            )])));
            events.push(now(BackendEvent::AccountEditions(vec![(uuid, true, true)])));
            events.push(now(BackendEvent::Capes(Some(demo_capes()))));
        }
        events
    }

    /// The answer to `cmd`. Nothing here starts a timer or a process: a Play the scenario has
    /// no answer for stays "starting", a sign-in it has no answer for shows the frozen code.
    pub fn answer(&self, cmd: &Cmd) -> Answer {
        match cmd {
            Cmd::Update(_) => Vec::new(),
            // The demo has no network.
            Cmd::LanWatch => Vec::new(),
            Cmd::Refresh => self.events(),
            Cmd::Play { .. }
            | Cmd::PlayLan { .. }
            | Cmd::JoinLan { .. }
            | Cmd::JoinServer { .. } => match *self {
                Scenario::ErrorNetwork => vec![now(BackendEvent::Failed(
                    Origin::Play,
                    failure(ErrorKind::Network, None),
                ))],
                Scenario::ErrorDisk => vec![now(BackendEvent::Failed(
                    Origin::Play,
                    failure(ErrorKind::DiskFull, None),
                ))],
                Scenario::ErrorCrash => vec![
                    now(BackendEvent::GameStarted),
                    now(BackendEvent::GameExited {
                        code: Some(SCENARIO_CRASH_CODE),
                        log: PathBuf::from(SCENARIO_CRASH_LOG),
                    }),
                    now(BackendEvent::Home(self.tile())),
                    now(BackendEvent::LastPlayed(Some(0))),
                ],
                _ => vec![],
            },
            Cmd::StartLogin | Cmd::StartGuestLogin => match *self {
                Scenario::LoginStarting => vec![],
                Scenario::WaitingApproval => vec![now(BackendEvent::LoginFailed(failure(
                    ErrorKind::AppNotApproved,
                    Some(AuthError::AppNotApproved),
                )))],
                Scenario::NotConfigured => vec![now(BackendEvent::LoginFailed(failure(
                    ErrorKind::LocalConfig,
                    Some(AuthError::NoClientId),
                )))],
                Scenario::ErrorNetwork => vec![now(BackendEvent::LoginFailed(failure(
                    ErrorKind::Network,
                    None,
                )))],
                _ => match qr_matrix(DEMO_VERIFICATION_URI) {
                    Ok(qr) => vec![now(BackendEvent::DeviceCode {
                        uri: DEMO_VERIFICATION_URI.into(),
                        user_code: DEMO_USER_CODE.into(),
                        qr,
                        expires_at: frozen_clock() + FROZEN_CODE_LEFT,
                    })],
                    Err(_) => vec![now(BackendEvent::LoginFailed(OTHER))],
                },
            },
            Cmd::Logout | Cmd::RemoveAccount { .. } => vec![
                now(BackendEvent::Accounts(vec![])),
                now(BackendEvent::Home(JavaTile::NeedsLogin)),
            ],
            Cmd::SaveInstance(cfg) => {
                vec![now(BackendEvent::Instance(cfg.clone(), demo_host(), None))]
            }
            Cmd::UpdateJava => vec![now(BackendEvent::JavaUpdated(false))],
            Cmd::Repair => vec![now(BackendEvent::Repaired)],
            Cmd::RestoreVersions => vec![now(BackendEvent::VersionsRestored)],
            Cmd::SteamApply { restart } => self
                .steam(*restart)
                .map(|outcome| now(BackendEvent::Steam(outcome)))
                .into_iter()
                .collect(),
            // The hand-over check "ran": no window is opened.
            Cmd::HandoverProbe => vec![
                now(BackendEvent::GameStarted),
                now(BackendEvent::GameExited {
                    code: Some(0),
                    log: PathBuf::from(SCENARIO_CRASH_LOG),
                }),
            ],
            // A scenario's game is frozen in its state; stopping it ends it as a stopped game does.
            Cmd::StopGame => vec![now(BackendEvent::GameExited {
                code: None,
                log: PathBuf::from(SCENARIO_CRASH_LOG),
            })],
            Cmd::FindJavas => vec![now(BackendEvent::SystemJavas(
                crate::ui::screens::settings::showcase_javas(),
            ))],
            Cmd::CancelLogin
            | Cmd::SteamArtworkOnly
            | Cmd::SaveSettings(_)
            | Cmd::SetVersion { .. }
            | Cmd::SkinUpload { .. }
            | Cmd::SkinReset
            | Cmd::CapeSet { .. }
            | Cmd::SetPrimary { .. }
            | Cmd::SplitStart(_)
            | Cmd::SplitAllowInput => {
                vec![]
            }
        }
    }
}

/// The demo account's capes: two made-up ones (nothing of Mojang's), the first worn.
pub fn demo_capes() -> Vec<crate::library::skins::OwnedCape> {
    use crate::library::skins::{OwnedCape, demo_cape};
    vec![
        OwnedCape {
            id: "demo-cape-aurora".into(),
            alias: "Aurora".into(),
            active: true,
            texture: Some(demo_cape(0x1f4f8f, 0x7fe0c0)),
        },
        OwnedCape {
            id: "demo-cape-pine".into(),
            alias: "Pine".into(),
            active: false,
            texture: Some(demo_cape(0x2f5a2a, 0xd8c070)),
        },
    ]
}

/// The scenario a scripted demo plays, and where the next one is named.
#[derive(Debug)]
pub struct Script {
    scenario: Scenario,
    file: Option<PathBuf>,
    /// Bumped on every switch: an answer still waiting on its delay belongs to the scenario
    /// it was given in and is dropped once another one took over.
    generation: Arc<AtomicU64>,
}

impl Script {
    pub fn new(scenario: Scenario, file: Option<PathBuf>) -> Script {
        Script {
            scenario,
            file,
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn scenario(&self) -> Scenario {
        self.scenario
    }

    /// Reads the scenario file (one name; surrounding white space ignored) and switches to
    /// the scenario named there. Returns the backend's new queue: [`BackendEvent::Restarted`]
    /// (the UI starts over and drops whatever came before it), then the new scenario's
    /// answer to a Refresh. On an error nothing changes.
    pub fn apply_scenario_file(&mut self) -> Result<Answer, String> {
        let file = self
            .file
            .as_ref()
            .ok_or("no scenario file (PGL_RIG_SCENARIO_FILE)")?;
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let scenario: Scenario = text.trim().parse()?;
        self.scenario = scenario;
        self.generation.fetch_add(1, SeqCst);
        let mut queue = vec![now(BackendEvent::Restarted(scenario))];
        queue.extend(scenario.events());
        Ok(queue)
    }

    /// Sends `answer` in order, each event after its delay, unless the scenario was switched
    /// meanwhile.
    fn play(&self, d: &Arc<Demo>, answer: Answer) {
        if answer.is_empty() {
            return;
        }
        let (d, generation) = (d.clone(), self.generation.clone());
        let given_in = generation.load(SeqCst);
        tokio::spawn(async move {
            for (delay, event) in answer {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                if generation.load(SeqCst) != given_in {
                    return;
                }
                d.emit(event);
            }
        });
    }
}

/// The scripted demo's loop: commands get the scenario's answers, a switch request reads the
/// scenario file. (On the one-thread runtime the spawned answers run in the order given.)
async fn serve_script(
    d: Arc<Demo>,
    mut script: Script,
    mut cmds: mpsc::UnboundedReceiver<Cmd>,
    mut switches: mpsc::UnboundedReceiver<()>,
) {
    loop {
        tokio::select! {
            cmd = cmds.recv() => {
                let Some(cmd) = cmd else { break };
                let answer = script.scenario().answer(&cmd);
                script.play(&d, answer);
            }
            Some(()) = switches.recv() => match script.apply_scenario_file() {
                Ok(queue) => script.play(&d, queue),
                Err(e) => eprintln!("demo scenario switch: {e}"),
            },
        }
    }
}

/// The demo's machine: 16 GB of memory (as the Deck has) and no programs found, the same on
/// every machine, so the shots are too. With no memory known the memory row could not step
/// either way, and drawn so it looked like a row that is unavailable.
fn demo_host() -> HostInfo {
    HostInfo {
        total_ram_mb: 16384,
        ..HostInfo::from_sources(|_| None, |_| None, |_| None)
    }
}

#[cfg(test)]
mod scenario_tests {
    use super::*;
    use crate::input::NavInput;
    use crate::settings::AppSettings;
    use crate::state::{AppState, LoginView, Modal, Msg, Screen, ids};

    /// The UI driven by a scenario the way the scripted demo serves it: every command the
    /// state returns is answered at once with the scenario's answer (all scenario answers are
    /// immediate).
    fn feed(state: &mut AppState, scenario: Scenario, msg: Msg) {
        let mut queue: Vec<Cmd> = state.update(msg);
        while !queue.is_empty() {
            for cmd in std::mem::take(&mut queue) {
                for (delay, event) in scenario.answer(&cmd) {
                    assert_eq!(delay, Duration::ZERO, "{scenario}: frozen means immediate");
                    queue.extend(state.update(Msg::Backend(event)));
                }
            }
        }
    }

    /// A launcher opened on `scenario`: the clock frozen, the shell's first Refresh answered.
    fn opened(scenario: Scenario) -> AppState {
        let mut state = AppState::new(&AppSettings::default());
        state.demo = true;
        state.begin_scenario(&scenario, frozen_clock());
        for (_, event) in scenario.answer(&Cmd::Refresh) {
            state.update(Msg::Backend(event));
        }
        state
    }

    #[test]
    fn every_scenario_parses_and_roundtrips() {
        let samples = Scenario::samples();
        // Every variant is in the samples (a new one must be added there too).
        assert_eq!(
            samples.len(),
            PLAIN.len() + 1 + WORK.len() * PHASE_NAMES.len()
        );
        for scenario in samples {
            let name = scenario.to_string();
            assert_eq!(name.parse::<Scenario>(), Ok(scenario), "{name}");
        }
        for (text, want) in [
            ("ready-played-0", Scenario::ReadyPlayed { days: 0 }),
            ("ready-played-3650", Scenario::ReadyPlayed { days: 3650 }),
            (
                "installing-metadata-0",
                Scenario::Installing {
                    phase: Phase::Metadata,
                    pct: 0,
                },
            ),
            (
                "updating-assets-44",
                Scenario::Updating {
                    phase: Phase::Assets,
                    pct: 44,
                },
            ),
            (
                "repairing-runtime-7",
                Scenario::Repairing {
                    phase: Phase::Runtime,
                    pct: 7,
                },
            ),
            (
                "installing-finishing-100",
                Scenario::Installing {
                    phase: Phase::Finishing,
                    pct: 100,
                },
            ),
        ] {
            assert_eq!(text.parse::<Scenario>(), Ok(want));
            assert_eq!(want.to_string(), text);
        }
        for bad in [
            "",
            "Ready",
            "ready ",
            "empty",
            "installing",
            "installing-assets",
            "installing-assets-101",
            "installing-assets-+4",
            "installing-nothing-4",
            "ready-played-",
            "ready-played--1",
            "ready-played-+1",
            "ready-played-x",
        ] {
            assert!(bad.parse::<Scenario>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn login_code_scenario_is_frozen() {
        let mut state = opened(Scenario::LoginCode);
        feed(&mut state, Scenario::LoginCode, Msg::Nav(NavInput::Accept));
        assert_eq!(state.screen(), Screen::Login);
        let code_left = |state: &AppState| match &state.login {
            LoginView::Code {
                expires_at,
                user_code,
                ..
            } => {
                assert_eq!(user_code, DEMO_USER_CODE);
                expires_at.saturating_duration_since(state.now.expect("a clock"))
            }
            other => panic!("no code: {other:?}"),
        };
        let first = Instant::now();
        state.update(Msg::Tick(first));
        let at_first = code_left(&state);
        // Two seconds later, by the real clock: the countdown has not moved.
        state.update(Msg::Tick(first + Duration::from_secs(2)));
        assert_eq!(
            (at_first, code_left(&state)),
            (FROZEN_CODE_LEFT, FROZEN_CODE_LEFT)
        );
        assert_eq!(FROZEN_CODE_LEFT, Duration::from_secs(14 * 60 + 59));
    }

    #[test]
    fn error_network_reaches_failure_modal() {
        let mut state = opened(Scenario::ErrorNetwork);
        assert_eq!(state.focus.current(), ids::JAVA);
        feed(
            &mut state,
            Scenario::ErrorNetwork,
            Msg::Nav(NavInput::Accept),
        );
        match state.modal() {
            Some(Modal::Failure(f)) => assert_eq!(f.kind, ErrorKind::Network),
            other => panic!("no failure message: {other:?}"),
        }
        assert_eq!(state.screen(), Screen::Home);
    }

    /// Each scenario's own state, reached from Home the way the rig walks it.
    #[test]
    fn scenarios_hold_their_states() {
        use crate::state::Hero;
        let accept = || Msg::Nav(NavInput::Accept);
        assert_eq!(opened(Scenario::Fresh).hero(), Hero::SignIn);
        assert!(opened(Scenario::Fresh).instance.is_none());
        // It is known that there are none (not "still finding out").
        assert_eq!(
            opened(Scenario::Fresh).no_settings,
            Some(NoSettings::NotMade)
        );
        assert_eq!(opened(Scenario::Ready).hero(), Hero::Play);
        assert_eq!(opened(Scenario::Ready).last_played, None);
        assert_eq!(
            opened(Scenario::ReadyPlayed { days: 3 }).last_played,
            Some(3)
        );
        assert_eq!(opened(Scenario::InstallNeeded).hero(), Hero::Install);
        assert_eq!(opened(Scenario::RepairNeeded).hero(), Hero::Repair);
        let installing = Scenario::Installing {
            phase: Phase::Assets,
            pct: 44,
        };
        assert_eq!(
            opened(installing).hero(),
            Hero::Installing(Progress::step(Phase::Assets, 44, 100))
        );
        assert_eq!(opened(Scenario::Busy).screen(), Screen::Busy);

        let login = |scenario| {
            let mut state = opened(scenario);
            feed(&mut state, scenario, accept());
            (state.screen(), state.login.clone())
        };
        assert_eq!(
            login(Scenario::LoginStarting),
            (Screen::Login, LoginView::Starting)
        );
        assert_eq!(
            login(Scenario::WaitingApproval),
            (Screen::Login, LoginView::WaitingApproval)
        );
        assert_eq!(
            login(Scenario::NotConfigured),
            (Screen::Login, LoginView::NotConfigured)
        );

        let mut crash = opened(Scenario::ErrorCrash);
        feed(&mut crash, Scenario::ErrorCrash, accept());
        assert!(!crash.game_running);
        // The tile says that the game ended with an error, and a report is offered.
        assert_eq!(crash.hero(), Hero::Crashed(1));
        assert!(crash.offers_report() && crash.toast.is_none());
        assert_eq!(crash.last_played, Some(0));
        // The frozen clock keeps a toast for the shot.
        let mut after = opened(Scenario::AfterGame);
        let t = Instant::now();
        after.update(Msg::Tick(t));
        after.update(Msg::Tick(t + Duration::from_secs(60)));
        assert!(after.toast.is_some());

        let mut disk = opened(Scenario::ErrorDisk);
        feed(&mut disk, Scenario::ErrorDisk, accept());
        assert!(matches!(disk.modal(), Some(Modal::Failure(f)) if f.kind == ErrorKind::DiskFull));

        // A Play the scenario has no answer for stays "starting": nothing runs.
        let mut ready = opened(Scenario::Ready);
        feed(&mut ready, Scenario::Ready, accept());
        assert_eq!(ready.hero(), Hero::Starting);

        assert_eq!(
            Scenario::SteamRunning.answer(&Cmd::SteamApply { restart: false }),
            vec![now(BackendEvent::Steam(SteamOutcome::NeedsRestart))]
        );
        assert_eq!(
            Scenario::SteamRunning.answer(&Cmd::SteamApply { restart: true }),
            vec![now(BackendEvent::Steam(
                Scenario::SteamRunning.steam(true).unwrap()
            ))]
        );
        assert!(matches!(
            Scenario::SteamOffer.steam(false),
            Some(SteamOutcome::Applied { accounts, flatpak: false, .. }) if accounts.len() == 1
        ));
        assert_eq!(
            Scenario::SteamTimeout.steam(true),
            Some(SteamOutcome::ShutdownTimedOut)
        );
        assert_eq!(
            Scenario::SteamWorking.answer(&Cmd::SteamApply { restart: false }),
            vec![]
        );
        assert_eq!(
            Scenario::SteamClosing.steam(false),
            Some(SteamOutcome::NeedsRestart)
        );
        assert_eq!(
            Scenario::SteamClosing.answer(&Cmd::SteamApply { restart: true }),
            vec![]
        );
    }

    /// The scenarios added for the shots of Home's showcase states (`home::showcase`) hold the
    /// same states: the hero, the game, the last-played day and the warning.
    #[test]
    fn home_showcase_scenarios_hold_their_states() {
        use crate::state::Hero;
        assert_eq!(opened(Scenario::UpdateAvailable).hero(), Hero::Update);
        let at = |phase| Progress::step(phase, 44, 100);
        let updating = opened(Scenario::Updating {
            phase: Phase::Assets,
            pct: 44,
        });
        assert_eq!(updating.hero(), Hero::Installing(at(Phase::Assets)));
        let repairing = opened(Scenario::Repairing {
            phase: Phase::Runtime,
            pct: 44,
        });
        assert_eq!(repairing.hero(), Hero::Installing(at(Phase::Runtime)));
        // A phase without files is held as core reports it, whatever the per cent.
        let finishing = opened(Scenario::Installing {
            phase: Phase::Finishing,
            pct: 44,
        });
        assert_eq!(
            finishing.hero(),
            Hero::Installing(Progress::step(Phase::Finishing, 0, 1))
        );
        assert_eq!(
            opened(Scenario::JavaUpdate).hero(),
            Hero::UpdatingJava(Progress::step(Phase::Runtime, 12, 80))
        );
        let running = opened(Scenario::Running);
        assert!(running.game_running);
        assert_eq!(running.hero(), Hero::Running);
        let launching = opened(Scenario::Launching);
        assert!(launching.game_running);
        assert_eq!(launching.hero(), Hero::Launching);
        let after = opened(Scenario::AfterGame);
        assert!(!after.game_running);
        assert_eq!(after.hero(), Hero::Play);
        assert_eq!(after.last_played, Some(0));
        let mut warning = opened(Scenario::Warning);
        assert!(warning.toast.is_some());
        // The frozen clock keeps the warning for the shot.
        let t = Instant::now();
        warning.update(Msg::Tick(t));
        warning.update(Msg::Tick(t + Duration::from_secs(60)));
        assert!(warning.toast.is_some());
    }

    #[test]
    fn scenario_switch_on_signal() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("scenario");
        let mut script = Script::new(Scenario::Ready, Some(file.clone()));
        let before = script.generation.load(SeqCst);

        // No file yet, then a name that is no scenario: nothing changes.
        assert!(script.apply_scenario_file().is_err());
        std::fs::write(&file, "no-such-scenario\n").expect("write");
        assert!(script.apply_scenario_file().is_err());
        assert_eq!(
            (script.scenario(), script.generation.load(SeqCst)),
            (Scenario::Ready, before)
        );

        std::fs::write(&file, "error-disk\n").expect("write");
        let queue = script.apply_scenario_file().expect("switched");
        let mut want = vec![now(BackendEvent::Restarted(Scenario::ErrorDisk))];
        want.extend(Scenario::ErrorDisk.events());
        assert_eq!(queue, want);
        assert_eq!(script.scenario(), Scenario::ErrorDisk);
        // Answers still waiting from the old scenario are dropped.
        assert_ne!(script.generation.load(SeqCst), before);

        // Without a file there is nothing to switch to.
        assert!(
            Script::new(Scenario::Ready, None)
                .apply_scenario_file()
                .is_err()
        );
    }

    /// After a switch the UI starts over: the old scenario's message, screen and toast are
    /// gone, the language and the frozen clock stay.
    #[test]
    fn a_restart_starts_the_ui_over() {
        let mut state = opened(Scenario::Busy);
        state.lang = crate::i18n::Lang::En;
        assert_eq!(state.screen(), Screen::Busy);
        let mut queue = vec![now(BackendEvent::Restarted(Scenario::Ready))];
        queue.extend(Scenario::Ready.events());
        for (_, event) in queue {
            state.update(Msg::Backend(event));
        }
        assert_eq!(state.screen(), Screen::Home);
        assert_eq!(state.lang, crate::i18n::Lang::En);
        assert_eq!(state.frozen_now, Some(frozen_clock()));
        assert!(state.demo);
        assert_eq!((state.scenario.as_deref(), state.epoch), (Some("ready"), 2));

        let mut state = opened(Scenario::ErrorNetwork);
        feed(
            &mut state,
            Scenario::ErrorNetwork,
            Msg::Nav(NavInput::Accept),
        );
        assert!(state.modal().is_some());
        state.update(Msg::Backend(BackendEvent::Restarted(
            Scenario::ErrorNetwork,
        )));
        assert!(state.modal().is_none() && state.toast.is_none());
        assert_eq!(state.java, None);
    }

    /// Two scenarios whose screens look the same (`ready`, then `error-network`: Home, the
    /// Java tile focused at the same place) still give a new probe line after the switch, so
    /// the rig knows the new scenario is live before it presses anything.
    /// A on Play changes only the tile (screen, focus and message stay): the probe's `hero`
    /// shows it, and it is named on Home only.
    #[test]
    fn a_press_that_only_changes_the_tile_writes_a_line() {
        use crate::rig_probe::{Parts, Probe};
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.jsonl");
        let probe = Probe::at(&path).expect("absolute");
        let frame = |state: &AppState, t_ns| {
            let parts = Parts::of(state);
            probe.record(&parts.line([68.0, 221.0, 600.0, 174.0], [1280.0, 720.0], 16.0, t_ns));
        };
        let mut state = opened(Scenario::Ready);
        frame(&state, 1);
        feed(&mut state, Scenario::Ready, Msg::Nav(NavInput::Accept));
        frame(&state, 2);
        state.update(Msg::Nav(NavInput::Move(crate::input::Dir::Down)));
        state.update(Msg::Nav(NavInput::Move(crate::input::Dir::Right)));
        state.update(Msg::Nav(NavInput::Accept));
        frame(&state, 3);
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(&path)
            .expect("written")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        let seen: Vec<(&str, &str, serde_json::Value)> = lines
            .iter()
            .map(|v| {
                (
                    v["screen"].as_str().expect("screen"),
                    v["focus"].as_str().expect("focus"),
                    v["hero"].clone(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("Home", "java#0", "play".into()),
                ("Home", "java#0", "starting".into()),
                ("Settings", "open-account#0", serde_json::Value::Null),
            ]
        );
    }

    #[test]
    fn a_switch_between_look_alike_scenarios_writes_a_line() {
        use crate::rig_probe::{Parts, Probe};
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.jsonl");
        let probe = Probe::at(&path).expect("absolute");
        let frame = |state: &AppState, t_ns| {
            let parts = Parts::of(state);
            probe.record(&parts.line([68.0, 221.0, 600.0, 174.0], [1280.0, 720.0], 16.0, t_ns));
        };
        let mut state = opened(Scenario::Ready);
        frame(&state, 1);
        frame(&state, 2);
        let mut queue = vec![now(BackendEvent::Restarted(Scenario::ErrorNetwork))];
        queue.extend(Scenario::ErrorNetwork.events());
        for (_, event) in queue {
            state.update(Msg::Backend(event));
        }
        frame(&state, 3);
        frame(&state, 4);
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(&path)
            .expect("written")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        let seen: Vec<(&str, u64, &str, u64)> = lines
            .iter()
            .map(|v| {
                (
                    v["scenario"].as_str().expect("scenario"),
                    v["epoch"].as_u64().expect("epoch"),
                    v["focus"].as_str().expect("focus"),
                    v["t_ns"].as_u64().expect("t_ns"),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [("ready", 1, "java#0", 1), ("error-network", 2, "java#0", 3)]
        );
        assert_eq!(lines[0]["screen"], lines[1]["screen"]);
        assert_eq!(lines[0]["focus_bounds"], lines[1]["focus_bounds"]);
    }

    /// The scripted thread end to end: answers in order, a switch read from the file, and
    /// nothing started (no game, no probe).
    #[tokio::test(flavor = "multi_thread")]
    async fn the_scripted_demo_answers_and_switches() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("scenario");
        let paused = Arc::new(AtomicBool::new(false));
        let (backend, events) = DemoBackend::start_scenario(
            Layout::new(dir.path().join("data")),
            HostInfo::from_sources(|_| None, |_| None, |_| None),
            paused.clone(),
            Scenario::ErrorNetwork,
            Some(file.clone()),
        );
        let next = || async {
            tokio::time::timeout(Duration::from_secs(10), events.recv())
                .await
                .expect("an event in time")
                .expect("channel open")
        };
        backend.send(Cmd::Refresh);
        for (_, want) in Scenario::ErrorNetwork.events() {
            assert_eq!(next().await, want);
        }
        backend.send(Cmd::play(DEFAULT_INSTANCE));
        assert_eq!(
            next().await,
            BackendEvent::Failed(Origin::Play, failure(ErrorKind::Network, None))
        );
        std::fs::write(&file, "login-code").expect("write");
        backend.switcher().reread();
        assert_eq!(next().await, BackendEvent::Restarted(Scenario::LoginCode));
        for (_, want) in Scenario::LoginCode.events() {
            assert_eq!(next().await, want);
        }
        backend.send(Cmd::StartLogin);
        assert!(matches!(
            next().await,
            BackendEvent::DeviceCode { expires_at, .. } if expires_at == frozen_clock() + FROZEN_CODE_LEFT
        ));
        assert!(!backend.game_running() && !paused.load(SeqCst));
        backend.shutdown();
        // The data folder was never touched.
        assert!(!dir.path().join("data").exists());
    }
}
