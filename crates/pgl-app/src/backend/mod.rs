//! What the UI needs to know about the work behind it: the commands it sends, the events it
//! gets back and the failure types its texts are picked from.
//!
//! Three backends speak this protocol: [`CoreBackend`] (a thread with a tokio runtime that
//! runs pgl-core), [`DemoBackend`] (`--demo`: canned answers, nothing touches an account or an
//! install) and [`FakeBackend`] (records commands, for GPUI tests). Nothing in an event is a
//! secret: a token, a refresh token or the device code never leaves the backend.

pub mod core;
pub mod demo;
pub mod fake;
pub(crate) mod steam;
// The fake Steam is a shell script: its tests run on unix only.
#[cfg(test)]
#[cfg_attr(not(unix), allow(dead_code, unused_imports))]
mod steam_tests;
#[cfg(test)]
mod tests;

pub use self::core::CoreBackend;
pub use demo::DemoBackend;
pub use fake::FakeBackend;

/// `playergency-launcher --steam-artwork`: the library pictures of the launcher's existing Steam entry, now, on the
/// real machine (lines to print, and whether any account got them).
pub fn steam_artwork(layout: &pgl_core::Layout) -> (Vec<String>, bool) {
    let env = steam::SteamEnv::real(layout);
    let exe = steam::shortcut_exe(&env, layout);
    steam::artwork_now(&env, &exe, &crate::steam_art::ARTWORK)
}

/// Whether a Steam account on this machine already has the launcher's entry (install.sh's `--add-to-steam` or
/// SteamOS's "Add to Steam", an earlier „Dodaj do Steam”): then the first start skips its Steam step and Home never
/// offers it. Read only.
pub fn steam_entry_exists(layout: &pgl_core::Layout) -> bool {
    let env = steam::SteamEnv::real(layout);
    steam::entry_exists(&env, layout)
}

/// The name Steam shows for the account „Dodaj do Steam” writes to, when this device has several Steam accounts
/// (`steam::target_name`). Read only; for the screen only, never logged.
pub fn steam_target_name(layout: &pgl_core::Layout) -> Option<String> {
    steam::target_name(&steam::SteamEnv::real(layout))
}

/// What `--add-to-steam` exits with besides 0 (added, or already there, on at least one account) and 1 (failed),
/// so install.sh can tell the cases apart without reading the lines.
pub mod add_exit {
    /// Steam runs: nothing written, Steam left alone (the first start's Steam step or Ustawienia do it later).
    pub const STEAM_RUNNING: u8 = 3;
    /// No Steam install in the home folder.
    pub const NO_STEAM: u8 = 4;
    /// Only a Flatpak Steam, which is not written to.
    pub const FLATPAK_ONLY: u8 = 5;
    /// Started by Steam (gaming mode): its files are not ours to change now.
    pub const NOT_NOW: u8 = 6;
    /// Several Steam accounts and none known to be the one signed in last: nothing written.
    pub const ACCOUNT_UNKNOWN: u8 = 7;
}

/// `playergency-launcher --add-to-steam`: „Dodaj do Steam” on the real machine, without a window and without closing
/// Steam (`restart` false: a running Steam is only reported). Lines to print and the exit code.
pub fn steam_add(layout: &pgl_core::Layout) -> (Vec<String>, u8) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => return (vec![format!("steam: {e}")], 1),
    };
    let logged = Arc::new(Mutex::new(Vec::new()));
    let sink = logged.clone();
    let log: steam::Log = Arc::new(move |line: &str| {
        if let Ok(mut lines) = sink.lock() {
            lines.push(line.to_string());
        }
    });
    let env = steam::SteamEnv::real(layout);
    let outcome = runtime.block_on(steam::add(
        &env,
        layout,
        crate::steam_art::ARTWORK,
        false,
        log,
    ));
    let mut lines = logged.lock().map(|l| l.clone()).unwrap_or_default();
    let (more, code) = match outcome {
        Ok(outcome) => add_report(&outcome),
        Err(e) => (vec![format!("steam: {e}")], 1),
    };
    lines.extend(more);
    (lines, code)
}

/// The lines and exit code of `--add-to-steam` for an outcome of the add flow. Account names are never printed.
pub(crate) fn add_report(outcome: &SteamOutcome) -> (Vec<String>, u8) {
    match outcome {
        SteamOutcome::Applied {
            accounts,
            flatpak,
            exe,
            ..
        } => {
            let mut lines: Vec<String> = accounts
                .iter()
                .map(|a| {
                    let dir = a.report.user_dir.display();
                    match (&a.report.problem, a.report.created, a.report.appid) {
                        (None, true, Some(id)) => format!("steam: {dir}: added (shortcut {id})"),
                        (None, true, None) => format!("steam: {dir}: added"),
                        (None, false, Some(id)) => {
                            format!("steam: {dir}: already there (shortcut {id}), pictures checked")
                        }
                        (None, false, None) => format!("steam: {dir}: already there"),
                        (Some(pgl_core::steam::shortcut::UserProblem::CorruptVdf(why)), ..) => {
                            format!(
                                "steam: {dir}: shortcuts.vdf cannot be read ({why}); left untouched"
                            )
                        }
                        (Some(pgl_core::steam::shortcut::UserProblem::NoEntry), ..) => {
                            format!("steam: {dir}: no entry")
                        }
                        (Some(pgl_core::steam::shortcut::UserProblem::Io(why)), ..) => {
                            format!("steam: {why}")
                        }
                    }
                })
                .collect();
            if *flatpak {
                lines.push(format!(
                    "steam: the Flatpak Steam is not written to: add {} there by hand",
                    exe.display()
                ));
            }
            let ok = accounts.iter().any(|a| a.report.problem.is_none());
            (lines, if ok { 0 } else { 1 })
        }
        SteamOutcome::NeedsRestart => (
            vec!["steam: Steam is running, nothing written".into()],
            add_exit::STEAM_RUNNING,
        ),
        SteamOutcome::NoSteam => (vec!["steam: no Steam found".into()], add_exit::NO_STEAM),
        SteamOutcome::FlatpakOnly { exe } => (
            vec![format!(
                "steam: only a Flatpak Steam, which is not written to: add {} there by hand",
                exe.display()
            )],
            add_exit::FLATPAK_ONLY,
        ),
        SteamOutcome::DesktopOnly => (
            vec!["steam: started by Steam: only from the desktop".into()],
            add_exit::NOT_NOW,
        ),
        SteamOutcome::ShutdownTimedOut => (
            vec!["steam: Steam did not close in time; nothing written".into()],
            add_exit::STEAM_RUNNING,
        ),
        SteamOutcome::AccountUnknown => (
            vec![
                "steam: several Steam accounts and none signed in last: nothing written (sign in to Steam, then add again)"
                    .into(),
            ],
            add_exit::ACCOUNT_UNKNOWN,
        ),
    }
}

/// The launcher's real Steam integration for a backend that is not core's (the dev build): the same steps core's
/// backend takes for `Cmd::SteamApply` and `Cmd::SteamArtworkOnly`, on the real machine.
pub struct SteamIntegration {
    env: steam::SteamEnv,
    layout: pgl_core::Layout,
}

impl SteamIntegration {
    pub fn real(layout: &pgl_core::Layout) -> SteamIntegration {
        SteamIntegration {
            env: steam::SteamEnv::real(layout),
            layout: layout.clone(),
        }
    }

    /// Adds the launcher to Steam; needs a tokio runtime.
    pub async fn apply(
        &self,
        restart: bool,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<SteamOutcome, Failure> {
        let log: steam::Log = std::sync::Arc::new(log);
        steam::add(
            &self.env,
            &self.layout,
            crate::steam_art::ARTWORK,
            restart,
            log,
        )
        .await
        .map_err(|e| Failure::from(&e))
    }

    /// Refreshes the library pictures of the entry Steam started us from; logged only.
    pub async fn artwork(&self, log: &(dyn Fn(&str) + Sync)) {
        let exe = steam::shortcut_exe(&self.env, &self.layout);
        steam::refresh_artwork(&self.env, &exe, crate::steam_art::ARTWORK, log).await;
    }
}

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pgl_core::launch::{LaunchPlan, LaunchWarning, Stop};
use pgl_core::mojang::version::JavaReq;
use pgl_core::preflight::Component;
use pgl_core::steam::shortcut::UserReport;
use pgl_core::{
    AuthError, Error, ErrorKind, HostInfo, InstanceConfig, Progress, QrMatrix, Secret, launch,
};
use tokio::sync::mpsc;

use crate::settings::AppSettings;

/// A signed-in player as the UI shows it: never a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerSummary {
    pub name: String,
    pub uuid: String,
    /// Microsoft refused the saved sign-in: Konto keeps the card, marked „Zaloguj ponownie”,
    /// and Play with it as the primary opens the sign-in.
    pub needs_sign_in: bool,
}

/// What a backend does not serve, so the screens never show a control that could only fail
/// (`crate::app::Variant::lacks`). Core's backend serves everything ([`Lacks::NOTHING`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lacks {
    /// `Cmd::UpdateJava`: Zaawansowane's „Sprawdź aktualizację Javy”.
    pub java_update: bool,
    /// `Cmd::RestoreVersions`: Zaawansowane's versions reset.
    pub version_reset: bool,
    /// `Cmd::HandoverProbe`: Diagnostyka's hand-over test.
    pub handover: bool,
    /// The launch does not read gamescope, GameMode or the JVM arguments of the instance (only
    /// the memory): those rows of Zaawansowane.
    pub launch_tuning: bool,
}

impl Lacks {
    pub const NOTHING: Lacks = Lacks {
        java_update: false,
        version_reset: false,
        handover: false,
        launch_tuning: false,
    };
}

/// What the UI asks the backend to do. Every command is answered with events, never a return
/// value.
// The settings by value (about 370 bytes since a game's own variables and wrapper): a few a minute, so boxing them
// would only cost every place that matches on it.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    /// For the updates worker (`crate::update`), not the backend: the shell hands it over.
    Update(crate::update::Request),
    /// Report the accounts, the Java tile and the default instance (created when missing).
    Refresh,
    /// Start a device-code sign-in (replaces one that is running). The account is added
    /// beside the stored ones (Konto's „Dodaj konto”); the first one is the primary.
    StartLogin,
    /// Start a guest's device-code sign-in („Zaloguj się jednorazowo”, a split card; replaces one that is running):
    /// verified like any, kept only in the backend's memory for this run, answered with [`BackendEvent::GuestDone`].
    StartGuestLogin,
    /// Stop the running sign-in.
    CancelLogin,
    /// Listen for pre-1.3 games opened to the LAN (`pgl_core::lan`; alpha7), from the split setup's first opening on
    /// for the rest of the run: [`BackendEvent::LanGames`] whenever the list changes.
    LanWatch,
    /// Forget the primary account (Profil's „Wyloguj”): [`Cmd::RemoveAccount`] of the first.
    Logout,
    /// „Usuń z tego urządzenia”: delete this account's token file (its worlds, settings and
    /// skin cache stay). The primary passes to the next account.
    RemoveAccount { uuid: String },
    /// „Ustaw jako główne”: single play and Home use this account from now on.
    SetPrimary { uuid: String },
    /// Sign in with the saved account, install what is missing and start `instance` (the one
    /// Home's tile names, or the one chosen in the Library). It becomes the instance Home's
    /// events are about until the next [`play_target`] is worked out (a refresh, a saved
    /// favourite, the game's end).
    Play { instance: String },
    /// „Otwórz na LAN” on a world of a pre-1.3 game (alpha8; what 26.3's „Otwórz w sieci LAN” is for one player): Play
    /// of `instance` with our server for its world `world` (a folder of its saves) bound to the network and announced
    /// (`pgl_core::lan`), the host's game joined to it. Signed-in accounts only: never offline.
    PlayLan { instance: String, world: String },
    /// A pre-1.3 game another launcher announced on the LAN (alpha8): Play of `instance` straight into `address` (the
    /// announcement's `ip:port`), through the game's own join check. Signed-in accounts only: never offline.
    JoinLan { instance: String, address: String },
    /// „Dołącz” on a server of Serwery: Play of `instance` (the game whose list the server is on) straight into
    /// `address` (`host[:port]`), the way the game's version takes a server at start (`split::join_args`:
    /// `--quickPlayMultiplayer` from 1.20, `--server`/`--port` 1.6–1.19, our jar's late join where the game
    /// connects too early). Play in every other way: the same sign-in (narrow offline included), install and checks.
    JoinServer { instance: String, address: String },
    /// Find the system's Javas (Zaawansowane's „Java gry”, asked once when it first opens): answered with
    /// [`BackendEvent::SystemJavas`].
    FindJavas,
    /// Replace an instance's tuning (`cfg.name` says which; its versions stay as stored).
    SaveInstance(InstanceConfig),
    /// Put `instance` on these versions (Wersja gry): its tuning stays, the next Play
    /// installs what changed.
    SetVersion {
        instance: String,
        minecraft: String,
        fabric_loader: Option<String>,
        /// Which loader `fabric_loader` is (Quilt where it is offered).
        loader: pgl_core::instance::LoaderKind,
        /// A NeoForge game's NeoForge version (then no `fabric_loader`); `None` for every other game.
        neoforge: Option<String>,
        /// A Forge game's Forge maven version (then no `fabric_loader`); `None` for every other game.
        forge: Option<String>,
    },
    /// Install Mojang's current Java runtime for the default instance.
    UpdateJava,
    /// Check every file of the default instance and download the broken ones again.
    Repair,
    /// Put the default instance back on the default versions (the latest release with the
    /// latest stable Fabric); its tuning is kept when its settings can still be read.
    RestoreVersions,
    /// Add the launcher to Steam; `restart` allows closing a running Steam first.
    SteamApply { restart: bool },
    /// Refresh the Steam artwork of an existing entry.
    SteamArtworkOnly,
    /// Start the screen hand-over probe the way a game is started.
    HandoverProbe,
    /// Ask the running game to close (Home's "Zakończ grę", after its confirmation): SIGTERM to the game, SIGKILL
    /// after `launch::STOP_GAME_GRACE`; it ends with `GameExited` as any game does. Nothing running: ignored.
    StopGame,
    /// Write the launcher's own settings (`launcher.toml`).
    SaveSettings(AppSettings),
    /// Make this PNG (64×64 or 64×32) the Minecraft profile's skin, for slim or classic arms;
    /// answered with [`BackendEvent::Skin`]. Without an account it is refused the same way.
    SkinUpload { png: Vec<u8>, slim: bool },
    /// Put the profile back on the default skin; answered with [`BackendEvent::Skin`].
    SkinReset,
    /// Wear the owned cape with this id, or (`None`) no cape; answered with [`BackendEvent::Skin`].
    CapeSet { id: Option<String> },
    /// Start a split-screen session (the setup screen that fills it is S6.6): every player's
    /// session refreshed one at a time, then sway and all games at once. While it runs it is a game as any
    /// (pad ignored, keyboard gated, „Zakończ grę” ends it); it ends with `GameExited` and `SplitSummary`.
    SplitStart(SplitRequest),
    /// „Zezwól” on the split setup (splitall step 2): the narrow udev rule for keyboards and mice through `pkexec`
    /// (the system's password dialog), then every keyboard and mouse opened again: `SplitAccess`.
    SplitAllowInput,
}

/// One split player: a stored account and what it plays with (the pad's node(s) the player joined with; none for
/// the keyboard-and-mouse player).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitPlayer {
    pub uuid: String,
    /// The game (instance) this player runs (a pack per player). Player 1's is the session's: its world, its
    /// logs' names.
    pub instance: String,
    pub pad_nodes: Vec<PathBuf>,
    pub keyboard_mouse: bool,
    /// A keyboard-and-mouse player's own keyboard and mice (`pgl_core::split::seats`, picked in the setup); empty:
    /// the one keyboard-and-mouse player on sway's own keyboard.
    pub kbm_nodes: Vec<PathBuf>,
    /// A guest of the setup („Zaloguj się jednorazowo”): signed in from the backend's memory, never stored.
    pub guest: bool,
    /// The pad's hint key (`pgl_core::split::PadNode::hint_key`: its USB port, or `steam:vvvv:pppp` for Steam's
    /// virtual pad of a model no other slot has): the session remembers this account for it in the accounts index,
    /// so the setup preselects it next time. `None` for the keyboard and a Steam pad without a unique model.
    pub pad_hint: Option<String>,
}

/// Where a split session's games start (title screens by default).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SplitWorld {
    /// „Menu gry”: every game on its own title screen.
    #[default]
    Menu,
    /// Player 1's world, by its folder in player 1's `saves/`: player 1 quick-plays into it
    /// (`--quickPlaySingleplayer`), the others start on their title screens and join from there (the pad mod).
    World(String),
    /// „Nowy świat”: player 1's game opens the create-world screen at its first title screen (the pad mod's
    /// `-Dplayergency.split.newworld=true`); the others start on their title screens.
    NewWorld,
    /// „Serwer”: every game quick-plays into this address (`--quickPlayMultiplayer`).
    Server(String),
}

/// What [`Cmd::SplitStart`] starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitRequest {
    pub layout: pgl_core::split::Layout,
    /// The output sway fills (the launcher's monitor, or Steam's gamescope output in gaming mode).
    pub outer: (u32, u32),
    /// Player 1 first.
    pub players: Vec<SplitPlayer>,
    pub world: SplitWorld,
    /// „Otwórz na LAN” (alpha7): a pre-1.3 host's server binds every interface and is announced to the LAN
    /// (`pgl_core::lan`). False keeps the session on loopback.
    pub lan: bool,
}

impl SplitRequest {
    /// Player 1's game: the session's (its world, its logs' names).
    pub fn host_instance(&self) -> &str {
        self.players.first().map_or("", |p| p.instance.as_str())
    }

    /// Every game the session runs, once each, in player order.
    pub fn instances(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for p in &self.players {
            if !out.contains(&p.instance.as_str()) {
                out.push(&p.instance);
            }
        }
        out
    }
}

impl Cmd {
    /// `Play` of `instance`.
    pub fn play(instance: &str) -> Cmd {
        Cmd::Play {
            instance: instance.to_string(),
        }
    }
}

/// What the backend tells the UI.
// `Instance` carries the settings by value (about 320 bytes since „Język gry”): a few events a minute through a
// channel, so boxing them would only cost the 55 places that match on it.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendEvent {
    /// The pre-1.3 games announced on the LAN now ([`Cmd::LanWatch`]).
    LanGames(Vec<pgl_core::lan::Game>),
    /// The instance Home's Play starts now ([`play_target`]): the tile, `Instance`,
    /// `LastPlayed`, Zaawansowane's repair, Java update and versions reset are about it. Sent
    /// before those events whenever it may have changed.
    Target(String),
    /// The state of the Java tile.
    Home(JavaTile),
    /// The stored accounts, the device's primary account first (single play and Home's face
    /// use the first).
    Accounts(Vec<PlayerSummary>),
    /// The accounts index's "last account per pad" hints (pad port → uuid), for the split setup's preselection.
    PadHints(Vec<(String, String)>),
    /// The cached skin faces of stored accounts (8×8 ARGB, the hat layer over the face), by
    /// uuid; an account without a cached skin is absent.
    AccountFaces(Vec<(String, Vec<u32>)>),
    /// The Xbox gamertags remembered from sign-in, by uuid; an account without one is absent.
    AccountGamertags(Vec<(String, String)>),
    /// What each account is positively known to own, from its last sign-in: (uuid, Java, Bedrock for PC).
    /// Absent means unknown, never „does not own”.
    AccountEditions(Vec<(String, bool, bool)>),
    /// A device code to show: the address, the code to type there, the address as a QR code
    /// and when the code stops working.
    DeviceCode {
        uri: String,
        user_code: String,
        qr: QrMatrix,
        expires_at: Instant,
    },
    LoginDone(PlayerSummary),
    /// A guest signed in ([`Cmd::StartGuestLogin`]): never in [`BackendEvent::Accounts`].
    GuestDone(PlayerSummary),
    LoginFailed(Failure),
    /// Install progress of a Play or a repair.
    Progress(Progress),
    /// Progress of a Java runtime update (shown without a step number).
    JavaProgress(Progress),
    Warnings(Vec<LaunchWarning>),
    /// The Play that runs goes on offline by itself (the sign-in servers could not be reached; narrow offline play):
    /// single player and LAN only. Sent before its progress; a toast and the tile say so until the game exits.
    Offline,
    /// The Javas found on this system (`pgl_core::java::system_javas`), for Zaawansowane's „Java gry”: the answer to
    /// [`Cmd::FindJavas`].
    SystemJavas(Vec<pgl_core::java::SystemJava>),
    /// Play stopped: the Java the player chose for the game does not run or is too old for it (Zaawansowane, „Java
    /// gry”). Ends a Play as `Failed(Origin::Play, …)` does.
    JavaRefused,
    /// An offline Play stopped: the game needs files that cannot be downloaded without the internet. Ends a Play
    /// as `Failed(Origin::Play, …)` does.
    OfflineNotInstalled,
    /// A game (or the hand-over probe) is starting; pad input is closed until it exits.
    GameStarted,
    /// The started game's window is up ([`pgl_core::launch::window_up`] in its output, or
    /// [`WINDOW_UP_BOUND`] passed without it): the tile says "running" from here on. Sent at most once
    /// per game, only between `GameStarted` and `GameExited`.
    GameWindowUp,
    GameExited {
        code: Option<i32>,
        log: PathBuf,
    },
    /// How many whole days ago the game last ran here (0: within the last 24 hours). Read off
    /// the newest game log; sent with a refresh and after a game, once there is one. (`None`,
    /// "never", is what the UI starts from; no backend sends it today.)
    LastPlayed(Option<u32>),
    /// The default instance's settings, the host they apply to and, once installed, the Java
    /// runtime it uses.
    Instance(InstanceConfig, HostInfo, Option<JavaReq>),
    /// The default instance has no settings to show, and why. Sent wherever `Instance` would
    /// be; an `Instance` that follows says they are there (again).
    NoInstance(NoSettings),
    /// A Java update finished; true when the runtime changed.
    JavaUpdated(bool),
    Repaired,
    /// The default instance is on the default versions again (`Instance` and `Home` follow).
    VersionsRestored,
    Steam(SteamOutcome),
    /// Something failed: what it was (so "try again" repeats the right thing) and why.
    Failed(Origin, Failure),
    /// Play was refused before the game started: these are missing (`pgl_core::preflight`), each with its fix
    /// on screen. Ends a Play as `Failed(Origin::Play, …)` does.
    PlayBlocked(Vec<Component>),
    /// Play was refused before the game started: the mods in its folder cannot load together
    /// (`pgl_core::modcheck`, what Fabric would refuse in its mouse-only window). The message names the first
    /// and offers fixes. Ends a Play as `PlayBlocked` does.
    ModsBlocked {
        instance: String,
        findings: Vec<pgl_core::modcheck::Finding>,
    },
    /// Why the game that just exited failed, read from its log (Fabric's refusal of the mods); sent right
    /// after that game's `GameExited`.
    GameFailedWhy(String),
    /// The game that just exited crashed inside Java (HotSpot wrote its crash file): where its redacted copy is
    /// (`pgl_core::crashfile`, no token in it). Sent after that game's `GameExited` (and a split's summary).
    GameCrashReport(PathBuf),
    /// A split session did not start: the player whose sign-in failed (`None`: the device, e.g. no sway) and why,
    /// in plain Polish.
    SplitFailed {
        player: Option<u8>,
        message: String,
    },
    /// A split start installs or checks a game (every distinct pack before the start): the players whose
    /// cards it is for. The `Progress` events that follow are that game's, until the next of these or the start.
    SplitPreparing(Vec<u8>),
    /// A split session ended: one line per player (played / crashed with its log / lost pad).
    /// One line per player, in both languages (the UI shows its own).
    SplitSummary(Vec<crate::library::Text>),
    /// After „Zezwól”: whether several keyboards can be read now, and the dialog's failure if it gave one.
    SplitAccess(pgl_core::split::seats::Access, Option<String>),
    /// A job was not started because a job of another kind is running. (A repeat of the
    /// running job, such as a second press of Play, is dropped without a word.)
    Ignored(JobKind),
    /// A scenario demo switched to this scenario (the test rig): the UI starts over, as if
    /// just opened, and what came before this event is forgotten. No other backend sends it.
    Restarted(demo::Scenario),
    /// The profile's skin as cached in `skin/profile.*` changed (read at start, at a sign-in,
    /// at Play, after an upload or a reset): Skórka and Home's face are read again.
    SkinChanged,
    /// An upload, a reset or a cape change ended.
    Skin(SkinAction, std::result::Result<(), SkinFailure>),
    /// The primary account's owned capes as cached (`skin/profiles/<uuid>/capes.*`): read at start, at a sign-in,
    /// at Play and after a cape change. `None`: not read yet for this account (or nobody signed in).
    Capes(Option<Vec<crate::library::skins::OwnedCape>>),
}

/// What [`BackendEvent::Skin`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinAction {
    Upload,
    Reset,
    /// A cape put on.
    CapeSet,
    /// The cape taken off.
    CapeHide,
}

/// Why a skin upload or reset failed, as the toast says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinFailure {
    /// 429: Mojang limits how often a skin changes – try again in a moment.
    TryLater,
    /// No account, or one that has to sign in again.
    SignIn,
    /// The picture is not a skin (checked before sending).
    NotASkin,
    /// The profile does not own that cape (any more): the list is read again.
    CapeNotOwned,
    /// This backend has no Minecraft account to change (a demo, the dev build): the choice
    /// stays saved in the launcher only.
    Unavailable,
    Other(ErrorKind),
}

impl From<&Error> for SkinFailure {
    fn from(e: &Error) -> Self {
        match e {
            Error::Status { status: 429, .. } => SkinFailure::TryLater,
            Error::BadData(m) if m.starts_with("not a skin PNG") => SkinFailure::NotASkin,
            Error::BadData(m) if m == pgl_core::skin::CAPE_NOT_OWNED => SkinFailure::CapeNotOwned,
            _ if e.kind() == ErrorKind::SignInAgain => SkinFailure::SignIn,
            _ => SkinFailure::Other(e.kind()),
        }
    }
}

/// The mod check of the pre-flight on the game folder `game_dir` of `instance` (its `mods/` as Fabric would
/// load them, the versions from the instance's files): `ModsBlocked` when they cannot load together. Fabric's
/// whole check where the game runs Fabric's mods (Fabric, Quilt, Legacy Fabric, Babric); on Quilt, Forge and NeoForge
/// also what the mods need of that loader's own version (`pgl_core::loaderfit`, fail open). Nothing for vanilla.
pub fn mods_blocked(
    layout: &pgl_core::Layout,
    instance: &str,
    game_dir: &Path,
) -> Option<BackendEvent> {
    use pgl_core::loaderfit::{self, Loader};
    use pgl_core::modcheck;
    let env = modcheck::env_for(layout, instance);
    let mut findings = match env.fabricloader {
        Some(_) => modcheck::check(&modcheck::scan_dir(&game_dir.join("mods")), &env),
        None => Vec::new(),
    };
    if let Ok(cfg) = pgl_core::instance::load(layout, instance)
        && let Some((loader @ (Loader::Quilt | Loader::Forge | Loader::NeoForge), current)) =
            Loader::of(&cfg)
    {
        findings.extend(
            (loaderfit::refusing(&cfg, game_dir).iter())
                .map(|n| loaderfit::finding(n, loader, current)),
        );
    }
    (!findings.is_empty()).then(|| BackendEvent::ModsBlocked {
        instance: instance.to_string(),
        findings,
    })
}

/// After a game: when its log shows the window came up, the mods it ran on are proven, and the snapshot from
/// before their last change is no longer offered as the way back (`modrinth::snapshot`). `game_dir`'s parent holds
/// the snapshot, beside the record.
pub fn game_reached(game_dir: &Path, log: &Path) {
    let Ok(text) = std::fs::read_to_string(log) else {
        return;
    };
    if text.lines().any(pgl_core::launch::window_up)
        && let Some(dir) = game_dir.parent()
    {
        pgl_core::modrinth::snapshot::mark_tested(dir);
    }
}

/// The longest end of a game log read for the reason of a failed start.
const WHY_READ: u64 = 512 * 1024;

/// `GameFailedWhy` for a game that exited with `code`: Fabric's refusal near the end of its log, if any.
pub fn failed_why(code: Option<i32>, log: &Path) -> Option<BackendEvent> {
    use std::io::Read as _;
    if matches!(code, None | Some(0)) {
        return None;
    }
    use std::io::Seek as _;
    let mut text = String::new();
    let mut f = std::fs::File::open(log).ok()?;
    // The end: a refusal is the last thing a start writes.
    let len = f.metadata().ok()?.len();
    f.seek(std::io::SeekFrom::Start(len.saturating_sub(WHY_READ)))
        .ok()?;
    let mut bytes = Vec::new();
    f.take(WHY_READ).read_to_end(&mut bytes).ok()?;
    text.push_str(&String::from_utf8_lossy(&bytes));
    pgl_core::modcheck::fabric_failure(&text).map(BackendEvent::GameFailedWhy)
}

/// Whether `name` is a game log of `instance`: `<instance>-YYYYmmdd-HHMMSS.log` exactly, so an
/// instance never reads the logs of another whose id starts with its own (`vanilla` and
/// `vanilla-plus`).
pub fn is_game_log_of(name: &str, instance: &str) -> bool {
    name.strip_prefix(instance)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_suffix(".log"))
        .is_some_and(|stamp| {
            let b = stamp.as_bytes();
            b.len() == 15
                && b[8] == b'-'
                && b.iter()
                    .enumerate()
                    .all(|(i, c)| i == 8 || c.is_ascii_digit())
        })
}

/// When `instance`'s game last ran here: the newest write of its game logs in `logs` (a log is
/// written until the game exits, so a long game counts from its end). `None`: never.
pub fn last_game(logs: &Path, instance: &str) -> Option<std::time::SystemTime> {
    std::fs::read_dir(logs)
        .ok()?
        .flatten()
        .filter(|e| is_game_log_of(&e.file_name().to_string_lossy(), instance))
        .filter_map(|e| e.metadata().ok()?.modified().ok())
        .max()
}

/// When `instance` was last played as far as Home and Moje gry are concerned: [`last_game`],
/// with a log older than the instance's folder left out (a log of a removed instance whose id
/// a new one took again; removing an instance deletes its logs, this is the second guard). The
/// folder's birth time, not `instance.toml`'s: that file is written again by every settings
/// save. A file system without birth times, and the default instance, read every log (removing
/// it deletes its logs, and it is never made again).
pub fn last_played(layout: &pgl_core::Layout, instance: &str) -> Option<std::time::SystemTime> {
    let newest = last_game(&layout.logs(), instance)?;
    if instance == pgl_core::instance::DEFAULT_INSTANCE {
        return Some(newest);
    }
    let born = layout
        .instance(instance)
        .ok()
        .and_then(|d| std::fs::metadata(d).ok()?.created().ok());
    match born {
        Some(born) if newest < born => None,
        _ => Some(newest),
    }
}

/// The instance Home's Play starts: the favourite while it
/// exists; else the one played last (its newest game log); else the default while it is there or
/// still to be made (a first start); else the first instance. With no game at all the default's
/// id, which nothing starts (Home's tile then leads to Biblioteka).
pub fn play_target(layout: &pgl_core::Layout, favourite: Option<&str>) -> String {
    use pgl_core::instance::{DEFAULT_INSTANCE, default_wanted, list};
    // „Wsparcie VR” off: a VR game is shown nowhere, so Home's Play never starts one (it stays on disk).
    let vr = crate::settings::AppSettings::load(layout).vr;
    let names: Vec<String> = (list(layout).unwrap_or_default().into_iter())
        .filter(|n| vr || !crate::library::packs::is_vr_game(layout, n))
        .collect();
    if let Some(fav) = favourite
        && names.iter().any(|n| n == fav)
    {
        return fav.to_string();
    }
    names
        .iter()
        .filter_map(|n| Some((last_played(layout, n)?, n)))
        .max()
        .map(|(_, n)| n.clone())
        .or_else(|| (!default_wanted(layout)).then(|| names.first().cloned())?)
        .unwrap_or_else(|| DEFAULT_INSTANCE.to_string())
}

/// [`play_target`] with `launcher.toml`'s favourite. A favourite that is no longer an instance
/// (removed, also by a removal that failed half-way) is taken out of the file: it would come
/// back as the star of a new instance that gets the same id.
pub fn play_target_saved(layout: &pgl_core::Layout) -> String {
    let mut settings = crate::settings::AppSettings::load(layout);
    if let Some(fav) = settings.favourite.as_deref()
        && let Ok(names) = pgl_core::instance::list(layout)
        && !names.iter().any(|n| n == fav)
    {
        settings.favourite = None;
        let _ = crate::settings::AppSettings::save(&settings, layout);
    }
    play_target(layout, settings.favourite.as_deref())
}

/// Why the default instance has no settings to show ([`BackendEvent::NoInstance`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoSettings {
    /// They were never made: the version lists they start from could not be fetched yet.
    /// A Play makes them.
    NotMade,
    /// The settings file is there and cannot be used (broken by hand, or by a newer
    /// launcher).
    Unreadable,
}

/// What a [`BackendEvent::Failed`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Play,
    UpdateJava,
    Repair,
    RestoreVersions,
    HandoverProbe,
    SaveInstance,
    SaveSettings,
    Logout,
    Steam,
    /// The backend itself (it could not start, the data folder is locked, a task broke):
    /// nothing to repeat.
    Backend,
}

/// The commands of which only one runs at a time: they change the install or own the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Play,
    UpdateJava,
    Repair,
    RestoreVersions,
    HandoverProbe,
}

/// The Java tile on Home. The backend reports the resting states; `Installing` is what the
/// shell shows from [`BackendEvent::Progress`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JavaTile {
    NeedsLogin,
    /// The game was never installed here: the first Play downloads it.
    InstallNeeded,
    /// An install exists, but not for the versions the instance now names: Play downloads
    /// what changed first. `from` is what the install was made for, when its record says
    /// so, so the tile can name the update ("26.2 → 26.3").
    UpdateAvailable {
        from: Option<InstalledFor>,
    },
    /// An install exists for the right versions, but its record cannot be read or its Java
    /// runtime is gone: Play puts the files right first.
    RepairNeeded,
    Installing(Progress),
    Ready {
        version: String,
    },
    Running,
}

/// The versions an install on disk was made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledFor {
    pub minecraft: String,
    pub fabric_loader: Option<String>,
}

/// One Steam account and what adding the launcher did there.
#[derive(Clone, PartialEq, Eq)]
pub struct SteamAccount {
    /// Core's report: the account folder, our entry's appid, whether it was new, a problem.
    pub report: UserReport,
    /// The account's name as Steam shows it (`PersonaName` in Steam's `loginusers.vdf`), for
    /// the screen only: never logged (`Debug` hides it), never written anywhere.
    pub name: Option<String>,
    /// Other entries of ours on this account (an older copy added by hand beside ours). They
    /// are never deleted: the screen asks for them to be removed by hand.
    pub duplicates: usize,
}

impl std::fmt::Debug for SteamAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SteamAccount")
            .field("report", &self.report)
            .field("name", &self.name.as_ref().map(|_| "<hidden>"))
            .field("duplicates", &self.duplicates)
            .finish()
    }
}

/// How adding the launcher to Steam ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamOutcome {
    /// What was done on each account of the native Steam installs.
    Applied {
        accounts: Vec<SteamAccount>,
        /// A Flatpak Steam is there too. It is not supported: nothing is written under it, and
        /// the screen says how to add the launcher to it by hand.
        flatpak: bool,
        /// Steam was closed for this and started again.
        restarted: bool,
        /// The launcher's fixed place, the program the entry starts (shown for adding by hand).
        exe: PathBuf,
    },
    /// Only a Flatpak Steam is there, which is not supported: nothing was written. The offer
    /// counts as answered.
    FlatpakOnly { exe: PathBuf },
    /// Steam is running and has to be closed first.
    NeedsRestart,
    /// Started by Steam (gaming mode): only possible from the desktop.
    DesktopOnly,
    /// No Steam install was found in the home folder.
    NoSteam,
    /// Steam did not close in time; nothing was written, and it still runs.
    ShutdownTimedOut,
    /// Several Steam accounts on this device and none known to be the one signed in last (`loginusers.vdf` has no
    /// `MostRecent` of a folder here): nothing was written, Steam was left alone. Adding never writes to every
    /// account, which on a shared PC are other people's; the screen asks to sign in to Steam and check again.
    AccountUnknown,
}

/// Where the UI sends its commands.
pub trait Backend {
    fn send(&self, cmd: Cmd);

    /// True while a game (or the hand-over probe) started by this backend runs. The shell
    /// refuses to quit meanwhile and says "close the game first".
    fn game_running(&self) -> bool;

    /// Stops the backend and waits for it: a game that still runs is asked to close (SIGTERM
    /// to its process group, SIGKILL after `launch::STOP_GRACE`), every other task is
    /// dropped, and only then is the data folder's lock released. Dropping the backend does
    /// the same. Commands sent afterwards are ignored.
    fn shutdown(&self);
}

/// Closes pad input for as long as a child owns the screen, and opens it again on every way
/// out (the child exits, it never starts, the task is dropped).
struct InputPause {
    pad_paused: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
}

impl InputPause {
    fn new(pad_paused: &Arc<AtomicBool>, running: &Arc<AtomicBool>) -> Self {
        pad_paused.store(true, Ordering::SeqCst);
        running.store(true, Ordering::SeqCst);
        Self {
            pad_paused: pad_paused.clone(),
            running: running.clone(),
        }
    }
}

impl Drop for InputPause {
    fn drop(&mut self) {
        self.pad_paused.store(false, Ordering::SeqCst);
        self.running.store(false, Ordering::SeqCst);
    }
}

/// Runs a game (or the probe) the one way every backend does: input closed, `GameStarted`,
/// the child in a process group of its own with a redacted log, input open again. The
/// `GameExited` event is returned, not sent: the caller sends it once it has let go of
/// whatever a next job needs, so a command sent in answer to it is never refused. When the
/// child cannot be started the input is open again before the error is returned. Once `stop`
/// is requested the child is asked to close (see `launch::spawn_in_group`); after the request
/// nothing is started any more (`None`).
async fn run_child(
    events: &async_channel::Sender<BackendEvent>,
    pad_paused: &Arc<AtomicBool>,
    running: &Arc<AtomicBool>,
    stop: &Stop,
    plan: LaunchPlan,
    log: &Path,
    secrets: &[&Secret],
) -> pgl_core::Result<Option<BackendEvent>> {
    if stop.is_requested() {
        return Ok(None);
    }
    let pause = InputPause::new(pad_paused, running);
    let _ = events.try_send(BackendEvent::GameStarted);
    let up = Arc::new(AtomicBool::new(false));
    let tell_up = {
        let (up, events) = (up.clone(), events.clone());
        move || {
            if !up.swap(true, Ordering::SeqCst) {
                let _ = events.try_send(BackendEvent::GameWindowUp);
            }
        }
    };
    // A game whose output never says so (another loader, a log line that changed) is "running" after the bound.
    let fallback = tokio::spawn({
        let tell_up = tell_up.clone();
        async move {
            tokio::time::sleep(WINDOW_UP_BOUND).await;
            tell_up();
        }
    });
    let mut watch = |line: &str| {
        if !up.load(Ordering::SeqCst) && launch::window_up(line) {
            tell_up();
        }
    };
    // GameMode in the Flatpak goes through the portal (the host's gamemoderun is not in the sandbox).
    #[cfg(target_os = "linux")]
    let gamemode = pgl_core::host::in_flatpak().then(|| {
        tokio::spawn(crate::flatpak_portal::register_games(|line: &str| {
            eprintln!("{line}");
        }))
    });
    // No Flatpak (nor GameMode) outside Linux.
    #[cfg(not(target_os = "linux"))]
    let gamemode: Option<tokio::task::JoinHandle<()>> = None;
    let status =
        launch::spawn_in_group_watching(plan, log, secrets, stop, launch::STOP_GRACE, &mut watch)
            .await;
    fallback.abort();
    if let Some(g) = gamemode {
        g.abort();
    }
    // Nothing more about this game's window once it has ended (a late timer would say "running").
    up.store(true, Ordering::SeqCst);
    let status = status?;
    drop(pause);
    Ok(Some(BackendEvent::GameExited {
        code: status.code(),
        log: log.to_path_buf(),
    }))
}

/// A split session without a compositor ([`pgl_core::split::direct`]) run as one game: started,
/// its window up when the first player's is, input paused while it runs, one exit at the end whose code is the
/// first player's that did not exit 0 (0 when all did) and whose log is `log`, the session's own (one line per
/// player's start and exit).
#[allow(clippy::too_many_arguments)]
async fn run_direct(
    events: &async_channel::Sender<BackendEvent>,
    pad_paused: &Arc<AtomicBool>,
    running: &Arc<AtomicBool>,
    stop: &Stop,
    players: Vec<pgl_core::split::direct::DirectPlayer>,
    state_dir: &Path,
    share: Option<(&Path, u8)>,
    log: &Path,
    secrets: &[&Secret],
) -> pgl_core::Result<Option<BackendEvent>> {
    use std::io::Write as _;
    struct Watch {
        events: async_channel::Sender<BackendEvent>,
        up: Arc<AtomicBool>,
        log: std::sync::Mutex<std::fs::File>,
    }
    impl pgl_core::split::direct::Watch for Watch {
        fn line(&self, text: &str) {
            if let Ok(mut f) = self.log.lock() {
                let _ = writeln!(f, "{text}");
            }
        }
        fn window_up(&self, n: u8) {
            self.line(&format!("player {n}: window up"));
            if !self.up.swap(true, Ordering::SeqCst) {
                let _ = self.events.try_send(BackendEvent::GameWindowUp);
            }
        }
    }
    if stop.is_requested() {
        return Ok(None);
    }
    let file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(log)
        .map_err(|source| pgl_core::Error::Io {
            path: log.to_path_buf(),
            source,
        })?;
    let pause = InputPause::new(pad_paused, running);
    let _ = events.try_send(BackendEvent::GameStarted);
    let up = Arc::new(AtomicBool::new(false));
    let watch = Watch {
        events: events.clone(),
        up: up.clone(),
        log: std::sync::Mutex::new(file),
    };
    // As `run_child`: a session whose games never say so is "running" after the bound.
    let fallback = tokio::spawn({
        let (events, up) = (events.clone(), up.clone());
        async move {
            tokio::time::sleep(WINDOW_UP_BOUND).await;
            if !up.swap(true, Ordering::SeqCst) {
                let _ = events.try_send(BackendEvent::GameWindowUp);
            }
        }
    });
    let states = pgl_core::split::direct::run(
        players,
        state_dir,
        share,
        secrets,
        stop,
        launch::STOP_GRACE,
        &watch,
    )
    .await;
    fallback.abort();
    up.store(true, Ordering::SeqCst);
    drop(pause);
    let code = (states.iter().map(|s| s.code))
        .find(|c| *c != Some(0))
        .unwrap_or(Some(0));
    Ok(Some(BackendEvent::GameExited {
        code,
        log: log.to_path_buf(),
    }))
}

/// The stop of the game that runs now: asked for by `Cmd::StopGame`, or by the backend's shutdown. A game gets a
/// fresh one ([`GameStops::begin`]), so a stop asked for never carries over to the next Play.
#[derive(Debug, Default)]
pub(crate) struct GameStops(std::sync::Mutex<Option<Stop>>);

impl GameStops {
    /// The stop for a game about to start, already requested once `shutdown` is; the handle forwards a later
    /// shutdown and is aborted by the caller when the game has ended.
    pub(crate) fn begin(&self, shutdown: &Stop) -> (Stop, tokio::task::JoinHandle<()>) {
        let game = Stop::new();
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(game.clone());
        }
        let forward = {
            let (shutdown, game) = (shutdown.clone(), game.clone());
            tokio::spawn(async move {
                shutdown.requested().await;
                game.request();
            })
        };
        (game, forward)
    }

    /// The game has ended: a `StopGame` from now on has nothing to stop.
    pub(crate) fn end(&self) {
        if let Ok(mut slot) = self.0.lock() {
            slot.take();
        }
    }

    /// `Cmd::StopGame`: asks the running game, if any, to close within the player's grace
    /// (`launch::STOP_GAME_GRACE`; a shutdown keeps `launch::STOP_GRACE`).
    pub(crate) fn request(&self) {
        if let Ok(slot) = self.0.lock()
            && let Some(stop) = slot.as_ref()
        {
            stop.request_within(launch::STOP_GAME_GRACE);
        }
    }
}

/// How long a started game may take to say its window is up before the tile says "running" anyway.
pub const WINDOW_UP_BOUND: Duration = Duration::from_secs(90);

/// How long a backend thread waits, after it was told to stop, for a game to close: the
/// grace the game gets, the wait after a kill, and a little for its log to be finished.
const GAME_CLOSE_BOUND: Duration = Duration::from_secs(launch::STOP_GRACE.as_secs() + 7);
/// How long the runtime may take to end once every task was stopped (blocking file work
/// cannot be interrupted).
const RUNTIME_END_BOUND: Duration = Duration::from_secs(3);

/// What to tell the UI when a backend task ended: a panic is a failure like any other (the
/// screen must not wait for an answer that never comes); a cancelled task is not.
pub(crate) fn panic_event(ended: &Result<(), tokio::task::JoinError>) -> Option<BackendEvent> {
    match ended {
        Err(e) if e.is_panic() => Some(BackendEvent::Failed(
            Origin::Backend,
            Failure {
                kind: ErrorKind::Other,
                auth: None,
                service: None,
            },
        )),
        _ => None,
    }
}

/// A backend's side of its thread: the command channel, the request to stop and the
/// thread's handle. Shutting down closes the channel, asks a running game to close and
/// joins the thread, which ends its runtime within a bound and only then lets go of what it
/// holds (the data folder's lock).
struct Link {
    tx: Mutex<Option<mpsc::UnboundedSender<Cmd>>>,
    stop: Stop,
    running: Arc<AtomicBool>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Link {
    fn new(
        tx: mpsc::UnboundedSender<Cmd>,
        stop: Stop,
        running: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    ) -> Link {
        Link {
            tx: Mutex::new(Some(tx)),
            stop,
            running,
            thread: Mutex::new(thread),
        }
    }

    fn send(&self, cmd: Cmd) {
        if let Ok(tx) = self.tx.lock()
            && let Some(tx) = tx.as_ref()
        {
            // The thread is gone only when it could not start, which it has reported.
            let _ = tx.send(cmd);
        }
    }

    fn game_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    fn shutdown(&self) {
        self.stop.request();
        if let Ok(mut tx) = self.tx.lock() {
            tx.take();
        }
        let thread = self.thread.lock().ok().and_then(|mut t| t.take());
        if let Some(thread) = thread {
            // A panic of the thread has nothing left to clean up here.
            let _ = thread.join();
        }
    }
}

/// A backend behind an `Arc` is a backend: the window keeps one handle, the thread that
/// waits for a signal keeps another, and either can shut it down.
impl<B: Backend + ?Sized> Backend for Arc<B> {
    fn send(&self, cmd: Cmd) {
        (**self).send(cmd);
    }

    fn game_running(&self) -> bool {
        (**self).game_running()
    }

    fn shutdown(&self) {
        (**self).shutdown();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Why something failed, as much as the UI needs to pick its text: never the error's own
/// (English) message, never a path or a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    pub kind: ErrorKind,
    /// The sign-in reason, when the failure was one: it refines the kind's text.
    pub auth: Option<AuthError>,
    /// The service a network failure came from (Modrinth, Mojang, the sign-in…): the text names it, and only a
    /// sign-in failure speaks of Microsoft confirming the account.
    pub service: Option<pgl_core::Service>,
}

impl From<&Error> for Failure {
    fn from(e: &Error) -> Self {
        Failure {
            kind: e.kind(),
            auth: match e {
                Error::Auth(a) => Some(*a),
                _ => None,
            },
            service: e.service(),
        }
    }
}

/// What the failure message offers as its main button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStep {
    /// Run the failed command again.
    Retry,
    /// Open the sign-in screen.
    SignIn,
    /// Ask Microsoft for a new device code.
    NewCode,
    /// Open Zaawansowane.
    OpenAdvanced,
    /// Nothing to do but close the message.
    Back,
}

#[cfg(test)]
mod failure_tests {
    use super::*;

    /// Core's `StopGame` asks for the player's grace (5 s); a shutdown, forwarded to the same game, keeps the start's
    /// (10 s), and the shorter one asked wins.
    #[tokio::test]
    async fn stop_game_asks_for_the_players_grace_and_a_shutdown_for_the_starts() {
        let stops = GameStops::default();
        let shutdown = Stop::new();
        let (game, forward) = stops.begin(&shutdown);
        shutdown.request();
        game.requested().await;
        assert_eq!(
            game.grace(),
            None,
            "a shutdown: the grace the game started with"
        );
        stops.request();
        assert_eq!(game.grace(), Some(launch::STOP_GAME_GRACE));
        forward.abort();
        stops.end();
        let (game, forward) = stops.begin(&Stop::new());
        stops.request();
        assert!(game.is_requested());
        assert_eq!(game.grace(), Some(launch::STOP_GAME_GRACE));
        forward.abort();
    }

    #[test]
    fn failure_from_error() {
        assert_eq!(
            Failure::from(&Error::Auth(AuthError::ChildAccount)),
            Failure {
                kind: ErrorKind::Other,
                auth: Some(AuthError::ChildAccount),
                service: None,
            }
        );
        assert_eq!(
            Failure::from(&Error::Auth(AuthError::NoClientId)),
            Failure {
                kind: ErrorKind::LocalConfig,
                auth: Some(AuthError::NoClientId),
                service: None,
            }
        );
        assert_eq!(
            Failure::from(&Error::Unsupported("x".into())),
            Failure {
                kind: ErrorKind::Unsupported,
                auth: None,
                service: None,
            }
        );
    }
}
