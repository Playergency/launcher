//! Starting the launcher: the settings, the pad thread, the backend, the signal watcher and
//! the window with the shell in it.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    App, AppContext as _, Bounds, Pixels, Size, TitlebarOptions, WindowBounds, WindowOptions, px,
    size,
};
use pgl_core::{ClientOpts, Ctx, Endpoints, HostInfo, Layout};

use crate::backend::demo::{Scenario, frozen_clock};
use crate::backend::{Backend, BackendEvent, CoreBackend, DemoBackend};
use crate::input::pad;
use crate::settings::AppSettings;
use crate::shell::{self, Shell, ShellInit};
use crate::signals::{self, Shutdown};
use crate::state::{AppState, Banner, Screen, SteamStart, SteamTargetName};
use crate::{Launch, NeedsLock, theme};

/// A desktop window's first size, in logical px: the 80×45 grid at a rem of 16.
pub const DEFAULT_WINDOW: (f32, f32) = (1280.0, 720.0);

/// After a signal's shutdown, how long the UI thread gets to quit by itself.
const QUIT_GRACE: std::time::Duration = std::time::Duration::from_secs(5);
/// On a signal, how long the UI thread gets to hand Zaawansowane's changes to the backend
/// before the shutdown starts anyway (a UI thread that does not answer never holds it up).
const SAVE_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// Opens the window at exactly this logical size (`WIDTHxHEIGHT`) with no minimum, never full
/// screen: for looking at a device's size on a desk (614x384 is the Deck in gaming mode).
pub const WINDOW_ENV: &str = "PGL_WINDOW";

/// `614x384` → that size. Anything else, or a side under 100 px, is ignored.
pub fn parse_window(text: &str) -> Option<Size<Pixels>> {
    let (w, h) = text.trim().split_once('x')?;
    let (w, h): (f32, f32) = (w.parse().ok()?, h.parse().ok()?);
    (w >= 100.0 && h >= 100.0 && w.is_finite() && h.is_finite()).then(|| size(px(w), px(h)))
}

/// The first size and the minimum size of a desktop window on a display of `display` logical
/// px. GPUI does not tell the scale before a window exists, so it is guessed from the display:
/// one too narrow for the whole grid at scale 1 is a scaled one, and gets the logical floor
/// (`theme::min_window(2.0)`). Neither size ever exceeds the display: a minimum the screen
/// cannot hold would make the window impossible to place.
pub fn desktop_window(display: Option<Size<Pixels>>) -> (Size<Pixels>, Size<Pixels>) {
    let scaled = display.is_some_and(|d| d.width.as_f32() < theme::MIN_WINDOW.0);
    let floor = theme::min_window(if scaled { 2.0 } else { 1.0 });
    let within = |want: Pixels, room: Option<Pixels>| {
        px(room.map_or(want.as_f32(), |room| want.as_f32().min(room.as_f32())))
    };
    let (room_w, room_h) = (display.map(|d| d.width), display.map(|d| d.height));
    let min = size(within(floor.width, room_w), within(floor.height, room_h));
    let first = size(
        within(px(DEFAULT_WINDOW.0), room_w).max(min.width),
        within(px(DEFAULT_WINDOW.1), room_h).max(min.height),
    );
    (first, min)
}

/// A started backend: the handle the window keeps and the events it gets.
pub type StartedBackend = (
    Arc<dyn Backend + Send + Sync>,
    async_channel::Receiver<BackendEvent>,
);

/// Starts a [`Variant`]'s backend for the real data folder, with the host and the flag that closes pad input.
pub type StartBackend =
    Box<dyn FnOnce(&Layout, &HostInfo, &Arc<AtomicBool>) -> anyhow::Result<StartedBackend>>;

/// What a binary that embeds the shell changes about it: the dev build (`crates/pgl-dev`) brings its own backend
/// in place of core's, a banner on every screen and a fixed player. The shipped launcher has none ([`run`]); its
/// texts and code stay out of this crate, so a release binary carries neither.
pub struct Variant {
    pub banner: Banner,
    /// Started in place of `CoreBackend` (a `--demo` run keeps the demo's backend, under the banner).
    pub start: StartBackend,
    /// The game folder this backend's Play starts for an instance (servers, worlds, mods), in
    /// place of core's `instances/<id>/.minecraft`.
    pub game_dir: fn(&Layout, &str) -> std::path::PathBuf,
    /// What only that instance uses outside `instances/<id>/`, removed with it (core: nothing).
    pub own_dir: fn(&Layout, &str) -> Option<std::path::PathBuf>,
    /// What its backend does not serve: those controls are not shown.
    pub lacks: crate::backend::Lacks,
}

/// The game folder core's Play starts for `instance`: its `.minecraft` (`GameDirs` refuses a bad
/// name before it gets here).
pub fn core_game_dir(layout: &Layout, instance: &str) -> std::path::PathBuf {
    layout
        .instance(instance)
        .unwrap_or_else(|_| {
            layout
                .instances()
                .join(pgl_core::instance::DEFAULT_INSTANCE)
        })
        .join(".minecraft")
}

/// Core's instances keep everything in `instances/<id>/`.
pub fn core_own_dir(_: &Layout, _: &str) -> Option<std::path::PathBuf> {
    None
}

/// An installed client jar (its default skins), if there is one: the default instance's first,
/// else any other game's (the default may have been removed).
fn client_jar(layout: &Layout) -> Option<std::path::PathBuf> {
    use pgl_core::instance::{DEFAULT_INSTANCE, installed, list};
    let others = list(layout).unwrap_or_default();
    std::iter::once(DEFAULT_INSTANCE.to_string())
        .chain(others.into_iter().filter(|n| n != DEFAULT_INSTANCE))
        .find_map(|name| {
            let inst = installed(layout, &name).ok().flatten()?;
            let jar =
                pgl_core::safe_join(&layout.versions(), &inst.version.client.rel_path).ok()?;
            jar.is_file().then_some(jar)
        })
}

/// The real services of the shell screens on each instance's game folder (`dirs`; the samples
/// for the rest).
pub fn library_services(
    dirs: crate::library::instances::GameDirs,
    gaming_mode: bool,
) -> crate::library::Services {
    let layout = dirs.layout().clone();
    let jar_layout = layout.clone();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    crate::library::Services::real(
        dirs,
        std::sync::Arc::new(move || client_jar(&jar_layout)),
        crate::library::worlds::can_open_folders(gaming_mode),
        home.as_deref(),
    )
}

/// A backend for a launcher that could not start one: it takes nothing and runs nothing.
struct NoBackend;

impl Backend for NoBackend {
    fn send(&self, _: crate::backend::Cmd) {}

    fn game_running(&self) -> bool {
        false
    }

    fn shutdown(&self) {}
}

/// The backend a launch gets, the folder it works in, and what must be removed afterwards.
struct Started {
    backend: Arc<dyn Backend + Send + Sync>,
    events: async_channel::Receiver<BackendEvent>,
    /// The data folder the backend works in.
    layout: Layout,
    /// A demo's throw-away data folder.
    scratch: Option<PathBuf>,
}

fn start_backend(
    launch: Launch,
    layout: &Layout,
    host: &HostInfo,
    pad_paused: &Arc<AtomicBool>,
    custom: Option<StartBackend>,
) -> anyhow::Result<Started> {
    match crate::needs_lock(crate::Mode::App(launch)) {
        // A demo never touches the real data folder: it gets one of its own, removed on exit.
        NeedsLock::No => {
            let scratch = tempfile::Builder::new()
                .prefix("playergency-launcher-demo-")
                .tempdir()?
                .keep();
            let layout = Layout::new(&scratch);
            let (backend, events) = match launch.scenario {
                None => DemoBackend::start(layout.clone(), host.clone(), pad_paused.clone()),
                Some(scenario) => start_scenario(scenario, &layout, host, pad_paused),
            };
            Ok(Started {
                backend: Arc::new(backend),
                events,
                layout,
                scratch: Some(scratch),
            })
        }
        // The backend's thread takes the data folder's lock and holds it until it has shut
        // down; if another launcher has it, its first event says so and the shell shows only
        // the "already running" screen.
        NeedsLock::Yes if custom.is_some() => {
            let start = custom.ok_or_else(|| anyhow::anyhow!("no backend"))?;
            let (backend, events) = start(layout, host, pad_paused)?;
            Ok(Started {
                backend,
                events,
                layout: layout.clone(),
                scratch: None,
            })
        }
        NeedsLock::Yes => {
            let (ep, opts) = service_endpoints();
            let ctx = Ctx::new(layout.clone(), ep, opts)?;
            let (backend, events) = CoreBackend::start(ctx, host.clone(), pad_paused.clone());
            Ok(Started {
                backend: Arc::new(backend),
                events,
                layout: layout.clone(),
                scratch: None,
            })
        }
    }
}

/// The real sign-in services.
fn service_endpoints() -> (Endpoints, ClientOpts) {
    (Endpoints::default(), ClientOpts::default())
}

/// A scenario demo (the test rig). With `PGL_RIG_SCENARIO_FILE` set, SIGUSR1 makes it read
/// that file and start over with the scenario named there.
fn start_scenario(
    scenario: Scenario,
    layout: &Layout,
    host: &HostInfo,
    pad_paused: &Arc<AtomicBool>,
) -> (DemoBackend, async_channel::Receiver<BackendEvent>) {
    let file = std::env::var_os(signals::SCENARIO_FILE_ENV).map(PathBuf::from);
    let watch = file.is_some();
    let started = DemoBackend::start_scenario(
        layout.clone(),
        host.clone(),
        pad_paused.clone(),
        scenario,
        file,
    );
    if watch {
        let switch = started.0.switcher();
        if let Err(e) = signals::watch_user1(move || switch.reread()) {
            eprintln!("SIGUSR1 handler: {e}");
        }
    }
    started
}

/// Opens the launcher. `layout` is the real data folder (the settings are read from it, also
/// in a demo, which writes nothing there).
pub fn run(cx: &mut App, launch: Launch, layout: Layout) {
    run_with(cx, launch, layout, None);
}

/// [`run`] for a binary that embeds the shell with a [`Variant`].
pub fn run_with(cx: &mut App, launch: Launch, layout: Layout, variant: Option<Variant>) {
    if let Err(e) = open(cx, launch, &layout, variant) {
        eprintln!("{e:#}");
        cx.quit();
    }
}

fn open(
    cx: &mut App,
    launch: Launch,
    layout: &Layout,
    variant: Option<Variant>,
) -> anyhow::Result<()> {
    type GameDir = fn(&Layout, &str) -> std::path::PathBuf;
    type OwnDir = fn(&Layout, &str) -> Option<std::path::PathBuf>;
    let (banner, custom, game_dir, own_dir, lacks) = match variant {
        Some(v) => (
            Some(v.banner),
            Some(v.start),
            v.game_dir,
            v.own_dir,
            v.lacks,
        ),
        None => (
            None,
            None,
            core_game_dir as GameDir,
            core_own_dir as OwnDir,
            crate::backend::Lacks::NOTHING,
        ),
    };
    // The variant's backend fixes the player; a demo under its banner keeps the demo's accounts.
    let fixed_player = custom.is_some() && !launch.demo;
    let font = theme::load_and_check(cx);
    // Windows: the AppUserModelID the installer's shortcuts carry, so the running launcher groups with its pinned
    // shortcut on the taskbar.
    #[cfg(windows)]
    cx.set_app_identity(crate::setup::plan::APP_USER_MODEL_ID, crate::APP_TITLE);
    shell::bind_keys(cx);
    let env = |k: &str| std::env::var(k).ok();
    let mut settings = AppSettings::load(layout).with_env_lang(env);
    // A demo or a scenario (the rig's, its folder thrown away) never gets the first start's setup.
    if launch.demo || launch.scenario.is_some() {
        settings.first_start = None;
    }
    let settings = settings.with_system_guess(env, &crate::settings::os_langs());
    let host = HostInfo::detect();

    let flag = || Arc::new(AtomicBool::new(false));
    let (pad_paused, raw_pad, pad_stop, osk_pad) = (flag(), flag(), flag(), flag());
    // Whether the launcher's window is the active one (the shell keeps it, for the `game input:` log lines).
    let window_active = Arc::new(AtomicBool::new(true));
    let (pad_tx, pads) = async_channel::unbounded();
    // The test rig's navigation pipe (only with PGL_RIG_STATE and PGL_RIG_NAV set): pad input
    // without a pad, for its CI run.
    if let Some(Err(e)) = crate::rig_probe::spawn_nav(pad_tx.clone()) {
        eprintln!("{}: {e}", crate::rig_probe::NAV_ENV);
    }
    // Each keyboard and mouse by its device while the split setup has several keyboards (splitall step 2).
    #[cfg(target_os = "linux")]
    if let Err(e) = crate::input::kbm::spawn(pad_tx.clone()) {
        eprintln!("keyboards thread: {e}");
    }
    if let Err(e) = pad::spawn(
        pad_tx,
        pad_paused.clone(),
        pad_stop.clone(),
        raw_pad.clone(),
        osk_pad.clone(),
    ) {
        // The keyboard and the mouse still work.
        eprintln!("gilrs thread: {e}");
    }

    // Without a backend the window still opens: it says that the launcher could not start,
    // in the user's language, and offers to close. The reason goes to the terminal.
    let started = match start_backend(launch, layout, &host, &pad_paused, custom) {
        Ok(started) => Some(started),
        Err(e) => {
            eprintln!("backend: {e:#}");
            None
        }
    };
    let working = started.is_some();
    let started = started.unwrap_or_else(|| {
        let (_, events) = async_channel::bounded(1);
        Started {
            backend: Arc::new(NoBackend),
            events,
            layout: layout.clone(),
            scratch: None,
        }
    });
    let shutdown: Shutdown = {
        let (backend, scratch) = (started.backend.clone(), started.scratch.clone());
        Arc::new(move || {
            pad_stop.store(true, Ordering::SeqCst);
            backend.shutdown();
            if let Some(scratch) = &scratch {
                let _ = std::fs::remove_dir_all(scratch);
            }
        })
    };
    // Steam's "Exit game", a session ending, Ctrl+C: the game is closed before we go. Once the
    // backend is down the UI thread is asked to quit and `main` returns. The process is not
    // ended from the signal thread: `exit` there ran the graphics driver's exit handlers
    // under a frame being drawn and crashed (seen on NVIDIA). Only a UI thread that does not
    // answer in time is left behind that way.
    let (quit_tx, quit_rx) = async_channel::bounded::<()>(1);
    let exit = move |code: i32| {
        let _ = quit_tx.send_blocking(());
        std::thread::sleep(QUIT_GRACE);
        std::process::exit(code);
    };
    // The signal's way out goes past the UI first: what Zaawansowane holds is saved (the
    // window's own close does that in the reducer).
    let (ask_tx, ask_rx) = async_channel::bounded::<std::sync::mpsc::SyncSender<()>>(1);
    let on_signal: Shutdown = {
        let shutdown = shutdown.clone();
        Arc::new(move || {
            let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
            if ask_tx.try_send(done_tx).is_ok() {
                let _ = done_rx.recv_timeout(SAVE_GRACE);
            }
            shutdown();
        })
    };
    if let Err(e) = signals::watch(on_signal, exit) {
        eprintln!("signal handlers: {e}");
    }
    cx.spawn(async move |cx| {
        if quit_rx.recv().await.is_ok() {
            cx.update(|cx| cx.quit());
        }
    })
    .detach();

    let display = cx.primary_display().map(|d| d.bounds().size);
    let forced = env(WINDOW_ENV).as_deref().and_then(parse_window);
    let (first, min) = desktop_window(display);
    let bounds = Bounds::centered(None, forced.unwrap_or(first), cx);
    let full_screen = host.gaming_mode && forced.is_none();
    let window_bounds = if full_screen {
        WindowBounds::Fullscreen(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    // A minimum is for a desktop window only: full screen takes the screen as it is.
    let min = (!full_screen && forced.is_none()).then_some(min);

    let mut state = if working {
        AppState::new(&settings)
    } else {
        AppState::broken(&settings)
    };
    state.demo = launch.demo;
    state.banner = banner;
    state.fixed_player = fixed_player;
    // A demo under the banner keeps the demo's backend, which serves everything.
    if !launch.demo {
        state.lacks = lacks;
    }
    state.gaming_mode = host.gaming_mode;
    // The Flatpak in Gaming Mode (also after its „Uruchom ponownie”): gamescope learns our window's game from it.
    #[cfg(target_os = "linux")]
    if host.gaming_mode {
        let log_layout = layout.clone();
        crate::flatpak_portal::tag_window_for_gamescope(move |line: &str| {
            crate::diag::launcher_log_line(&log_layout, line);
        });
    }
    state.machine = host.clone();
    // Steam started us (our shortcut): its pictures are refreshed. Otherwise this is a start
    // from the desktop, whose first one offers to add the launcher to Steam.
    // Windows: the same, but the offer only where Steam is installed (the registry's folder or Steam's
    // default one has `userdata`): a Windows PC without Steam is common, a Linux handheld without it is not.
    state.steam_start = if pgl_core::steam::install::launched_by_steam(env) {
        SteamStart::BySteam
    } else if cfg!(windows) && !windows_has_steam() {
        SteamStart::Unknown
    } else {
        SteamStart::Desktop
    };
    // install.sh (or SteamOS's "Add to Steam", an earlier add) put the launcher into Steam already: no Steam step and
    // no offer. Read only, and only while the offer is still open; never in a demo or a scenario.
    if !launch.demo
        && launch.scenario.is_none()
        && state.offers_steam()
        && crate::backend::steam_entry_exists(layout)
    {
        state.steam_entry_found();
        crate::diag::launcher_log_line(layout, "steam: our entry is there already, no Steam offer");
    }
    // The account the offer and the Steam screen name (several accounts here; read only, never logged).
    if !launch.demo && launch.scenario.is_none() && state.steam_start == SteamStart::Desktop {
        state.steam_target = crate::backend::steam_target_name(layout).map(SteamTargetName);
    }
    // VR can run here (SteamVR's OpenVR runtime, as the Library's VR pack needs): looked for only for a first start,
    // whose VR step shows only with it.
    state.vr_possible = state.setup().is_some() && pgl_core::vr::detect().is_some();
    // The first start's setup shows the steps this start has (Steam's where its offer would be made, VR's where VR
    // can run).
    state.settle_first_start();
    // How it was started, for a check from outside (the Windows Big Picture run, W6): one word, no path.
    crate::diag::launcher_log_line(layout, &format!("start: {:?}", state.steam_start));
    // Steam's two SDL variables (which pads Steam Input translates, whether its virtual pads may be read), as they
    // reached the launcher: the pad reader's input depends on them (W7). Vendor/product ids only.
    let steam_sdl = |name: &str| env(name).unwrap_or_else(|| "-".into());
    crate::diag::launcher_log_line(
        layout,
        &format!(
            "steam input: ignore {}, virtual pads {}",
            steam_sdl("SDL_GAMECONTROLLER_IGNORE_DEVICES"),
            steam_sdl("SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD")
        ),
    );
    // A desktop start beside a running Steam: Steam Input may hold the pads (Home's one-line hint). Not on Windows:
    // the launcher's SDL reads the physical pads there and drops Steam's virtual ones unless Steam started it
    // (`padbridge::sdl`, SDL's own rule), so the hint's "start it through Steam" would be wrong (from SDL's source;
    // not yet measured beside a signed-in Steam).
    if state.steam_start == SteamStart::Desktop
        && !host.gaming_mode
        && !launch.demo
        && !cfg!(windows)
    {
        use pgl_core::steam::install as si;
        let proc = std::path::Path::new("/proc");
        // The Flatpak sees no host process: Steam's command pipe tells (as the Steam flow's own check).
        state.steam_desktop_running = if pgl_core::host::in_flatpak() {
            (std::env::var_os("HOME").map(std::path::PathBuf::from))
                .and_then(|h| si::steam_pipe_read(&h))
                .unwrap_or(false)
        } else {
            si::current_uid(proc).is_some_and(|uid| si::steam_running(proc, uid))
        };
    }
    let scenario_run = launch.scenario.is_some();
    if let Some(scenario) = launch.scenario {
        // Nothing on a scenario's screens moves: the countdown and the toasts stand still.
        // (After the real start is known: a Steam scenario plays another in its place.)
        state.begin_scenario(&scenario, frozen_clock());
    }
    if launch.diagnostics && working {
        state.open(Screen::Diagnostics);
    }
    // A demo keeps the samples (its folder is thrown away); a launcher that could not start has no
    // game folder to show.
    let library = if launch.demo {
        // A demo's skins come from a made-up jar in its throw-away folder.
        (started.scratch.as_deref()).map(crate::library::Services::demo)
    } else {
        working.then(|| {
            let dirs =
                crate::library::instances::GameDirs::new(started.layout.clone(), game_dir, own_dir);
            library_services(dirs, host.gaming_mode)
        })
    };
    // The launcher's own updates: only the real launcher (a demo, the dev build's variant and a launcher that
    // could not start get no worker; an unmanaged copy gets one that only says so).
    let (updates, update_events) = if !launch.demo && banner.is_none() && working {
        let (handle, events) = crate::update::spawn(layout, &settings);
        (Some(handle), Some(events))
    } else {
        (None, None)
    };
    // Discord Rich Presence: where the updates worker is (never a demo, the dev build's variant, a broken start) and
    // never under a scenario (the rig's shots); off in the settings it never connects (`crate::discord`).
    // A rig run (the state probe on: the Windows desktop checks, the Deck, the TV PC start the real launcher) never
    // reaches the machine's Discord unless it names a fake one.
    let rig_run =
        env(crate::rig_probe::STATE_ENV).is_some() && env(pgl_core::discord::IPC_ENV).is_none();
    let discord =
        (!launch.demo && banner.is_none() && working && !scenario_run && !rig_run).then(|| {
            let log_layout = layout.clone();
            crate::discord::spawn(
                pgl_core::discord::candidates(|k| std::env::var(k).ok()),
                pgl_core::discord::app_id(layout),
                move |line| crate::diag::launcher_log_line(&log_layout, line),
            )
        });
    let init = ShellInit {
        host,
        layout: started.layout,
        display: crate::backend_name(env),
        compositor: cx.compositor_name(),
        font,
        pad_paused,
        window_active,
        raw_pad,
        osk_pad,
        shutdown,
        library,
        updates,
        discord,
    };
    let backend: Rc<dyn Backend> = Rc::new(started.backend);
    let events = started.events;
    cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: min,
            titlebar: Some(TitlebarOptions {
                title: Some(crate::APP_TITLE.into()),
                ..Default::default()
            }),
            app_id: Some(crate::APP_ID.into()),
            ..Default::default()
        },
        |window, cx| {
            let shell = cx.new(|cx| {
                let mut shell = Shell::new(state, backend, init, window, cx);
                shell.drain_backend(events, window, cx);
                shell.drain_pads(pads, window, cx);
                shell.drain_terminations(ask_rx, window, cx);
                if let Some(events) = update_events {
                    shell.drain_updates(events, window, cx);
                }
                shell
            });
            // Closing the window is a request: refused while a game runs, otherwise the
            // backend is shut down first and the app quits by itself.
            let asked = shell.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                let _ = asked.update(cx, |shell, cx| shell.close_requested(window, cx));
                false
            });
            shell
        },
    )?;
    cx.activate(true);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_size_from_the_environment() {
        assert_eq!(parse_window("614x384"), Some(size(px(614.), px(384.))));
        assert_eq!(parse_window(" 960x540 "), Some(size(px(960.), px(540.))));
        assert_eq!(parse_window("614.4x384"), Some(size(px(614.4), px(384.))));
        for bad in ["", "614", "614x", "x384", "0x0", "50x50", "axb", "infx384"] {
            assert_eq!(parse_window(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn desktop_window_fits_the_display_and_holds_the_grid() {
        // A 1080p display at scale 1: the default size, and the grid's own minimum.
        let (first, min) = desktop_window(Some(size(px(1920.), px(1080.))));
        assert_eq!(first, size(px(1280.), px(720.)));
        assert_eq!(min, theme::min_window(1.0));
        assert_eq!(min, size(px(1120.), px(630.)));

        // A laptop at scale 2 reports 960×540: the window fills it, and the minimum is the
        // logical floor, which a scaled display can always hold.
        let (first, min) = desktop_window(Some(size(px(960.), px(540.))));
        assert_eq!(first, size(px(960.), px(540.)));
        assert_eq!(min, theme::min_window(2.0));

        // No display known (headless): the defaults.
        let (first, min) = desktop_window(None);
        assert_eq!(first, size(px(1280.), px(720.)));
        assert_eq!(min, theme::min_window(1.0));
    }

    /// Whatever the display, neither the first size nor the minimum is larger than it, and
    /// the first size is never under the minimum.
    #[test]
    fn the_minimum_never_exceeds_the_display() {
        for (w, h) in [
            (614.4, 384.0), // the Deck's panel as gamescope reports it
            (640.0, 360.0),
            (800.0, 480.0),
            (1024.0, 600.0), // narrower than the grid at scale 1, shorter than its floor
            (1280.0, 600.0), // wide enough, too short for the grid's 630
            (1366.0, 768.0),
            (3840.0, 2160.0),
        ] {
            let display = size(px(w), px(h));
            let (first, min) = desktop_window(Some(display));
            for (what, s) in [("first", first), ("minimum", min)] {
                assert!(
                    s.width <= display.width && s.height <= display.height,
                    "{what} {s:?} on {display:?}"
                );
            }
            assert!(min.width <= first.width && min.height <= first.height);
        }
    }
}

/// Whether the launcher's window opens through X11 (Xwayland) though a Wayland desktop is there (stage 4b matrix finding 4): started by Steam (our shortcut) outside its gaming mode, on a desktop that has both a
/// Wayland display and Xwayland. Steam cannot see a native Wayland window focused, so it keeps its desktop layout and
/// its virtual pads reach nothing; as an X11 window the same start gets them (Bazzite Plasma Wayland).
/// `PGL_WAYLAND=1` keeps the Wayland window.
pub fn window_through_x11(env: impl Fn(&str) -> Option<String>) -> bool {
    let set = |k: &str| env(k).is_some_and(|v| !v.is_empty());
    let gaming = pgl_core::host::HostInfo::from_sources(&env, |_| None, |_| None).gaming_mode;
    pgl_core::steam::install::launched_by_steam(&env)
        && !gaming
        && set("WAYLAND_DISPLAY")
        && set("DISPLAY")
        && env("PGL_WAYLAND").as_deref() != Some("1")
}

#[cfg(test)]
mod window_backend_tests {
    use super::window_through_x11;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn only_a_steam_start_on_a_wayland_desktop_with_xwayland_goes_through_x11() {
        let desk = [
            ("SteamGameId", "2999999999"),
            ("WAYLAND_DISPLAY", "wayland-0"),
            ("DISPLAY", ":0"),
        ];
        assert!(window_through_x11(env(&desk)));
        // From the app menu (not Steam), or with no Xwayland, or plain X11: as before.
        assert!(!window_through_x11(env(&desk[1..])));
        assert!(!window_through_x11(env(&desk[..2])));
        assert!(!window_through_x11(env(&[desk[0], desk[2]])));
        // Steam's gaming mode (gamescope) and the escape hatch.
        let mut gaming = desk.to_vec();
        gaming.push(("XDG_CURRENT_DESKTOP", "gamescope"));
        assert!(!window_through_x11(env(&gaming)));
        let mut wayland = desk.to_vec();
        wayland.push(("PGL_WAYLAND", "1"));
        assert!(!window_through_x11(env(&wayland)));
    }
}

/// Whether a Steam install with accounts is on this Windows PC: the "Dodaj do Steam" offer at the first
/// start is made only then.
fn windows_has_steam() -> bool {
    #[cfg(windows)]
    {
        use pgl_core::steam::install::{InstallKind, find_installs_in, registry_roots};
        !find_installs_in(
            registry_roots()
                .into_iter()
                .map(|r| (r, InstallKind::Native)),
        )
        .is_empty()
    }
    #[cfg(not(windows))]
    {
        false
    }
}
