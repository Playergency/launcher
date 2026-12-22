//! Building the game's command line and running it with a redacted log.

use crate::layout::safe_segment;
use crate::os::libc;
use crate::os::rustix;
use crate::{
    Ctx,
    auth::{AuthError, Session},
    download::Progress,
    error::{Error, Result},
    fsutil::blocking,
    host::HostInfo,
    instance,
    instance::{GameModePref, Installed, InstanceConfig, Verify},
    layout::{Layout, safe_join},
    mojang::args::expand,
    secret::Secret,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug)]
pub enum Arg {
    Plain(String),
    Secret(Secret),
}

#[derive(Debug)]
pub struct LaunchPlan {
    pub program: PathBuf,
    pub args: Vec<Arg>,
    pub cwd: PathBuf,
    pub warnings: Vec<LaunchWarning>,
    /// Set in the game's environment (after [`STRIPPED_ENV`] is removed); every value is redacted from its output.
    /// Today only the join channel's ticket (`legacyjoin::Ticket::attach`).
    pub env: Vec<(String, Secret)>,
    /// Further values redacted from the game's output (the secret arguments and `env` values always are).
    pub redact: Vec<Secret>,
    /// The game's own variables („Zmienne środowiskowe”, `InstanceConfig::env`, checked by `crate::launchopts`): set
    /// before `env`, so a launcher variable always wins; plain values, not redacted (a `MANGOHUD=1` would blank every
    /// „1” of the log).
    pub user_env: Vec<(String, String)>,
}

/// Something the plan left out of what the instance asked for; the game still starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchWarning {
    /// gamescope is on, but the session already runs inside gamescope (gaming mode).
    NestedGamescopeSkipped,
    /// gamescope is on, but it is not installed.
    GamescopeMissing,
    /// A JVM argument or a variable of the game's own that `crate::launchopts` refuses was left out (written by hand
    /// or by the CLI: the UI refuses it when typed).
    OptionLeftOut,
    /// The game's „Polecenie startowe” names a program that is not on the `PATH`: the game starts without it.
    WrapperMissing,
}

impl std::fmt::Display for LaunchWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LaunchWarning::NestedGamescopeSkipped => "nested gamescope skipped in gaming mode",
            LaunchWarning::GamescopeMissing => "gamescope requested but not installed",
            LaunchWarning::OptionLeftOut => "a refused launch option was left out",
            LaunchWarning::WrapperMissing => "the wrapper command is not on the PATH",
        })
    }
}

/// `logs/{instance}-{YYYYmmdd-HHMMSS}.log`, the time in UTC. The instance name becomes part
/// of a file name, so one that is not a single plain name (`safe_segment`) is an error.
pub fn log_path(layout: &Layout, instance: &str, now: SystemTime) -> Result<PathBuf> {
    let instance = safe_segment(instance)?;
    Ok(layout
        .logs()
        .join(format!("{instance}-{}.log", timestamp(now))))
}

/// `YYYYmmdd-HHMMSS` in UTC.
pub(crate) fn timestamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

/// A session must stay valid at least this long after the plan is built.
pub const SESSION_MARGIN: Duration = Duration::from_secs(60);

/// How the launcher names itself to the game.
const LAUNCHER_NAME: &str = "playergency-launcher";

/// Java's class path separator on this host (`;` on Windows).
pub const CLASSPATH_SEPARATOR: &str = if cfg!(windows) { ";" } else { ":" };

/// `<instance>/.minecraft` (the game's folder and working directory) and `<instance>/natives`.
fn game_dirs(layout: &Layout, name: &str) -> Result<(PathBuf, PathBuf)> {
    let dir = layout.instance(name)?;
    Ok((dir.join(".minecraft"), dir.join("natives")))
}

/// The natives folder of a split player whose game folder is `game_dir` (not the instance's `.minecraft`):
/// `<instance>/natives/players/<game folder's name>`. The split start creates it.
pub fn split_natives(instance_natives: &Path, game_dir: &Path) -> PathBuf {
    let name = game_dir.file_name().unwrap_or_default();
    instance_natives.join("players").join(name)
}

/// Builds the command line without touching the disk ([`prepare`] creates the folders it
/// names). Nothing read back from `.installed.json` is
/// trusted: every file path is joined with `safe_join`, and the Fabric version id never
/// becomes a path.
///
/// A session that has expired, or expires within [`SESSION_MARGIN`], is refused with
/// [`AuthError::SessionExpired`]: sign in again first.
pub fn plan(
    layout: &Layout,
    inst: &Installed,
    cfg: &InstanceConfig,
    s: &Session,
    host: &HostInfo,
) -> Result<LaunchPlan> {
    plan_in(layout, inst, cfg, s, host, &PlanOpts::default())
}

/// What a split-screen player's plan changes ([`plan_in`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanOpts {
    /// The game folder (and working folder) instead of `<instance>/.minecraft`: a non-primary split player's
    /// `<instance>/players/<uuid>` (`split::game_dir`).
    pub game_dir: Option<PathBuf>,
    /// The heap instead of the instance's (design §7's split table).
    pub heap_mb: Option<u32>,
    /// No gamescope or gamemoderun around java: the split chain has its own gamescope per player.
    pub bare: bool,
    /// The game's pack asks for at least this heap where the player set none ([`HostInfo::heap_for`]).
    pub heap_floor_mb: Option<u32>,
    /// Where the JVM writes its crash file (`-XX:ErrorFile`, [`crate::crashfile`]): a launcher-owned 0700 folder
    /// the caller made, not the game folder (the file holds java's command line, the token with it).
    pub crash_dir: Option<PathBuf>,
    /// The device's „MangoHud” (Zaawansowane, `launcher.toml`): java runs under `mangohud --dlsym` when the program is
    /// there ([`HostInfo::mangohud`]), inside the nested gamescope too. Never in Steam's gaming mode (Steam's own
    /// performance overlay is MangoHud already) and never in split (`bare`).
    pub mangohud: bool,
    /// A Java the player chose for this game (`InstanceConfig::java_path`, checked by the caller with
    /// [`crate::java::probe`] against the game's major version) instead of the launcher's runtime.
    pub java: Option<PathBuf>,
    /// The instance's own gamescope options are left out as if they were off, with no warning: the launcher's
    /// starts set this (its settings no longer offer them; a file that still says `enabled = true` is not changed).
    pub no_gamescope: bool,
    /// „Rozdzielczość gry” of a single-play game in Steam's gaming mode: the height it is drawn at
    /// ([`crate::gameres`]), `None` the screen's own size. Not split's: there sway's output has the size.
    pub game_height: Option<u32>,
}

/// The screen's size in Steam's gaming mode (width in the high half, height in the low; 0: not known), kept by the
/// app from its full-screen window, in device pixels.
static GAMING_SCREEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Tells the plans the gaming-mode screen's size (the app, whenever its full-screen window is drawn).
pub fn set_gaming_screen(w: u32, h: u32) {
    let v = (u64::from(w) << 32) | u64::from(h);
    GAMING_SCREEN.store(v, std::sync::atomic::Ordering::Relaxed);
}

fn gaming_screen() -> Option<(u32, u32)> {
    let v = GAMING_SCREEN.load(std::sync::atomic::Ordering::Relaxed);
    (v != 0).then_some(((v >> 32) as u32, (v & 0xffff_ffff) as u32))
}

/// `--width/--height` of the screen (or of the smaller size chosen for the game, [`crate::gameres`]) for a single-play
/// game in gaming mode. Without them Minecraft opens at its
/// default 854×480 and gamescope stretches that window to the screen – 2.25× on a 1080p TV: blocky, shimmering edges
/// and flickering water under shaders (TV PC: `xwininfo` showed the game at 854×480 on the 1920×1080
/// screen). Only for named arguments (`--gameDir`, 1.6 and newer: the oldest take positional ones, as
/// `split::window_args`), never when the arguments already give a size.
pub fn gaming_window_args(screen: Option<(u32, u32)>, game_args: &[String]) -> Vec<String> {
    match screen {
        Some((w, h))
            if w > 0
                && h > 0
                && game_args.iter().any(|a| a == "--gameDir")
                && !game_args.iter().any(|a| a == "--width" || a == "--height") =>
        {
            vec![
                "--width".into(),
                w.to_string(),
                "--height".into(),
                h.to_string(),
            ]
        }
        _ => Vec::new(),
    }
}

/// Whether a gaming-mode game starts with its own full screen off: exactly when [`gaming_window_args`] gives its window a
/// size. Without one (an old game, a screen not known) the player's option stays: the window would be 854×480.
fn opens_as_window(screen: Option<(u32, u32)>, game_args: &[String]) -> bool {
    !gaming_window_args(screen, game_args).is_empty()
}

/// What a pre-1.6 game gets as its session string: no token. Mojang's pre-1.6 clients read the session id in exactly three places
/// (javap of 1.2.5 with Feather names, b1.7.3 and a1.0.4): `MinecraftApplet.init` prints it (`Setting user:`), the
/// license-check thread sends it to `login.minecraft.net/session`, and the multiplayer handshake sends it over plain
/// HTTP to `joinserver.jsp` – nothing compares it with a value. So single player and LAN are unchanged; a game with our
/// join mod joins online-mode servers through the launcher's channel (`legacyjoin`), which holds the token;
/// one without it is refused by such a server. Non-empty, because the applet falls back to the user `Player` when the
/// `sessionid` parameter is missing.
pub const TOKEN_FREE_SESSION: &str = "-";

/// A game from before 1.6: Mojang's `pre-1.6` asset index (every Alpha, Beta and release up to 1.5.2; 1.6.x has
/// `legacy`), or an install that put its assets in the game folder's `resources/` (the same versions, by the index's
/// own flag). Either sign is enough, so an install marker without `resources` (older launchers) still counts.
pub fn pre_1_6(v: &crate::mojang::resolve::ResolvedVersion) -> bool {
    v.resources.is_some() || v.asset_index.id == "pre-1.6"
}

/// A game that gets [`TOKEN_FREE_SESSION`]: every [`pre_1_6`] game, and 1.6.1–1.6.4 (the
/// variant b extended): they read the session string as `--session ${auth_session}`, have no
/// `${auth_access_token}`, and Mojang's 1.6.4 jar still names the plain-HTTP `joinserver.jsp`. Told apart from 1.7.2
/// (also on the `legacy` index) by the arguments: 1.7.2 takes `--accessToken` and joins over HTTPS, so it keeps the
/// token. Online-mode servers refuse a 1.6.x game until a join module covers it; single player and LAN are unchanged.
pub fn token_free(v: &crate::mojang::resolve::ResolvedVersion) -> bool {
    let names = |var: &str| v.game_args.iter().any(|a| a.contains(var));
    pre_1_6(v)
        || (v.asset_index.id == "legacy"
            && names("${auth_session}")
            && !names("${auth_access_token}"))
}

/// [`plan`] with [`PlanOpts`].
pub fn plan_in(
    layout: &Layout,
    inst: &Installed,
    cfg: &InstanceConfig,
    s: &Session,
    host: &HostInfo,
    opts: &PlanOpts,
) -> Result<LaunchPlan> {
    if s.expires_within(SESSION_MARGIN) {
        return Err(AuthError::SessionExpired.into());
    }
    let v = &inst.version;
    let (mut game_dir, natives) = game_dirs(layout, &cfg.name)?;
    if let Some(d) = &opts.game_dir {
        game_dir = d.clone();
    }

    // The marker is editable: the java path is rebuilt under `runtimes/` (it receives the token). A Java the
    // player chose is used only as the caller passes it, checked.
    let java = match &opts.java {
        Some(j) => j.clone(),
        None => inst.java_path(layout)?,
    };
    let libs = layout.libraries();
    let mut cp = Vec::with_capacity(v.libraries.len() + 1);
    for lf in &v.libraries {
        cp.push(classpath_entry(&libs, &lf.rel_path)?);
    }
    // On the loader, one of our own games may need its client jar without a class the loader trips on
    // (crate::ornithe::loader_client).
    // An imported instance's jar mods: its own merged jar (crate::mmc) in place of Mojang's.
    let client = if let Some(j) = &v.game_jar {
        j.rel_path.clone()
    } else if inst.pad_loader().is_some() {
        crate::ornithe::loader_client(&layout.versions(), &v.client.rel_path, &inst.minecraft)?
    } else {
        v.client.rel_path.clone()
    };
    // NeoForge 1.20.2–1.21.x starts through BootstrapLauncher, which loads Minecraft from `libraries/` (the patched
    // jar the processors made) and would turn Mojang's client jar on the classpath into a second `minecraft` module:
    // its profile's `-DignoreList` names that jar as `${version_name}.jar`, the official launcher's file name, not the
    // store's (`<minecraft>/<minecraft>.jar`). So the jar stays off the classpath there (26.x's FML ignores it itself).
    // Forge's BootstrapLauncher (1.17–1.20.x) and its own bootstrap (1.20.2 on) likewise (crate::forge).
    if crate::neoforge::client_on_classpath(inst.neoforge.as_deref(), &v.main_class)
        && crate::forge::client_on_classpath(inst.forge.as_deref(), &v.main_class)
    {
        cp.push(classpath_entry(&layout.versions(), &client)?);
    }

    let token = s.access_token().expose();
    // A pre-1.6 or 1.6.x game never gets the token: see
    // [`TOKEN_FREE_SESSION`] and [`token_free`].
    let old = token_free(v);
    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("auth_player_name", s.name().to_string());
    vars.insert("version_name", v.id.clone());
    vars.insert("game_directory", path_str(&game_dir)?);
    vars.insert("assets_root", path_str(&layout.assets())?);
    vars.insert("assets_index_name", v.asset_index.id.clone());
    vars.insert("auth_uuid", s.uuid().to_string());
    // A pre-1.6 version's arguments never name it; should one do so (or an instance's own argument carry the
    // token), the plan is refused below rather than handing the token over.
    vars.insert("auth_access_token", token.to_string());
    vars.insert("auth_xuid", s.xuid().to_string());
    vars.insert("clientid", String::new());
    vars.insert("user_type", "msa".into());
    vars.insert("version_type", v.kind.clone());
    // An old version's natives are unpacked once into the store (`natives::unpack`); a new one's LWJGL loads its
    // own from the classpath and gets the instance's empty folder.
    // A split player in its own game folder (`players/<uuid>`) gets its own folder under it, `natives/players/<uuid>`:
    // two JVMs unpacking LWJGL's libraries into one folder at once crash the later one in dlopen (SIGBUS; TV PC, a fresh install's first split start).
    let natives = match (crate::natives::dir(layout, v)?, &opts.game_dir) {
        (Some(store), _) => store,
        (None, Some(d)) if *d != game_dirs(layout, &cfg.name)?.0 => split_natives(&natives, d),
        (None, _) => natives,
    };
    vars.insert("natives_directory", path_str(&natives)?);
    // The old format's extras: the session string, the assets folder as the version reads it, and no user
    // properties. Mojang's session string is `token:<token>:<uuid>`; a pre-1.6 or 1.6.x game gets the token-free
    // one ([`token_free`]); a later game reading `${auth_session}` (1.7.2) still gets Mojang's.
    vars.insert(
        "auth_session",
        if old {
            TOKEN_FREE_SESSION.to_string()
        } else {
            format!("token:{token}:{}", s.uuid())
        },
    );
    vars.insert("user_properties", "{}".into());
    if let Some(lc) = &v.log_config {
        vars.insert(
            "log_config_path",
            path_str(&safe_join(&layout.assets(), &lc.rel_path)?)?,
        );
    }
    vars.insert("launcher_name", LAUNCHER_NAME.into());
    vars.insert("launcher_version", crate::release_version().into());
    vars.insert("classpath", cp.join(CLASSPATH_SEPARATOR));
    vars.insert("classpath_separator", CLASSPATH_SEPARATOR.into());
    vars.insert("library_directory", path_str(&libs)?);
    let game_assets = match v.game_assets.as_str() {
        "" => vars["assets_root"].clone(),
        t => expand(&[t.to_string()], &vars)?.remove(0),
    };
    vars.insert("game_assets", game_assets);
    // Feature-gated arguments (demo, custom resolution, quick play) are already filtered
    // out by the resolver: every feature is off.

    let heap = opts
        .heap_mb
        .or(cfg.java_heap_mb)
        .unwrap_or_else(|| host.heap_for(opts.heap_floor_mb));
    let mut jvm = vec![format!("-Xmx{heap}M"), format!("-Xms{}M", heap.min(2048))];
    if let Some(dir) = &opts.crash_dir {
        jvm.push(crate::crashfile::error_file_arg(dir));
    }
    jvm.extend(v.default_user_jvm.iter().cloned());
    if let Some(xss) = thread_stack(&cfg.minecraft) {
        jvm.push(xss.into());
    }
    if let Some(prop) = pad_off_prop(layout, cfg) {
        jvm.push(prop);
    }
    // The player's own, never expanded; one `launchopts` refuses is left out with a warning (below).
    let mut left_out = false;
    for a in &cfg.extra_jvm_args {
        match crate::launchopts::check_jvm_arg(a) {
            Ok(()) => jvm.push(a.clone()),
            Err(_) => left_out = true,
        }
    }
    if v.resources.is_some() {
        // Before 1.6 the game finds its folder from the home folder (`~/.minecraft`): the instance's own.
        jvm.push(format!(
            "-Duser.home={}",
            path_str(game_dir.parent().unwrap_or(&game_dir))?
        ));
    }
    jvm.extend(expand(&v.jvm_args, &vars)?);
    jvm.push(v.main_class.clone());
    let game_args = expand(&v.game_args, &vars)?;
    // A split player's size is its tile's (`split::window_args`, added by the split start): only single play here.
    if host.gaming_mode && !opts.bare {
        let window = gaming_screen().map(|s| crate::gameres::size_or_screen(opts.game_height, s));
        jvm.extend(gaming_window_args(window, &game_args));
    }
    jvm.extend(game_args);

    let mut warnings = Vec::new();
    // The game's own variables and wrapper are single play's: a split player's chain is the launcher's own.
    let user_env: Vec<(String, String)> = (cfg.env.iter())
        .filter(|_| !opts.bare)
        .filter(|(k, v)| {
            let ok = crate::launchopts::check_env(k, v).is_ok();
            left_out |= !ok;
            ok
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if left_out {
        warnings.push(LaunchWarning::OptionLeftOut);
    }
    let mut wrappers: Vec<Arg> = Vec::new();
    if cfg.gamescope.enabled && !opts.bare && !opts.no_gamescope {
        if host.gaming_mode {
            warnings.push(LaunchWarning::NestedGamescopeSkipped);
        } else if let Some(gs) = &host.gamescope {
            let g = &cfg.gamescope;
            wrappers.push(Arg::Plain(path_str(gs)?));
            for a in ["-W", &g.width.to_string(), "-H", &g.height.to_string()] {
                wrappers.push(Arg::Plain(a.to_string()));
            }
            // No `-r` by default: gamescope follows the display's refresh (never a fixed 60).
            if g.refresh > 0 {
                wrappers.push(Arg::Plain("-r".into()));
                wrappers.push(Arg::Plain(g.refresh.to_string()));
            }
            if let Some(up) = &g.upscale {
                wrappers.push(Arg::Plain("-F".into()));
                wrappers.push(Arg::Plain(up.clone()));
            }
            wrappers.push(Arg::Plain("--".into()));
        } else {
            warnings.push(LaunchWarning::GamescopeMissing);
        }
    }
    if cfg.gamemode == GameModePref::Auto
        && !opts.bare
        && let Some(gm) = &host.gamemoderun
    {
        wrappers.push(Arg::Plain(path_str(gm)?));
    }
    // `--dlsym`: Minecraft's GL is loaded through dlopen (LWJGL), which MangoHud hooks only this way.
    if opts.mangohud
        && !opts.bare
        && !host.gaming_mode
        && let Some(mh) = &host.mangohud
    {
        wrappers.push(Arg::Plain(path_str(mh)?));
        wrappers.push(Arg::Plain("--dlsym".into()));
    }
    // „Polecenie startowe”: innermost, right before java; not in split (its chain is its own).
    if !opts.bare && !cfg.wrapper.is_empty() {
        let path = std::env::var_os("PATH");
        match crate::launchopts::resolve_wrapper(&cfg.wrapper, path.as_deref()) {
            Ok(Some((program, rest))) => {
                wrappers.push(Arg::Plain(path_str(&program)?));
                wrappers.extend(rest.into_iter().map(Arg::Plain));
            }
            Ok(None) => {}
            Err(crate::launchopts::Why::WrapperNotFound) => {
                warnings.push(LaunchWarning::WrapperMissing)
            }
            Err(_) => warnings.push(LaunchWarning::OptionLeftOut),
        }
    }
    wrappers.push(Arg::Plain(path_str(&java)?));

    let mut args: Vec<Arg> = wrappers;
    for a in jvm {
        let hides = !token.is_empty() && a.contains(token);
        if old && hides {
            // Only a template we do not know (`${auth_access_token}` in a pre-1.6 version) or an instance's own
            // extra argument with the token in it could do this: refuse rather than hand a pre-1.6 game the token.
            return Err(Error::BadData(
                "a pre-1.6 or 1.6.x game's command line would carry the access token".into(),
            ));
        }
        args.push(if hides {
            Arg::Secret(Secret::new(a))
        } else {
            Arg::Plain(a)
        });
    }
    // The program is the outermost wrapper; the rest are its arguments.
    let Arg::Plain(program) = args.remove(0) else {
        unreachable!("the first element is a wrapper path")
    };
    Ok(LaunchPlan {
        program: PathBuf::from(program),
        args,
        cwd: game_dir,
        warnings,
        env: Vec::new(),
        redact: Vec::new(),
        user_env,
    })
}

/// Everything between a verified session and a ready command line: installs the instance if
/// it has no valid install for its current config, or when a size check
/// ([`instance::verify`] with [`Verify::Size`]) finds a file missing or the wrong size (the
/// install re-downloads only what is broken; a marker `verify` refuses as bad data or an unsafe
/// path counts as broken too); creates `<instance>/.minecraft` and
/// `<instance>/natives` (empty: modern LWJGL extracts its own natives); then builds the plan.
/// The session is checked before the (possibly long) install and again by [`plan`].
pub async fn prepare(
    ctx: &Ctx,
    name: &str,
    session: &Session,
    host: &HostInfo,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<LaunchPlan> {
    prepare_with(ctx, name, session, host, &PlanOpts::default(), on_progress).await
}

/// [`prepare`] with [`PlanOpts`] for the plan (the launcher passes its pack's heap floor).
pub async fn prepare_with(
    ctx: &Ctx,
    name: &str,
    session: &Session,
    host: &HostInfo,
    opts: &PlanOpts,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<LaunchPlan> {
    let inst = ensure_installed(ctx, name, session, on_progress).await?;
    let cfg = instance::load(&ctx.layout, name)?;
    let (game_dir, natives) = game_dirs(&ctx.layout, name)?;
    std::fs::create_dir_all(&natives).map_err(|source| Error::Io {
        path: natives.clone(),
        source,
    })?;
    // A split session that never ended (the launcher was killed) leaves its overrides: put the player's back.
    if let Err(e) = crate::split::restore_overrides(&game_dir) {
        eprintln!("split overrides in {}: {e}", game_dir.display());
    }
    prepare_game_dir(ctx, &inst, &cfg, &game_dir, host)?;
    // In gaming mode the game is a window of the size it was given: gamescope makes one in its own full screen the whole
    // screen's size, and 26.x holds such a game at about 10 FPS (its window has no focus there). The player's option
    // comes back after the game (`split::restore_overrides`).
    if host.gaming_mode
        && !opts.bare
        && opens_as_window(gaming_screen(), &inst.version.game_args)
        && let Err(e) = crate::split::override_fullscreen(&game_dir)
    {
        eprintln!(
            "game size: full screen stays on in {}: {e}",
            game_dir.display()
        );
    }
    let opts = chosen_java(&inst, &cfg, opts)?;
    plan_in(&ctx.layout, &inst, &cfg, session, host, &opts)
}

/// `opts` with the instance's chosen Java (`InstanceConfig::java_path`), checked now: it answers `-version` and its
/// major version fits the game ([`crate::java::fits`]). One that does not is an error that names the fix (Zaawansowane,
/// „Java gry” back to „Automatyczna”); a Java the caller passed already wins.
pub fn chosen_java(inst: &Installed, cfg: &InstanceConfig, opts: &PlanOpts) -> Result<PlanOpts> {
    let mut opts = opts.clone();
    if let (None, Some(j)) = (&opts.java, &cfg.java_path) {
        let need = inst.version.java.major_version;
        let major = crate::java::probe(j)
            .map_err(|why| Error::ChosenJava(format!("the chosen Java does not run: {why}")))?;
        if !crate::java::fits(major, need) {
            return Err(Error::ChosenJava(format!(
                "the chosen Java {} is version {major}; this game needs {need}",
                j.display()
            )));
        }
        opts.java = Some(j.clone());
    }
    Ok(opts)
}

/// A bigger thread stack for the Alphas: a1.2.3 recurses through chunk loading and population while it makes a new
/// world (`StackOverflowError` with Java 8's default 1 MB, rig: the world never opened; with `-Xss8M` it
/// opens and plays). The other Alphas did not overflow in the range check, but share the code path, so they get it too;
/// a thread's stack is reserved, not used, so it costs nothing. The player's own `extra_jvm_args` come after it and
/// win.
pub fn thread_stack(minecraft: &str) -> Option<&'static str> {
    minecraft.starts_with("a1.").then_some("-Xss8M")
}

/// The install half of [`prepare`]: a valid install of `name`'s current config, healed or made when needed.
pub async fn ensure_installed(
    ctx: &Ctx,
    name: &str,
    session: &Session,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<Installed> {
    if session.expires_within(SESSION_MARGIN) {
        return Err(AuthError::SessionExpired.into());
    }
    // An old game made vanilla gets Ornithe's loader on its next start, a vanilla 1.21.x game
    // Fabric's (finish plan decision 3); offline it starts as it was.
    let before = match instance::adopt_ornithe(ctx, name).await {
        Ok(before) => before,
        Err(e) => {
            eprintln!("{name}: the mod loader not added this start: {e}");
            None
        }
    };
    let result = install_or_heal(ctx, name, on_progress).await;
    if let (Err(e), Some(cfg)) = (&result, before) {
        eprintln!("{name}: the update onto the mod loader failed ({e}); the game stays vanilla");
        instance::save(&ctx.layout, &cfg)?;
        if let Some(vanilla) = instance::installed(&ctx.layout, name)? {
            return Ok(vanilla);
        }
    }
    result
}

async fn install_or_heal(
    ctx: &Ctx,
    name: &str,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<Installed> {
    match instance::installed(&ctx.layout, name)? {
        Some(i) => {
            let (layout, rec) = (ctx.layout.clone(), i.clone());
            let checked = blocking(ctx.layout.root(), move || {
                instance::verify(&layout, &rec, Verify::Size)
            })
            .await;
            // A marker `verify` refuses (unsafe path, bad index data) counts as broken, so
            // Play heals it by reinstalling; local errors (permissions, I/O) stay errors.
            let healthy = match checked {
                Ok(broken) => broken.is_empty(),
                Err(e) if e.kind() == crate::ErrorKind::BadServerData => false,
                Err(e) => return Err(e),
            };
            if healthy {
                Ok(i)
            } else if let Some(adopted) = instance::adopt_republished_index(ctx, name, &i).await? {
                // Mojang republished the asset index and another game already holds the new one: nothing to download.
                Ok(adopted)
            } else {
                instance::install(ctx, name, on_progress).await
            }
        }
        None => instance::install(ctx, name, on_progress).await,
    }
}

/// The per-game-folder half of [`prepare`], also run for each split player's own folder: the folder, its first
/// options.txt (stamped with the game's data version, [`crate::optversion`]), old versions' resources, the pad mod in the instance's `mods/`, Simple Voice Chat's and Xaero's
/// first-start answers.
pub fn prepare_game_dir(
    ctx: &Ctx,
    inst: &Installed,
    cfg: &InstanceConfig,
    game_dir: &Path,
    host: &HostInfo,
) -> Result<()> {
    let name = cfg.name.as_str();
    std::fs::create_dir_all(game_dir).map_err(|source| Error::Io {
        path: game_dir.to_path_buf(),
        source,
    })?;
    // A new instance's first options.txt (never over a player's): auto-jump wherever the version
    // has it, and on a Steam Deck its frame defaults (host::first_options).
    let board = host
        .is_steam_deck
        .then(|| std::fs::read_to_string(crate::host::BOARD_NAME).unwrap_or_default());
    let auto_jump = crate::host::has_auto_jump(&cfg.minecraft, &inst.version.kind);
    if let Some(text) = crate::host::first_options(board.as_deref(), auto_jump) {
        crate::host::write_first_options(game_dir, &text).map_err(|source| Error::Io {
            path: game_dir.join("options.txt"),
            source,
        })?;
    }
    // No fixed frame cap of the game's own, once per game folder (comfort::uncap_frames), for
    // the versions whose options the launcher writes at all (has_auto_jump: 1.11 and newer).
    if auto_jump {
        let deck_hz = board.as_deref().and_then(crate::host::deck_panel_hz);
        if let Err(e) = crate::comfort::uncap_frames(game_dir, host.gaming_mode, deck_hz) {
            eprintln!("frame settings in {}: {e}", game_dir.display());
        }
    }
    // Before 1.6: the sounds and music by name in the game folder's resources/.
    if let Some(tree) = &inst.version.resources {
        crate::assets::fill_resources(&ctx.layout, tree, game_dir)?;
    }
    // Before every launch: our gamepad mod in place and verified, other controller mods off (crate::pad).
    crate::pad::sync_instance(&ctx.layout, cfg)?;
    // Simple Voice Chat, wherever it is in mods/: its first-start questions answered, push-to-talk
    // (crate::voicechat). A failure only costs those questions, so it never blocks the start.
    // The game starts in game_dir (plan.cwd), where SVC looks for its config. A split player's mods/ is the
    // instance's, bound read-only over its own folder at run time: read it from the instance.
    let mods = ctx.layout.instance(name)?.join(".minecraft").join("mods");
    if let Err(e) = crate::voicechat::preconfigure(&mods, game_dir) {
        eprintln!("voice chat setup in {}: {e}", game_dir.display());
    }
    // The launcher's options.txt stamped with the game's data version (crate::optversion), before the map key and
    // every later writer of a split start: without it the game runs every options fix over the file and drops it
    // at a key name. A version without one (before 1.14) gets nothing; never blocks the start.
    let stamp = safe_join(&ctx.layout.versions(), &inst.version.client.rel_path)
        .map_err(|e| std::io::Error::other(e.to_string()))
        .and_then(|jar| crate::optversion::data_version(&jar))
        .and_then(|v| crate::optversion::ensure(game_dir, v));
    if let Err(e) = stamp {
        eprintln!("options version in {}: {e}", game_dir.display());
    }
    // Xaero's World Map off M (SVC's mute) to J, once per instance (crate::modkeys); never blocks the start.
    if let Err(e) = crate::modkeys::apply(
        &crate::modkeys::XAERO_MAP,
        &ctx.layout.instance(name)?,
        game_dir,
    ) {
        eprintln!("map key in {}: {e}", game_dir.display());
    }
    Ok(())
}

/// One classpath entry. `:` separates entries and `safe_join` accepts it (and line breaks) in a
/// name, so they are refused here; `.installed.json` is editable, so this runs at launch.
fn classpath_entry(store: &Path, rel: &str) -> Result<String> {
    if rel.contains([':', '\n', '\r']) {
        return Err(Error::BadData(format!(
            "classpath entry contains ':' or a line break: {rel:?}"
        )));
    }
    path_str(&safe_join(store, rel)?)
}

fn path_str(p: &Path) -> Result<String> {
    p.to_str()
        .map(str::to_string)
        .ok_or_else(|| Error::Config(format!("path is not valid UTF-8: {}", p.display())))
}

/// Replaces every occurrence of each secret with `***`; empty secrets are skipped.
pub fn redact(line: &str, secrets: &[&Secret]) -> String {
    let values: Vec<&str> = secrets.iter().map(|s| s.expose()).collect();
    redact_values(line, &values)
}

fn redact_values(line: &str, values: &[&str]) -> String {
    let mut out = line.to_string();
    for v in values.iter().filter(|v| !v.is_empty()) {
        out = out.replace(v, "***");
    }
    out
}

/// The longest game-output line kept in memory; a longer one is written out in pieces.
const LINE_CAP: usize = 64 * 1024;

/// Splits game output into redacted lines. A line longer than `cap` is flushed in pieces, but
/// a tail of (longest secret − 1) bytes is always held back and no piece ends inside a secret,
/// so a secret split across reads or across the cap is still replaced whole.
struct LineRedactor {
    buf: Vec<u8>,
    values: Vec<Vec<u8>>,
    cap: usize,
    keep: usize,
    /// A piece of the current line was flushed without its line break.
    mid_line: bool,
}

impl LineRedactor {
    fn new(values: &[String], cap: usize) -> Self {
        let values: Vec<Vec<u8>> = values
            .iter()
            .filter(|v| !v.is_empty())
            .map(|v| v.as_bytes().to_vec())
            .collect();
        let keep = values.iter().map(Vec::len).max().unwrap_or(1) - 1;
        Self {
            buf: Vec::new(),
            values,
            // Always room to flush something beyond the held-back tail.
            cap: cap.max(keep + 1),
            keep,
            mid_line: false,
        }
    }

    /// Feeds bytes; returns the pieces ready to write (whole lines end with `\n`).
    fn push(&mut self, data: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            if let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.buf.drain(..=i).collect();
                let mut text = self.redact(trim_eol(&line));
                text.push('\n');
                out.push(text);
                self.mid_line = false;
            } else if self.buf.len() >= self.cap {
                let split = self.safe_split(self.buf.len() - self.keep);
                let piece: Vec<u8> = self.buf.drain(..split).collect();
                out.push(self.redact(&piece));
                self.mid_line = true;
            } else {
                return out;
            }
        }
    }

    /// The rest, as a last line.
    fn finish(&mut self) -> Option<String> {
        if self.buf.is_empty() {
            return self.mid_line.then(|| "\n".to_string());
        }
        let rest = std::mem::take(&mut self.buf);
        let mut text = self.redact(trim_eol(&rest));
        text.push('\n');
        Some(text)
    }

    /// Moves `split` past any complete secret it would cut.
    fn safe_split(&self, mut split: usize) -> usize {
        loop {
            let mut moved = false;
            for v in &self.values {
                for start in find_all(&self.buf, v) {
                    let end = start + v.len();
                    if start < split && split < end {
                        split = end;
                        moved = true;
                    }
                }
            }
            if !moved {
                return split;
            }
        }
    }

    fn redact(&self, bytes: &[u8]) -> String {
        let mut cur = bytes.to_vec();
        for v in &self.values {
            let mut next = Vec::with_capacity(cur.len());
            let mut i = 0;
            while i < cur.len() {
                if cur[i..].starts_with(v) {
                    next.extend_from_slice(b"***");
                    i += v.len();
                } else {
                    next.push(cur[i]);
                    i += 1;
                }
            }
            cur = next;
        }
        String::from_utf8_lossy(&cur).into_owned()
    }
}

fn trim_eol(b: &[u8]) -> &[u8] {
    let mut end = b.len();
    while end > 0 && matches!(b[end - 1], b'\n' | b'\r') {
        end -= 1;
    }
    &b[..end]
}

/// Start offsets of every (possibly overlapping) occurrence of `needle`.
fn find_all(hay: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return Vec::new();
    }
    (0..=hay.len() - needle.len())
        .filter(|&i| hay[i..].starts_with(needle))
        .collect()
}

/// Set for every game on Windows, plain values. `SDL_ENABLE_SCREEN_KEYBOARD=0`: a 26.x game's SDL3 never
/// opens Windows' own on-screen keyboard for a text field (Windows 11 opens it in its gamepad layout when the last input
/// came from a pad, and it then takes the pad's presses:, the gamepad keyboard). Our pad mod has
/// its own keyboard; a keyboard player types on the keyboard. GLFW and LWJGL 2 games do not read it.
pub const WINDOWS_GAME_ENV: [(&str, &str); 1] = [("SDL_ENABLE_SCREEN_KEYBOARD", "0")];

/// Environment variables the JVM reads to load extra options or agents. A hostile shell
/// profile or another program could use them to run code inside the game process, which
/// holds the access token; the launcher drops them. We set no variable that carries a
/// secret (the token travels as a command-line argument only).
const STRIPPED_ENV: [&str; 3] = ["JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS"];

/// How long a game gets to close after it was asked to ([`Stop`]) before it is killed.
pub const STOP_GRACE: Duration = Duration::from_secs(10);

/// How long a game the player asked to end (Home's "Zakończ grę") gets to close before it is killed: shorter than
/// [`STOP_GRACE`], since the player waits in front of it and has been told unsaved progress may be lost.
pub const STOP_GAME_GRACE: Duration = Duration::from_secs(5);

/// A request to close a running game, shared between whoever asks and [`spawn_in_group`].
/// Once made it stays made. A request may give a shorter grace than the one the game was started with
/// ([`Stop::request_within`]); the shortest asked for wins.
#[derive(Debug, Clone)]
pub struct Stop {
    asked: std::sync::Arc<tokio::sync::watch::Sender<bool>>,
    /// The shortest grace asked for, in milliseconds; `u64::MAX` when none was.
    grace_ms: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Default for Stop {
    fn default() -> Self {
        Stop {
            asked: std::sync::Arc::new(tokio::sync::watch::Sender::new(false)),
            grace_ms: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(u64::MAX)),
        }
    }
}

impl Stop {
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the game to close, within the grace it was started with.
    pub fn request(&self) {
        self.asked.send_replace(true);
    }

    /// Asks the game to close within `grace` (or the grace it was started with, if that is shorter): the
    /// player's own "end the game" ([`STOP_GAME_GRACE`]).
    pub fn request_within(&self, grace: Duration) {
        let ms = u64::try_from(grace.as_millis()).unwrap_or(u64::MAX - 1);
        self.grace_ms
            .fetch_min(ms, std::sync::atomic::Ordering::SeqCst);
        self.request();
    }

    /// The shortest grace a request asked for, if any did.
    pub fn grace(&self) -> Option<Duration> {
        match self.grace_ms.load(std::sync::atomic::Ordering::SeqCst) {
            u64::MAX => None,
            ms => Some(Duration::from_millis(ms)),
        }
    }

    pub fn is_requested(&self) -> bool {
        *self.asked.borrow()
    }

    /// Returns once the request has been made.
    pub async fn requested(&self) {
        let mut seen = self.asked.subscribe();
        // The sender lives in `self`, so this cannot fail.
        let _ = seen.wait_for(|asked| *asked).await;
    }
}

/// Sends `signal` to the process group `pgid` (the pid of a child started in its own group).
fn signal_group(pgid: Option<u32>, signal: rustix::process::Signal) {
    let pid = pgid
        .and_then(|id| i32::try_from(id).ok())
        .and_then(rustix::process::Pid::from_raw);
    if let Some(pid) = pid {
        // The group may be gone already; there is nothing to do about any other error.
        let _ = rustix::process::kill_process_group(pid, signal);
    }
}

/// Asks the group to close when a [`spawn_in_group`] call is dropped before the game has
/// exited (its task was aborted, or it panicked), so no game is left behind unasked.
struct GroupGuard(Option<u32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if self.0.is_some() {
            signal_group(self.0, rustix::process::Signal::TERM);
        }
    }
}

/// Runs the plan in its game directory and writes stdout and stderr, line by line and
/// redacted, to `log` (created with mode 0600). Returns the exit status. The game stays in
/// the caller's process group (a Ctrl-C in the terminal reaches it); when this call is
/// dropped, the game is killed.
pub async fn spawn(
    plan: LaunchPlan,
    log: &Path,
    secrets: &[&Secret],
) -> Result<std::process::ExitStatus> {
    run(plan, log, secrets, None, &mut |_| {}).await
}

/// [`spawn`] for a front end that outlives its games: the game runs in a process group of its
/// own (wrappers such as gamescope and gamemoderun included), and once `stop` is requested
/// the whole group gets SIGTERM, then `grace` to exit, then SIGKILL. It is never killed
/// without being asked first: dropping the call sends SIGTERM too.
pub async fn spawn_in_group(
    plan: LaunchPlan,
    log: &Path,
    secrets: &[&Secret],
    stop: &Stop,
    grace: Duration,
) -> Result<std::process::ExitStatus> {
    run(plan, log, secrets, Some((stop, grace)), &mut |_| {}).await
}

/// [`spawn_in_group`] that also hands every (redacted) output line to `watch` as it is written to the log, e.g.
/// to see [`window_up`]. `watch` gets every line; the log itself has repeats counted and a size cap (`logcap`).
pub async fn spawn_in_group_watching(
    plan: LaunchPlan,
    log: &Path,
    secrets: &[&Secret],
    stop: &Stop,
    grace: Duration,
    watch: &mut (dyn FnMut(&str) + Send),
) -> Result<std::process::ExitStatus> {
    run(plan, log, secrets, Some((stop, grace)), watch).await
}

/// The game's output lines that say its window is up and drawing, earliest first: our pad mod's line on the game's
/// first rendered frame, and, for an instance without it, vanilla's first resource reload, which runs under the
/// loading screen once the window exists (26.3: "Created window using SDL video driver" comes just before it); for
/// Beta and Alpha, which print neither, the sound system's start, which follows the window's creation (b1.7.3's
/// first start on the NVIDIA test machine: `tests/fixtures/logs/b1.7.3-start.txt`).
const WINDOW_UP: [&str; 3] = [
    "[Playergency Pad] window up (first frame)",
    "Reloading ResourceManager: ",
    "Starting up SoundSystem...",
];

/// Whether the plan is a split's keyboard-and-mouse player (its pad pin names no device).
/// The keyboard player's focus in a Windows split, kept by the launcher while the games start.
///
/// Every game started at Play may take the foreground once with its first window, and Windows refuses a later
/// raise from a game that has lost it: the window that opened last kept the focus (the Windows test machine, 1.12.2, 3 players, one run in two even after the old games' pad players were made to open without activation; a refused
/// raise still reads as active inside the game). For [`KEEP_FOR`] after the keyboard player's game starts, whenever
/// another game window (a class in [`GAME_CLASSES`]) is in front, the launcher gives the foreground back to the
/// keyboard player's window, attaching to the foreground thread's input for the call as SDL's forced raise does
/// (`winsafe`'s safe wrappers). A window that is not a game (the player went elsewhere) is never taken from.
#[cfg(windows)]
mod focus_keeper {
    use std::time::{Duration, Instant};

    pub(super) const KEEP_FOR: Duration = Duration::from_secs(90);
    const EVERY: Duration = Duration::from_millis(250);

    pub(super) fn start(pid: u32) {
        let _ = std::thread::Builder::new()
            .name("pgl-split-focus".into())
            .spawn(move || run(pid));
    }

    fn run(pid: u32) {
        use winsafe::HWND;
        let end = Instant::now() + KEEP_FOR;
        let mut taken = 0u32;
        while Instant::now() < end {
            std::thread::sleep(EVERY);
            let Some(fg) = HWND::GetForegroundWindow() else {
                continue;
            };
            let (fg_thread, fg_pid) = fg.GetWindowThreadProcessId();
            let class = fg.GetClassName().unwrap_or_default();
            if !super::take_focus_back(fg_pid, &class, pid) {
                continue;
            }
            let Some(own) = game_window(pid) else {
                continue;
            };
            let me = winsafe::GetCurrentThreadId();
            let attached = winsafe::AttachThreadInput(me, fg_thread, true).is_ok();
            let _ = own.BringWindowToTop();
            let ok = own.SetForegroundWindow();
            if attached {
                let _ = winsafe::AttachThreadInput(me, fg_thread, false);
            }
            taken += 1;
            eprintln!(
                "split: the keyboard player's window back in front (a {class} window of pid {fg_pid} had it): {}",
                if ok { "done" } else { "refused" }
            );
            if taken >= 20 {
                break;
            }
        }
    }

    /// The keyboard player's visible game window, if it has opened yet.
    fn game_window(pid: u32) -> Option<winsafe::HWND> {
        let mut found = None;
        let _ = winsafe::EnumWindows(|h: winsafe::HWND| {
            if h.GetWindowThreadProcessId().1 == pid
                && h.IsWindowVisible()
                && super::GAME_CLASSES.contains(&h.GetClassName().unwrap_or_default().as_str())
            {
                found = Some(h);
                return false;
            }
            true
        });
        found
    }
}

/// The window classes of the games a split starts: LWJGL 2 (1.6+), GLFW (1.13+), SDL (26.3), and the old loader's AWT
/// applet frame (Alpha, Beta, 1.0–1.5.2).
pub const GAME_CLASSES: [&str; 4] = ["LWJGL", "GLFW30", "SDL_app", "SunAwtFrame"];

/// Whether the launcher should give the foreground back to the keyboard player's game (pid `keyboard`): only when
/// another game's window (`class` one of [`GAME_CLASSES`], another process) is in front.
pub fn take_focus_back(fg_pid: u32, class: &str, keyboard: u32) -> bool {
    fg_pid != keyboard && fg_pid != 0 && GAME_CLASSES.contains(&class)
}

pub fn is_keyboard_player(plan: &LaunchPlan) -> bool {
    let none = format!("-D{}={}", crate::split::PAD_PROPERTY, crate::split::NO_PAD);
    plan.args
        .iter()
        .any(|a| matches!(a, Arg::Plain(s) if *s == none))
}

/// Whether a game output line says the game's window is up (see [`WINDOW_UP`]).
pub fn window_up(line: &str) -> bool {
    WINDOW_UP.iter().any(|m| line.contains(m))
}

async fn run(
    plan: LaunchPlan,
    log: &Path,
    secrets: &[&Secret],
    group: Option<(&Stop, Duration)>,
    watch: &mut (dyn FnMut(&str) + Send),
) -> Result<std::process::ExitStatus> {
    use crate::os::fs::OpenOptionsExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let io_err = |path: &Path| {
        let path = path.to_path_buf();
        move |source| Error::Io { path, source }
    };
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent).map_err(io_err(parent))?;
    }
    // A fresh file only: an existing one (or a symlink planted at the path) is an error.
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(log)
        .map_err(io_err(log))?;
    let mut file = tokio::fs::File::from_std(file);

    let mut cmd = tokio::process::Command::new(&plan.program);
    for a in &plan.args {
        match a {
            Arg::Plain(s) => cmd.arg(s),
            Arg::Secret(s) => cmd.arg(s.expose()),
        };
    }
    for var in STRIPPED_ENV {
        cmd.env_remove(var);
    }
    for (name, value) in &plan.user_env {
        cmd.env(name, value);
    }
    for (name, value) in &plan.env {
        cmd.env(name, value.expose());
    }
    if cfg!(windows) {
        for (name, value) in WINDOWS_GAME_ENV {
            cmd.env(name, value);
        }
    }
    // stdin is /dev/null; where it cannot be opened (a split player's sandbox inside the rig's, whose `/dev` is
    // `nodev`), a pipe closed at once reads the same: end of file.
    let null_stdin = std::fs::File::open("/dev/null").is_ok();
    cmd.current_dir(&plan.cwd)
        .stdin(if null_stdin {
            std::process::Stdio::null()
        } else {
            std::process::Stdio::piped()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if group.is_some() {
        #[cfg(unix)]
        cmd.process_group(0);
        // Windows: its own console process group, so a Ctrl-C of the launcher's console does not reach it; stopped
        // as a tree (`os::rustix::process::kill_process_group`).
        #[cfg(windows)]
        cmd.creation_flags(0x0000_0200); // CREATE_NEW_PROCESS_GROUP
    } else {
        cmd.kill_on_drop(true);
    }
    // A runtime installed a moment ago may still read as busy (`spawn_retrying_busy`).
    let mut child =
        crate::fsutil::spawn_retrying_busy(|| cmd.spawn()).map_err(io_err(&plan.program))?;
    let mut guard = GroupGuard(group.and(child.id()));
    // Windows has no process groups: the game goes into a job object of its own at once, before it can start anything.
    #[cfg(windows)]
    let job = group.and_then(|_| GameJob::of(child.raw_handle()?));
    drop(child.stdin.take());
    // The keyboard player's game in a Windows split raises its window (the mod's `Split.raiseFrame`), but Windows
    // lets only the foreground process take the foreground: the launcher, foreground at Play, hands it that right
    // (the Windows test machine: the pad player's window opened last and kept the focus; SDL_RaiseWindow said yes, nothing
    // happened).
    #[cfg(windows)]
    if let Some(pid) = child.id()
        && is_keyboard_player(&plan)
    {
        if let Err(e) = winsafe::AllowSetForegroundWindow(Some(pid)) {
            eprintln!("split: the keyboard player's game may not take the focus: {e}");
        }
        focus_keeper::start(pid);
    }

    // Every secret argument of the plan is redacted too, whatever the caller passes.
    let values: Vec<String> = secrets
        .iter()
        .map(|s| s.expose())
        .chain(plan.args.iter().filter_map(|a| match a {
            Arg::Secret(s) => Some(s.expose()),
            Arg::Plain(_) => None,
        }))
        .chain(plan.env.iter().map(|(_, v)| v.expose()))
        .chain(plan.redact.iter().map(Secret::expose))
        .map(str::to_string)
        .collect();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let mut readers = Vec::new();
    let pipes: [Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>; 2] = [
        child.stdout.take().map(|p| Box::new(p) as _),
        child.stderr.take().map(|p| Box::new(p) as _),
    ];
    for pipe in pipes.into_iter().flatten() {
        let tx = tx.clone();
        let values = values.clone();
        readers.push(tokio::spawn(async move {
            let mut pipe = pipe;
            let mut lines = LineRedactor::new(&values, LINE_CAP);
            let mut chunk = vec![0u8; 8192];
            loop {
                match pipe.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        for piece in lines.push(&chunk[..n]) {
                            if tx.send(piece).is_err() {
                                return;
                            }
                        }
                    }
                }
            }
            if let Some(last) = lines.finish() {
                let _ = tx.send(last);
            }
        }));
    }
    drop(tx);
    let pgid = guard.0;
    // Repeats collapsed and the size capped (`logcap`); `watch` still sees every line.
    let mut capped = crate::logcap::LogCap::new(crate::logcap::SIZE_CAP);
    let finish = async {
        while let Some(line) = rx.recv().await {
            watch(&line);
            for piece in capped.push(line) {
                file.write_all(piece.as_bytes())
                    .await
                    .map_err(io_err(log))?;
            }
        }
        for piece in capped.finish() {
            file.write_all(piece.as_bytes())
                .await
                .map_err(io_err(log))?;
        }
        for r in readers {
            let _ = r.await;
        }
        file.flush().await.map_err(io_err(log))?;
        child.wait().await.map_err(io_err(&plan.program))
    };
    let Some((stop, grace)) = group else {
        return finish.await;
    };
    tokio::pin!(finish);
    // Until `finish` is done the child has not been reaped, so its pid (the group's id)
    // cannot have been given to another process.
    let status = tokio::select! {
        status = &mut finish => status,
        () = stop.requested() => {
            signal_group(pgid, rustix::process::Signal::TERM);
            let grace = stop.grace().map_or(grace, |asked| asked.min(grace));
            match tokio::time::timeout(grace, &mut finish).await {
                Ok(status) => status,
                Err(_) => {
                    signal_group(pgid, rustix::process::Signal::KILL);
                    // A process that left the group could still hold the output open.
                    match tokio::time::timeout(KILL_WAIT, &mut finish).await {
                        Ok(status) => status,
                        Err(_) => Err(Error::Io {
                            path: plan.program.clone(),
                            source: std::io::ErrorKind::TimedOut.into(),
                        }),
                    }
                }
            }
        }
    };
    // Only a game that is known to have exited is left alone. On an error (its log could not
    // be written, say) it may still run: the guard then asks it to close as this returns.
    if status.is_ok() {
        guard.0 = None;
        // The game is over when what it started in its group is too: a pack's helper with its output elsewhere (a
        // second, small JVM in the game's group once outlived the game by 5.7 s while the tile already said ready).
        // Waited for, never signalled, at most GROUP_LINGER.
        let waited = std::time::Instant::now();
        #[cfg(unix)]
        let ended = group_ended(pgid, GROUP_LINGER).await;
        #[cfg(windows)]
        let ended = match &job {
            Some(job) => until_over(|| job.alive(), GROUP_LINGER).await,
            None => true,
        };
        if !ended {
            eprintln!(
                "game: its process group still runs {} s after the game ended; left alone",
                GROUP_LINGER.as_secs()
            );
        } else if waited.elapsed() >= Duration::from_millis(200) {
            eprintln!(
                "game: its process group ended {:.1} s after the game",
                waited.elapsed().as_secs_f32()
            );
        }
    }
    status
}

/// The longest a game's group is waited for once the game itself has ended ([`group_ended`]).
pub const GROUP_LINGER: Duration = Duration::from_secs(15);

/// Waits until no process is left in group `pgid` (the game's, once the game itself was reaped), at most `bound`;
/// `true` when the group is empty. (Windows follows the game's job object instead: [`GameJob`].)
#[cfg(unix)]
async fn group_ended(pgid: Option<u32>, bound: Duration) -> bool {
    let Some(pgid) = pgid.and_then(|id| i32::try_from(id).ok()) else {
        return true;
    };
    until_over(|| group_alive(pgid), bound).await
}

/// Asks `alive` every 100 ms until it says no, at most `bound`; `true` when it did.
async fn until_over(mut alive: impl FnMut() -> bool, bound: Duration) -> bool {
    let end = std::time::Instant::now() + bound;
    while alive() {
        if std::time::Instant::now() >= end {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    true
}

/// The game's processes on Windows, which has no process groups: a job object the game is put in right after its
/// start. Whatever the game starts is in it too (a child process joins its parent's job), and stays counted after its
/// parent has ended, so a pack mod's helper started through a short-lived process is still followed. The job only
/// counts: no limit is set, nothing is ended when it is closed, and a game that cannot be put in one (the launcher's
/// own job forbids it) is simply not waited for.
#[cfg(windows)]
struct GameJob(win32job::Job);

#[cfg(windows)]
impl GameJob {
    fn of(process: std::os::windows::io::RawHandle) -> Option<Self> {
        let made = win32job::Job::create().and_then(|job| {
            job.assign_process(process as isize)?;
            Ok(job)
        });
        match made {
            Ok(job) => Some(Self(job)),
            Err(e) => {
                eprintln!("game: not followed past its own process ({e})");
                None
            }
        }
    }

    /// Whether a process of the job still runs (an answer that cannot be read counts as none).
    fn alive(&self) -> bool {
        self.0
            .query_basic_and_io_accounting_info()
            .is_ok_and(|info| info.active_processes > 0)
    }
}

/// Whether a process of group `pgid` is still there (`kill(-pgid, 0)`: no such group is the only "no"; a member
/// that may not be signalled is still a member). On Linux a group whose members are all zombies is over: they have
/// exited, and where nothing reaps orphans (a container whose PID 1 waits for no one) they stay in the group forever.
#[cfg(unix)]
fn group_alive(pgid: i32) -> bool {
    let signalled = ::rustix::process::Pid::from_raw(pgid).is_some_and(|pid| {
        !matches!(
            ::rustix::process::test_kill_process_group(pid),
            Err(::rustix::io::Errno::SRCH)
        )
    });
    #[cfg(target_os = "linux")]
    if signalled && let Some(live) = group_has_live_member(std::path::Path::new("/proc"), pgid) {
        return live;
    }
    signalled
}

/// Whether `proc` (a procfs root) lists a process of group `pgid` that is not a zombie; `None` when it cannot be read.
#[cfg(target_os = "linux")]
fn group_has_live_member(proc: &std::path::Path, pgid: i32) -> Option<bool> {
    for entry in std::fs::read_dir(proc).ok()?.flatten() {
        let name = entry.file_name();
        if !name
            .to_str()
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue; // gone since the listing
        };
        if let Some((state, group)) = stat_state_and_group(&stat)
            && group == pgid
            && state != 'Z'
            && state != 'X'
        {
            return Some(true);
        }
    }
    Some(false)
}

/// The state and the process group from a `/proc/<pid>/stat` line (`pid (comm) state ppid pgrp …`; the name may hold
/// spaces and parentheses, so the fields are read after the last `)`).
#[cfg(target_os = "linux")]
fn stat_state_and_group(stat: &str) -> Option<(char, i32)> {
    let mut rest = stat.get(stat.rfind(')')? + 1..)?.split_ascii_whitespace();
    let state = rest.next()?.chars().next()?;
    let _ppid = rest.next()?;
    Some((state, rest.next()?.parse().ok()?))
}

/// `-Dplayergency.pad.off=true` ([`crate::pad::PAD_OFF_PROPERTY`]) for a game that carries our jar while the pad's
/// features are off (LAN play keeps the jar): the jar binds no pad, keyboard and
/// mouse play as vanilla. `None` where the pad is on or our jar is not in the game.
pub fn pad_off_prop(layout: &Layout, cfg: &InstanceConfig) -> Option<String> {
    let dir = layout.instance(&cfg.name).ok()?;
    let carries = crate::pad::jar_for(&cfg.minecraft, cfg.pad_loader()).is_some()
        || crate::pad::alpha_join_for(&cfg.minecraft, cfg.pad_loader());
    (carries && crate::pad::wanted(&dir) && !crate::pad::pad_active(&dir))
        .then(|| format!("-D{}=true", crate::pad::PAD_OFF_PROPERTY))
}

/// How long a killed game's output is still waited for.
const KILL_WAIT: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests {
    #[test]
    fn the_keyboard_player_is_the_plan_pinned_to_no_pad() {
        let plan = |pin: &str| LaunchPlan {
            program: "java".into(),
            args: vec![
                Arg::Plain(format!("-Dplayergency.pad={pin}")),
                Arg::Plain("Main".into()),
            ],
            cwd: ".".into(),
            warnings: Vec::new(),
            env: Vec::new(),
            redact: Vec::new(),
            user_env: Vec::new(),
        };
        assert!(take_focus_back(7, "LWJGL", 9));
        assert!(take_focus_back(7, "GLFW30", 9));
        assert!(!take_focus_back(9, "LWJGL", 9), "its own window");
        assert!(
            !take_focus_back(7, "Chrome_WidgetWin_1", 9),
            "the player went elsewhere"
        );
        assert!(!take_focus_back(0, "SDL_app", 9));
        assert!(is_keyboard_player(&plan("none")));
        assert!(!is_keyboard_player(&plan("XInput#0")));
        assert!(!is_keyboard_player(&plan("nonesuch")));
    }

    #[test]
    fn window_up_lines() {
        assert!(super::window_up(
            "[21:18:35] [Render thread/INFO]: [Playergency Pad] window up (first frame)\n"
        ));
        assert!(super::window_up(
            "[21:18:35] [Render thread/INFO]: Reloading ResourceManager: vanilla, fabric\n"
        ));
        assert!(!super::window_up(
            "[21:18:34] [Render thread/INFO]: Playergency Pad 0.1.0 loaded\n"
        ));
        assert!(!super::window_up(
            "[21:18:29] [main/INFO]: Loading Minecraft 26.3 with Fabric Loader 0.20.1\n"
        ));
        // b1.7.3's real output: the window is up at the sound system's start, not before.
        let beta = include_str!("../tests/fixtures/logs/b1.7.3-start.txt");
        let first = beta.lines().position(super::window_up);
        assert_eq!(
            first.map(|i| beta.lines().nth(i).unwrap_or_default()),
            Some("Starting up SoundSystem...")
        );
        assert!(
            (beta.lines().take(first.unwrap_or(0)))
                .any(|l| l.contains("Setting gameDir to: /rig/home/minecraft"))
        );
    }

    use super::*;
    use crate::{
        download::Hash,
        instance::GameModePref,
        mojang::{
            resolve::{LibraryFile, ResolvedVersion},
            version::{AssetIndexRef, JavaReq},
        },
    };
    use std::time::SystemTime;

    const TOKEN: &str = "s3cr3t-token-value";

    fn lib(rel: &str) -> LibraryFile {
        LibraryFile {
            rel_path: rel.into(),
            url: format!("https://x/{rel}"),
            hash: Some(Hash::Sha1("0".repeat(40))),
            size: Some(1),
        }
    }

    /// `java` is relative to `runtimes/`.
    fn installed(java: &str) -> Installed {
        Installed {
            minecraft: "1.21".into(),
            fabric_loader: None,
            neoforge: None,
            forge: None,
            loader: crate::instance::LoaderKind::Fabric,
            mmc: None,
            java: java.to_string(),
            version: ResolvedVersion {
                id: "1.21".into(),
                kind: "release".into(),
                main_class: "net.minecraft.client.main.Main".into(),
                client: lib("1.21/1.21.jar"),
                libraries: vec![lib("a/b/1/b-1.jar"), lib("c/d/2/d-2.jar")],
                asset_index: AssetIndexRef {
                    id: "17".into(),
                    sha1: String::new(),
                    size: 0,
                    url: String::new(),
                },
                java: JavaReq {
                    component: "java-runtime-delta".into(),
                    major_version: 21,
                },
                jvm_args: vec![
                    "-Djava.library.path=${natives_directory}".into(),
                    "-cp".into(),
                    "${classpath}".into(),
                ],
                game_args: vec![
                    "--username".into(),
                    "${auth_player_name}".into(),
                    "--accessToken".into(),
                    "${auth_access_token}".into(),
                    "--gameDir".into(),
                    "${game_directory}".into(),
                ],
                default_user_jvm: vec!["-XX:+UseG1GC".into()],
                legacy: false,
                natives: Vec::new(),
                natives_dir: None,
                log_config: None,
                game_assets: String::new(),
                resources: None,
                loader_files: Vec::new(),
                game_jar: None,
            },
        }
    }

    /// Every word of a plan, secrets shown: what the game process would really get.
    fn exposed(plan: &LaunchPlan) -> Vec<String> {
        let mut out = vec![plan.program.display().to_string()];
        out.extend(plan.args.iter().map(|a| match a {
            Arg::Plain(s) => s.clone(),
            Arg::Secret(s) => s.expose().to_string(),
        }));
        out
    }

    /// No pre-1.6 game ever gets the token – not in its session string, not anywhere on
    /// its command line (wrappers included) – whether vanilla, an install marker without `resources`, or on Ornithe's
    /// loader – nor 1.6.x. 1.7.2 and 1.7.10 are the control: they still get it, so the check
    /// can see a token when there is one.
    #[test]
    fn no_pre_1_6_plan_carries_the_token() {
        use crate::ornithe::{adapt_base, adopt_profile};
        let (_d, layout, mut cfg) = setup();
        cfg.gamescope.enabled = true;
        let mut h = host();
        h.mangohud = Some("/usr/bin/mangohud".into());
        let opts = PlanOpts {
            mangohud: true,
            ..PlanOpts::default()
        };
        let env = crate::mojang::rules::Env::linux(HashMap::new());
        let read = |b: &[u8]| -> crate::mojang::version::VersionJson {
            serde_json::from_slice(b).unwrap()
        };
        let vanilla = |b: &[u8]| crate::mojang::resolve::resolve(&read(b), None, &env).unwrap();
        let ornithe = |b: &[u8], profile: &[u8], id: &str| {
            let mut base = read(b);
            adapt_base(&mut base).unwrap();
            let p = adopt_profile(read(profile), id).unwrap();
            crate::mojang::resolve::resolve(&base, Some(&p), &env).unwrap()
        };
        let run = |v: crate::mojang::resolve::ResolvedVersion| {
            let mut inst = installed("j");
            inst.minecraft = v.id.clone();
            inst.version = v;
            exposed(&plan_in(&layout, &inst, &cfg, &session(), &h, &opts).unwrap())
        };
        let old: Vec<(&str, crate::mojang::resolve::ResolvedVersion)> = vec![
            (
                "a1.0.4",
                vanilla(include_bytes!("../tests/fixtures/a1.0.4.json")),
            ),
            (
                "a1.2.6",
                vanilla(include_bytes!("../tests/fixtures/a1.2.6.json")),
            ),
            (
                "b1.7.3",
                vanilla(include_bytes!("../tests/fixtures/b1.7.3.json")),
            ),
            (
                "1.2.5",
                vanilla(include_bytes!("../tests/fixtures/1.2.5.json")),
            ),
            (
                "a1.0.4 on Ornithe",
                ornithe(
                    include_bytes!("../tests/fixtures/a1.0.4.json"),
                    include_bytes!("../tests/fixtures/ornithe-a1.0.4-launcher-0.20.1.json"),
                    "a1.0.4",
                ),
            ),
            (
                "1.2.5 on Ornithe",
                ornithe(
                    include_bytes!("../tests/fixtures/1.2.5.json"),
                    include_bytes!("../tests/fixtures/ornithe-1.2.5-0.20.1.json"),
                    "1.2.5",
                ),
            ),
        ];
        for (name, mut v) in old {
            assert!(pre_1_6(&v), "{name}: Mojang's pre-1.6 asset index");
            // As the install leaves it, and as an older launcher's marker (no `resources`) does.
            for resources in [Some("virtual/pre-1.6".to_string()), None] {
                v.resources = resources.clone();
                v.game_assets = "${game_directory}/resources".into();
                let words = run(v.clone());
                assert!(
                    !words.iter().any(|w| w.contains(TOKEN)),
                    "{name} ({resources:?}) gets the token: {words:?}"
                );
                assert!(
                    words.iter().any(|w| w == TOKEN_FREE_SESSION),
                    "{name}: the token-free session string is passed"
                );
                assert!(words.iter().any(|w| w == "Steve"), "{name}: the name stays");
            }
        }
        // 1.6.1–1.6.4: `--session` without `--accessToken`, so token-free too.
        let v = vanilla(include_bytes!("../tests/fixtures/1.6.4.json"));
        assert!(!pre_1_6(&v) && token_free(&v), "1.6.4");
        let words = run(v);
        assert!(!words.iter().any(|w| w.contains(TOKEN)), "1.6.4: {words:?}");
        let at = words.iter().position(|w| w == "--session").unwrap();
        assert_eq!(words[at + 1], TOKEN_FREE_SESSION, "1.6.4's --session");
        // 1.7.2 shares the `legacy` index but takes `--accessToken` (HTTPS join): it keeps the token, as 1.7.10 does.
        let mut v172 = vanilla(include_bytes!("../tests/fixtures/1.6.4.json"));
        v172.id = "1.7.2".into();
        v172.game_args.extend([
            "--accessToken".to_string(),
            "${auth_access_token}".to_string(),
        ]);
        let v1710 = vanilla(include_bytes!("../tests/fixtures/1.7.10.json"));
        for (name, v) in [("1.7.2", v172), ("1.7.10", v1710)] {
            assert!(!pre_1_6(&v) && !token_free(&v), "{name}");
            let words = run(v);
            assert!(
                words.iter().any(|w| w.contains(TOKEN)),
                "{name} still gets its token (control): {words:?}"
            );
        }
        // A pre-1.6 template that asked for the access token, or an instance's own argument with the token in it,
        // cannot sneak it into the game: the plan is refused.
        let mut inst = installed("j");
        inst.version = vanilla(include_bytes!("../tests/fixtures/b1.7.3.json"));
        inst.version.game_args.push("${auth_access_token}".into());
        let e = plan_in(&layout, &inst, &cfg, &session(), &h, &opts).unwrap_err();
        assert!(matches!(e, Error::BadData(_)), "{e:?}");
        inst.version = vanilla(include_bytes!("../tests/fixtures/b1.7.3.json"));
        cfg.extra_jvm_args = vec![format!("-Dx={TOKEN}")];
        let e = plan_in(&layout, &inst, &cfg, &session(), &h, &opts).unwrap_err();
        assert!(matches!(e, Error::BadData(_)), "{e:?}");
    }

    /// Mojang's b1.7.3 and 1.12.2 as the install leaves them: the old format's placeholders all filled, the
    /// session string a secret, the natives from the store, the pre-1.6 assets in the game folder's resources/
    /// with the home folder the instance's, 1.12.2's log4j file named.
    #[test]
    fn old_versions_plan_with_every_placeholder() {
        let (_d, layout, cfg) = setup();
        let env = crate::mojang::rules::Env::linux(HashMap::new());
        let read = |b: &[u8]| -> crate::mojang::version::VersionJson {
            serde_json::from_slice(b).unwrap()
        };
        let mut beta = crate::mojang::resolve::resolve(
            &read(include_bytes!("../tests/fixtures/b1.7.3.json")),
            None,
            &env,
        )
        .unwrap();
        beta.game_assets = "${game_directory}/resources".into();
        beta.resources = Some("virtual/pre-1.6".into());
        let mut inst = installed("j");
        inst.minecraft = "b1.7.3".into();
        inst.version = beta;
        let p = plan(&layout, &inst, &cfg, &session(), &host()).unwrap();
        let args = plain(&p);
        let game_dir = layout.instance("main").unwrap().join(".minecraft");
        let at = args
            .iter()
            .position(|a| a == "net.minecraft.launchwrapper.Launch")
            .unwrap();
        assert_eq!(args[at + 1], "Steve");
        assert_eq!(
            args[at + 2],
            TOKEN_FREE_SESSION,
            "a pre-1.6 session string carries no token"
        );
        assert_eq!(args[at + 6], format!("{}/resources", game_dir.display()));
        let natives = layout.versions().join("b1.7.3").join("natives");
        assert!(args.contains(&format!("-Djava.library.path={}", natives.display())));
        assert!(args.contains(&format!(
            "-Duser.home={}",
            layout.instance("main").unwrap().display()
        )));
        assert!(args.iter().all(|a| !a.contains("${")), "{args:?}");
        assert!(
            !args.iter().any(|a| a.contains("natives-linux")),
            "natives jars stay off the classpath"
        );

        let mut new = crate::mojang::resolve::resolve(
            &read(include_bytes!("../tests/fixtures/1.12.2.json")),
            None,
            &env,
        )
        .unwrap();
        new.game_assets = String::new();
        inst.version = new;
        let args = plain(&plan(&layout, &inst, &cfg, &session(), &host()).unwrap());
        assert!(args.iter().all(|a| !a.contains("${")), "{args:?}");
        assert!(args.contains(&format!(
            "-Dlog4j.configurationFile={}",
            layout
                .assets()
                .join("log_configs")
                .join("client-1.12.xml")
                .display()
        )));
        assert!(!args.iter().any(|a| a.starts_with("-Duser.home=")));
        let at = args.iter().position(|a| a == "--assetsDir").unwrap();
        assert_eq!(args[at + 1], layout.assets().display().to_string());
    }

    fn session() -> Session {
        Session::for_tests(
            "Steve",
            "uuid-1",
            TOKEN,
            SystemTime::now() + Duration::from_secs(3600),
        )
    }

    #[test]
    fn expired_session_is_refused() {
        let (_d, layout, cfg) = setup();
        let inst = installed("j");
        for at in [
            SystemTime::now() - Duration::from_secs(1),
            SystemTime::now(),
            SystemTime::now() + Duration::from_secs(30),
        ] {
            let s = Session::for_tests("Steve", "u", TOKEN, at);
            let e = plan(&layout, &inst, &cfg, &s, &host()).unwrap_err();
            assert!(matches!(e, Error::Auth(AuthError::SessionExpired)), "{e:?}");
            assert_eq!(e.kind(), crate::ErrorKind::SignInAgain);
        }
        let s = Session::for_tests(
            "Steve",
            "u",
            TOKEN,
            SystemTime::now() + Duration::from_secs(120),
        );
        assert!(plan(&layout, &inst, &cfg, &s, &host()).is_ok());
    }

    fn host() -> HostInfo {
        HostInfo {
            gaming_mode: false,
            gamemoderun: Some("/usr/bin/gamemoderun".into()),
            mangohud: None,
            gamescope: Some("/usr/bin/gamescope".into()),
            is_steam_deck: false,
            total_ram_mb: 32_768,
        }
    }

    fn setup() -> (tempfile::TempDir, Layout, InstanceConfig) {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let cfg = InstanceConfig::new("main", "1.21");
        (dir, layout, cfg)
    }

    fn plain(plan: &LaunchPlan) -> Vec<String> {
        plan.args
            .iter()
            .map(|a| match a {
                Arg::Plain(s) => s.clone(),
                Arg::Secret(_) => "<secret>".into(),
            })
            .collect()
    }

    #[test]
    fn plan_orders_wrappers() {
        let (_d, layout, mut cfg) = setup();
        cfg.gamescope.enabled = true;
        cfg.gamescope.upscale = Some("fsr".into());
        let p = plan(
            &layout,
            &installed("rt/bin/java"),
            &cfg,
            &session(),
            &host(),
        )
        .unwrap();
        assert_eq!(p.program, PathBuf::from("/usr/bin/gamescope"));
        let a = plain(&p);
        // No `-r` by default: gamescope follows the display; a refresh the player chose is passed.
        assert_eq!(a[..7], ["-W", "1280", "-H", "800", "-F", "fsr", "--"]);
        cfg.gamescope.refresh = 144;
        let p = plan(
            &layout,
            &installed("rt/bin/java"),
            &cfg,
            &session(),
            &host(),
        )
        .unwrap();
        assert_eq!(plain(&p)[4..6], ["-r", "144"]);
        assert_eq!(a[7], "/usr/bin/gamemoderun");
        assert_eq!(
            a[8],
            layout
                .runtimes()
                .join("rt")
                .join("bin")
                .join("java")
                .to_str()
                .unwrap()
        );
        assert_eq!(a[9], "-Xmx8192M");
        assert_eq!(a[10], "-Xms2048M");
        assert!(p.warnings.is_empty());
        assert_eq!(p.cwd, layout.instance("main").unwrap().join(".minecraft"));
    }

    #[test]
    fn alphas_get_a_bigger_thread_stack_before_the_players_own_args() {
        assert_eq!(thread_stack("a1.2.3"), Some("-Xss8M"));
        assert_eq!(thread_stack("b1.7.3"), None);
        assert_eq!(thread_stack("26.3"), None);
        let (_d, layout, mut cfg) = setup();
        cfg.minecraft = "a1.2.3".into();
        cfg.extra_jvm_args = vec!["-Xss16M".into()];
        let mut inst = installed("rt/bin/java");
        inst.minecraft = "a1.2.3".into();
        let p = plan(&layout, &inst, &cfg, &session(), &host()).unwrap();
        let a = plain(&p);
        let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
        assert!(pos("-Xss8M") < pos("-Xss16M"));
    }

    #[test]
    fn jvm_order_and_classpath() {
        let (_d, layout, mut cfg) = setup();
        cfg.extra_jvm_args = vec!["-Dextra=1".into()];
        let p = plan(
            &layout,
            &installed("rt/bin/java"),
            &cfg,
            &session(),
            &host(),
        )
        .unwrap();
        let a = plain(&p);
        let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
        assert!(pos("-Xms2048M") < pos("-XX:+UseG1GC"));
        assert!(pos("-XX:+UseG1GC") < pos("-Dextra=1"));
        assert!(pos("-Dextra=1") < pos("-cp"));
        assert!(pos("-cp") < pos("net.minecraft.client.main.Main"));
        assert!(pos("net.minecraft.client.main.Main") < pos("--username"));
        let cp = &a[pos("-cp") + 1];
        let parts: Vec<&str> = cp.split(CLASSPATH_SEPARATOR).collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(
            parts[0],
            layout
                .libraries()
                .join(Path::new("a/b/1/b-1.jar").components().collect::<PathBuf>())
                .to_str()
                .unwrap()
        );
        assert_eq!(
            parts[2],
            layout
                .versions()
                .join("1.21")
                .join("1.21.jar")
                .to_str()
                .unwrap()
        );
        assert!(a.iter().any(|x| x.starts_with("-Djava.library.path=")
            && x.ends_with(&format!("{}natives", std::path::MAIN_SEPARATOR))));
        // Named, not created: `prepare` creates it.
        assert_eq!(p.cwd, layout.instance("main").unwrap().join(".minecraft"));
    }

    /// The Library's switches reach the game's command line: with „Wsparcie pada” off and „Gra w sieci LAN” on our jar
    /// is in the game and the plan tells it to bind no pad (`-Dplayergency.pad.off=true`, before the players' own
    /// args); with the pad on, or with no jar at all, the plan carries no such property.
    #[test]
    fn the_plan_tells_our_jar_the_pad_is_off() {
        for (pad, lan, prop) in [
            (true, true, false),
            (true, false, false),
            (false, true, true),
            (false, false, false),
        ] {
            let (_d, layout, mut cfg) = setup();
            cfg.minecraft = crate::pad::MINECRAFT.into();
            cfg.fabric_loader = Some(crate::pad::LOADER.into());
            cfg.extra_jvm_args = vec!["-Dextra=1".into()];
            crate::pad::set_globally_wanted(layout.root(), pad).unwrap();
            crate::pad::set_lan_wanted(layout.root(), lan).unwrap();
            let p = plan(
                &layout,
                &installed("rt/bin/java"),
                &cfg,
                &session(),
                &host(),
            )
            .unwrap();
            let a = plain(&p);
            let at = a.iter().position(|x| x == "-Dplayergency.pad.off=true");
            assert_eq!(at.is_some(), prop, "pad {pad} lan {lan}");
            if let Some(at) = at {
                let extra = a.iter().position(|x| x == "-Dextra=1").unwrap();
                assert!(at < extra, "before the player's own args");
            }
        }
    }

    #[test]
    fn hostile_library_path_is_refused() {
        let (_d, layout, cfg) = setup();
        let mut inst = installed("rt/bin/java");
        inst.version.libraries[0].rel_path = "../../etc/passwd".into();
        assert!(plan(&layout, &inst, &cfg, &session(), &host()).is_err());
    }

    #[test]
    fn no_nested_gamescope_in_gaming_mode() {
        let (_d, layout, mut cfg) = setup();
        cfg.gamescope.enabled = true;
        let mut h = host();
        h.gaming_mode = true;
        let p = plan(&layout, &installed("j"), &cfg, &session(), &h).unwrap();
        assert_eq!(p.program, PathBuf::from("/usr/bin/gamemoderun"));
        assert!(!plain(&p).contains(&"--".to_string()));
        assert_eq!(p.warnings, vec![LaunchWarning::NestedGamescopeSkipped]);
    }

    /// Single play in gaming mode opens at the screen's size, never at Minecraft's 854×480 (stretched by gamescope);
    /// not for the oldest versions' positional arguments, nor over a size the arguments already give.
    #[test]
    fn a_gaming_mode_game_opens_at_the_screens_size() {
        let named: Vec<String> = ["--version", "26.3", "--gameDir", "/g"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            gaming_window_args(Some((1920, 1080)), &named),
            ["--width", "1920", "--height", "1080"]
        );
        assert!(gaming_window_args(None, &named).is_empty());
        assert!(gaming_window_args(Some((0, 1080)), &named).is_empty());
        let old: Vec<String> = ["Steve", "token"].map(String::from).to_vec();
        assert!(gaming_window_args(Some((1280, 800)), &old).is_empty());
        let sized: Vec<String> = ["--gameDir", "/g", "--width", "640"]
            .map(String::from)
            .to_vec();
        assert!(gaming_window_args(Some((1280, 800)), &sized).is_empty());
    }

    /// „Rozdzielczość gry”: the plan of a gaming-mode game has the chosen size, the screen's own without a choice or
    /// with one the screen does not exceed; never a split player's plan, nor one outside gaming mode.
    #[test]
    fn full_screen_is_off_only_where_the_window_gets_a_size() {
        let args = |a: &[&str]| -> Vec<String> { a.iter().map(|s| s.to_string()).collect() };
        let modern = args(&["--gameDir", "/g"]);
        let tv = Some((1920, 1080));
        assert!(opens_as_window(tv, &modern));
        assert!(!opens_as_window(None, &modern));
        assert!(!opens_as_window(Some((0, 0)), &modern));
        assert!(!opens_as_window(
            tv,
            &args(&["Player", "-", "--gameDirectory"])
        ));
    }

    #[test]
    fn a_gaming_mode_game_opens_at_the_size_chosen_for_it() {
        let (_d, layout, cfg) = setup();
        let mut inst = installed("j");
        inst.version.game_args = ["--gameDir", "${game_directory}"]
            .map(String::from)
            .to_vec();
        let size = |gaming: bool, bare: bool, height: Option<u32>| -> Option<(String, String)> {
            let mut h = host();
            h.gaming_mode = gaming;
            let opts = PlanOpts {
                bare,
                game_height: height,
                ..PlanOpts::default()
            };
            let args = plain(&plan_in(&layout, &inst, &cfg, &session(), &h, &opts).unwrap());
            let of = |k: &str| Some(args[args.iter().position(|a| a == k)? + 1].clone());
            Some((of("--width")?, of("--height")?))
        };
        let px = |w: &str, h: &str| Some((w.to_string(), h.to_string()));
        set_gaming_screen(3840, 2160);
        assert_eq!(size(true, false, None), px("3840", "2160"));
        assert_eq!(size(true, false, Some(1440)), px("2560", "1440"));
        assert_eq!(size(true, false, Some(2160)), px("3840", "2160"));
        assert_eq!(size(true, true, Some(1440)), None);
        assert_eq!(size(false, false, Some(1440)), None);
        // The same choice on the Deck's own screen.
        set_gaming_screen(1280, 800);
        assert_eq!(size(true, false, Some(1440)), px("1280", "800"));
        assert_eq!(size(true, false, Some(600)), px("960", "600"));
        set_gaming_screen(0, 0);
    }

    #[test]
    fn gamescope_missing_warns() {
        let (_d, layout, mut cfg) = setup();
        cfg.gamescope.enabled = true;
        let mut h = host();
        h.gamescope = None;
        let p = plan(&layout, &installed("j"), &cfg, &session(), &h).unwrap();
        assert_eq!(p.program, PathBuf::from("/usr/bin/gamemoderun"));
        assert_eq!(p.warnings, vec![LaunchWarning::GamescopeMissing]);
    }

    /// The launcher's own starts (`PlanOpts::no_gamescope`): a file that still says `enabled = true` starts
    /// without gamescope and without a word about it, with gamescope there, without it and in gaming mode.
    #[test]
    fn no_gamescope_leaves_a_saved_gamescope_out_silently() {
        let (_d, layout, mut cfg) = setup();
        cfg.gamescope.enabled = true;
        cfg.gamescope.upscale = Some("fsr".into());
        let opts = PlanOpts {
            no_gamescope: true,
            ..PlanOpts::default()
        };
        let mut missing = host();
        missing.gamescope = None;
        let mut gaming = host();
        gaming.gaming_mode = true;
        for h in [host(), missing, gaming] {
            let p = plan_in(&layout, &installed("j"), &cfg, &session(), &h, &opts).unwrap();
            assert_eq!(p.program, PathBuf::from("/usr/bin/gamemoderun"));
            assert!(!plain(&p).iter().any(|a| a.contains("gamescope")));
            assert_eq!(p.warnings, vec![]);
        }
        // Without the switch the same file still starts under gamescope (the CLI).
        let p = plan(&layout, &installed("j"), &cfg, &session(), &host()).unwrap();
        assert_eq!(p.program, PathBuf::from("/usr/bin/gamescope"));
    }

    /// The game's own launch options (Zaawansowane): the allowed JVM arguments in, a refused one left out with a
    /// warning (a file written by hand), the variables as plain values, the wrapper right before java, neither in
    /// split; a wrapper not on the PATH warns and the game starts without it. Nothing of them is expanded.
    #[cfg(unix)]
    #[test]
    fn the_games_own_launch_options_apply_within_the_rules() {
        let (_d, layout, mut cfg) = setup();
        cfg.extra_jvm_args = vec![
            "-XX:+UseZGC".into(),
            "-javaagent:authlib-injector.jar=example.com".into(),
            "-Dx=${auth_access_token}".into(),
        ];
        cfg.env = [("MANGOHUD", "1"), ("JAVA_TOOL_OPTIONS", "-javaagent:x.jar")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        cfg.wrapper = vec!["nice".into(), "-n".into(), "5".into()];
        let inst = installed("rt/bin/java");
        let p = plan(&layout, &inst, &cfg, &session(), &host()).unwrap();
        let a = plain(&p);
        assert!(a.iter().any(|x| x == "-XX:+UseZGC"), "{a:?}");
        assert!(!a.iter().any(|x| x.contains("javaagent")), "{a:?}");
        assert!(!a.iter().any(|x| x.contains("auth_access_token")), "{a:?}");
        assert_eq!(p.user_env, vec![("MANGOHUD".to_string(), "1".to_string())]);
        assert_eq!(p.warnings, vec![LaunchWarning::OptionLeftOut]);
        // gamemoderun (the program), then the wrapper and its words, then java.
        let java = a.iter().position(|x| x.ends_with("rt/bin/java")).unwrap();
        assert!(a[java - 3].ends_with("/nice"), "{a:?}");
        assert_eq!(a[java - 2..java], ["-n", "5"]);
        assert!(a.iter().any(|x| x == "-Xmx8192M"));
        // Split: neither (a split player's chain is the launcher's own).
        let bare = PlanOpts {
            bare: true,
            ..PlanOpts::default()
        };
        let p = plan_in(&layout, &inst, &cfg, &session(), &host(), &bare).unwrap();
        assert!(!plain(&p).iter().any(|x| x.ends_with("/nice")));
        assert!(p.user_env.is_empty());
        // A known wrapper that is not installed here: the game starts without it.
        cfg.extra_jvm_args.clear();
        cfg.env.clear();
        let path = std::env::var_os("PATH");
        if crate::host::search_path(path.as_deref(), "pvkrun").is_none() {
            cfg.wrapper = vec!["pvkrun".into()];
            let p = plan(&layout, &inst, &cfg, &session(), &host()).unwrap();
            assert_eq!(p.warnings, vec![LaunchWarning::WrapperMissing]);
            assert!(!plain(&p).iter().any(|x| x.contains("pvkrun")));
        }
        // One that runs the game as root, a shell, `env` (past the variable rules) or a known wrapper handed a
        // second program never runs (a file written by hand: the page refuses them by name).
        for words in [
            &["sudo", "sh"][..],
            &["sh", "-c"],
            &["env", "LD_PRELOAD=/tmp/x.so"],
            &["nice", "env", "JAVA_TOOL_OPTIONS=-javaagent:x.jar"],
        ] {
            cfg.wrapper = words.iter().map(|w| w.to_string()).collect();
            let p = plan(&layout, &inst, &cfg, &session(), &host()).unwrap();
            let a = plain(&p);
            assert!(
                !a.iter().any(|x| x.contains("sudo")
                    || x.ends_with("/sh")
                    || x.contains("env")
                    || x.contains("LD_PRELOAD")),
                "{words:?}: {a:?}"
            );
            assert_eq!(p.warnings, vec![LaunchWarning::OptionLeftOut], "{words:?}");
        }
    }

    /// „MangoHud”: around java, inside gamescope and gamemoderun; nothing when it is off, not installed, in
    /// Steam's gaming mode or in split.
    #[test]
    fn mangohud_wraps_java_where_it_applies() {
        let (_d, layout, mut cfg) = setup();
        cfg.gamescope.enabled = true;
        let mut h = host();
        h.mangohud = Some("/usr/bin/mangohud".into());
        let on = PlanOpts {
            mangohud: true,
            ..PlanOpts::default()
        };
        let p = plan_in(
            &layout,
            &installed("rt/bin/java"),
            &cfg,
            &session(),
            &h,
            &on,
        )
        .unwrap();
        let a = plain(&p);
        let gm = a.iter().position(|x| x == "/usr/bin/gamemoderun").unwrap();
        assert_eq!(a[gm + 1], "/usr/bin/mangohud");
        assert_eq!(a[gm + 2], "--dlsym");
        assert!(
            Path::new(&a[gm + 3]).ends_with(Path::new("rt").join("bin").join("java")),
            "{a:?}"
        );
        assert_eq!(p.program, PathBuf::from("/usr/bin/gamescope"));
        let without = |h: &HostInfo, o: &PlanOpts| {
            let p = plan_in(&layout, &installed("rt/bin/java"), &cfg, &session(), h, o).unwrap();
            !plain(&p).iter().any(|x| x.contains("mangohud"))
        };
        assert!(without(&h, &PlanOpts::default()));
        let mut gaming = h.clone();
        gaming.gaming_mode = true;
        assert!(without(&gaming, &on));
        assert!(without(
            &h,
            &PlanOpts {
                bare: true,
                ..on.clone()
            }
        ));
        let mut absent = h.clone();
        absent.mangohud = None;
        assert!(without(&absent, &on));
    }

    #[cfg(unix)]
    /// The instance's chosen Java is checked before the start: one that runs and fits is used, one that is too
    /// old or does not run stops the start with a reason.
    #[test]
    fn a_chosen_java_is_checked_against_the_game() {
        use crate::os::fs::PermissionsExt as _;
        let (d, _layout, mut cfg) = setup();
        let inst = installed("rt/bin/java");
        let need = inst.version.java.major_version;
        let fake = |name: &str, major: u32| {
            let p = d.path().join(name);
            std::fs::write(
                &p,
                format!("#!/bin/sh\necho 'openjdk version \"{major}.0.1\"' >&2\n"),
            )
            .unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        assert_eq!(
            chosen_java(&inst, &cfg, &PlanOpts::default()).unwrap().java,
            None
        );
        cfg.java_path = Some(fake("good", need.max(9)));
        let ok = chosen_java(&inst, &cfg, &PlanOpts::default()).unwrap();
        assert_eq!(ok.java, cfg.java_path);
        if need > 8 {
            cfg.java_path = Some(fake("old", need - 1));
            assert!(chosen_java(&inst, &cfg, &PlanOpts::default()).is_err());
        }
        cfg.java_path = Some(d.path().join("missing"));
        assert!(chosen_java(&inst, &cfg, &PlanOpts::default()).is_err());
    }

    /// A Java the player chose replaces the runtime's path; without one the marker's is used.
    #[test]
    fn a_chosen_java_is_used_as_passed() {
        let (_d, layout, cfg) = setup();
        let mut h = host();
        h.gamemoderun = None;
        let o = PlanOpts {
            java: Some("/usr/lib/jvm/java-21/bin/java".into()),
            ..PlanOpts::default()
        };
        let p = plan_in(&layout, &installed("rt/bin/java"), &cfg, &session(), &h, &o).unwrap();
        assert_eq!(p.program, PathBuf::from("/usr/lib/jvm/java-21/bin/java"));
        let p = plan(&layout, &installed("rt/bin/java"), &cfg, &session(), &h).unwrap();
        assert!(p.program.ends_with("rt/bin/java"));
    }

    #[test]
    fn gamemode_absent_is_fine() {
        let (_d, layout, mut cfg) = setup();
        let mut h = host();
        h.gamemoderun = None;
        let p = plan(&layout, &installed("j"), &cfg, &session(), &h).unwrap();
        assert_eq!(p.program, layout.runtimes().join("j"));
        cfg.gamemode = GameModePref::Off;
        let p = plan(&layout, &installed("j"), &cfg, &session(), &host()).unwrap();
        assert_eq!(p.program, layout.runtimes().join("j"));
    }

    #[test]
    fn plan_debug_hides_token() {
        let (_d, layout, cfg) = setup();
        let p = plan(&layout, &installed("j"), &cfg, &session(), &host()).unwrap();
        let dbg = format!("{p:?}");
        assert!(!dbg.contains(TOKEN));
        assert!(dbg.contains("***"));
        assert!(p.args.iter().any(|a| matches!(a, Arg::Secret(_))));
    }

    #[test]
    fn embedded_token_makes_whole_arg_secret() {
        let (_d, layout, cfg) = setup();
        let mut inst = installed("j");
        inst.version.game_args = vec!["--accessToken=${auth_access_token}".into()];
        let p = plan(&layout, &inst, &cfg, &session(), &host()).unwrap();
        let Some(Arg::Secret(s)) = p.args.last() else {
            panic!("not secret")
        };
        assert_eq!(s.expose(), format!("--accessToken={TOKEN}"));
        assert!(!format!("{p:?}").contains(TOKEN));
    }

    /// S6.7 finding 7: the JVM's crash file goes to the launcher's folder, a JVM option before the main class.
    #[test]
    fn the_crash_file_goes_where_the_launcher_says() {
        let (_d, layout, cfg) = setup();
        let p = plan(&layout, &installed("j"), &cfg, &session(), &host()).unwrap();
        assert!(!plain(&p).iter().any(|a| a.starts_with("-XX:ErrorFile")));
        let o = PlanOpts {
            crash_dir: Some(PathBuf::from("/run/user/1000/playergency-crash")),
            ..PlanOpts::default()
        };
        let p = plan_in(&layout, &installed("j"), &cfg, &session(), &host(), &o).unwrap();
        let a = plain(&p);
        let at = (a.iter())
            .position(|x| x == "-XX:ErrorFile=/run/user/1000/playergency-crash/hs_err_pid%p.log")
            .expect("ErrorFile");
        let main = a.iter().position(|x| {
            !x.starts_with('-') && x.contains('.') && !x.contains('/') && !x.contains('\\')
        });
        assert!(main.is_none_or(|m| at < m), "{a:?}");
    }

    /// TV PC: two split players unpacking LWJGL into one folder at once crashed the later one.
    #[test]
    fn a_split_player_beside_player_1_has_its_own_natives_folder() {
        let (_d, layout, cfg) = setup();
        let natives_arg = |o: &PlanOpts| {
            let p = plan_in(&layout, &installed("j"), &cfg, &session(), &host(), o).unwrap();
            plain(&p)
                .into_iter()
                .find(|a| a.starts_with("-Djava.library.path="))
                .unwrap()
        };
        let inst = layout.instance("main").unwrap();
        let primary = PlanOpts {
            game_dir: Some(inst.join(".minecraft")),
            ..PlanOpts::default()
        };
        let other = PlanOpts {
            game_dir: Some(inst.join("players").join("abc")),
            ..PlanOpts::default()
        };
        let base = format!("-Djava.library.path={}", inst.join("natives").display());
        assert_eq!(natives_arg(&PlanOpts::default()), base);
        assert_eq!(natives_arg(&primary), base);
        assert_eq!(
            natives_arg(&other),
            format!(
                "-Djava.library.path={}",
                inst.join("natives").join("players").join("abc").display()
            ),
            "player 2's natives"
        );
    }

    #[test]
    fn heap_from_config_or_host() {
        let (_d, layout, mut cfg) = setup();
        let mut h = host();
        h.total_ram_mb = 8_192;
        let p = plan(&layout, &installed("j"), &cfg, &session(), &h).unwrap();
        let a = plain(&p);
        assert!(a.contains(&"-Xmx2560M".to_string()));
        assert!(a.contains(&"-Xms2048M".to_string()));
        cfg.java_heap_mb = Some(1024);
        let p = plan(&layout, &installed("j"), &cfg, &session(), &h).unwrap();
        let a = plain(&p);
        assert!(a.contains(&"-Xmx1024M".to_string()));
        assert!(a.contains(&"-Xms1024M".to_string()));
        // A pack's floor (16 GB machine) only where the player set no heap; the split table's heap wins.
        h.total_ram_mb = 16_384;
        let floor = PlanOpts {
            heap_floor_mb: Some(12_288),
            ..PlanOpts::default()
        };
        let xmx = |cfg: &InstanceConfig, o: &PlanOpts| {
            let p = plan_in(&layout, &installed("j"), cfg, &session(), &h, o).unwrap();
            plain(&p)
                .into_iter()
                .find(|a| a.starts_with("-Xmx"))
                .unwrap()
        };
        assert_eq!(xmx(&cfg, &floor), "-Xmx1024M");
        cfg.java_heap_mb = None;
        assert_eq!(xmx(&cfg, &floor), "-Xmx12288M");
        assert_eq!(xmx(&cfg, &PlanOpts::default()), "-Xmx8192M");
        let split = PlanOpts {
            heap_mb: Some(3072),
            ..floor.clone()
        };
        assert_eq!(xmx(&cfg, &split), "-Xmx3072M");
    }

    #[test]
    fn redact_replaces_every_occurrence() {
        let a = Secret::new("abc");
        let b = Secret::new("");
        let c = Secret::new("xyz");
        assert_eq!(
            redact("abc and abc, xyz!", &[&a, &b, &c]),
            "*** and ***, ***!"
        );
        assert_eq!(redact("nothing", &[&b]), "nothing");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_with_fake_java_records_args_and_redacts_log() {
        use crate::os::fs::PermissionsExt;
        let (dir, layout, cfg) = setup();
        std::fs::create_dir_all(layout.runtimes()).unwrap();
        let java = layout.runtimes().join("java");
        std::fs::write(
            &java,
            "#!/bin/sh\necho \"args: $@\"\necho \"leak $5 end\"\nprintf 'bad \\377 bytes\\n'\necho err-line >&2\nprintf 'tail %s' \"$5\"\nexit 3\n",
        )
        .unwrap();
        std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut host = host();
        host.gamemoderun = None;
        let mut inst = installed("java");
        inst.version.jvm_args = vec![];
        inst.version.game_args = vec!["${auth_access_token}".into()];
        let s = session();
        let p = plan(&layout, &inst, &cfg, &s, &host).unwrap();
        let log = dir.path().join("logs/main-1.log");
        // `prepare` creates the game folder; `plan` never touches the disk.
        std::fs::create_dir_all(&p.cwd).unwrap();
        let status = spawn(p, &log, &[s.access_token()]).await.unwrap();
        assert_eq!(status.code(), Some(3));
        let text = String::from_utf8_lossy(&std::fs::read(&log).unwrap()).into_owned();
        assert!(!text.contains(TOKEN));
        assert!(text.contains("***"));
        assert!(text.contains("net.minecraft.client.main.Main"));
        assert!(text.contains("err-line"));
        assert!(text.contains("tail ***"));
        crate::testing::assert_mode(&log, 0o600);
    }

    fn feed(r: &mut LineRedactor, data: &[u8], step: usize) -> Vec<String> {
        let mut out = Vec::new();
        for c in data.chunks(step) {
            out.extend(r.push(c));
        }
        out.extend(r.finish());
        out
    }

    #[test]
    fn long_lines_are_flushed_in_pieces_without_leaking_a_split_secret() {
        let secret = "SECRETTOKEN".to_string();
        for pad in 0..24 {
            for step in [1, 3, 7, 64] {
                let mut data = vec![b'a'; pad];
                data.extend_from_slice(secret.as_bytes());
                data.extend(vec![b'b'; 40]);
                data.extend_from_slice(secret.as_bytes());
                let mut r = LineRedactor::new(&[secret.clone(), "x".into()], 16);
                let out = feed(&mut r, &data, step);
                let all = out.concat();
                assert!(!all.contains("SECRE"), "pad {pad} step {step}: {all}");
                assert!(!all.contains("ETTOKEN"), "pad {pad} step {step}: {all}");
                assert_eq!(all.matches("***").count(), 2, "{all}");
                assert!(all.ends_with('\n'));
            }
        }
        // Without a secret in it, a long line goes out in pieces of at most the cap.
        let mut r = LineRedactor::new(&[secret], 16);
        let out = feed(&mut r, &[b'a'; 100], 1);
        assert!(out.len() >= 6, "{out:?}");
        assert!(out.iter().all(|p| p.len() <= 16), "{out:?}");
        assert_eq!(out.concat(), format!("{}\n", "a".repeat(100)));
    }

    #[test]
    fn line_redactor_keeps_lines_and_a_last_line_without_newline() {
        let mut r = LineRedactor::new(&["tok".into()], LINE_CAP);
        let out = feed(&mut r, b"one tok\r\ntwo\nthree tok", 2);
        assert_eq!(out, ["one ***\n", "two\n", "three ***\n"]);
        let mut r = LineRedactor::new(&[], 4);
        assert_eq!(feed(&mut r, b"abcdefghij", 10).concat(), "abcdefghij\n");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_redacts_token_after_a_very_long_line() {
        use crate::os::fs::PermissionsExt;
        let (dir, layout, cfg) = setup();
        std::fs::create_dir_all(layout.runtimes()).unwrap();
        let java = layout.runtimes().join("java");
        std::fs::write(
            &java,
            "#!/bin/sh\nhead -c 70000 /dev/zero | tr '\\0' a\nprintf '%s' \"$5\"\nhead -c 70000 /dev/zero | tr '\\0' b\nprintf '%s\\n' \"$5\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut inst = installed("java");
        inst.version.jvm_args = vec![];
        inst.version.game_args = vec!["${auth_access_token}".into()];
        let mut h = host();
        h.gamemoderun = None;
        let p = plan(&layout, &inst, &cfg, &session(), &h).unwrap();
        let log = dir.path().join("logs/long.log");
        // `prepare` creates the game folder; `plan` never touches the disk.
        std::fs::create_dir_all(&p.cwd).unwrap();
        spawn(p, &log, &[]).await.unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(!text.contains(TOKEN));
        assert!(!text.contains(&TOKEN[..TOKEN.len() - 1]));
        assert!(!text.contains(&TOKEN[1..]));
        assert_eq!(text.matches("***").count(), 2);
        assert_eq!(text.bytes().filter(|&b| b == b'a').count(), 70000);
    }

    #[test]
    fn java_outside_runtimes_is_refused() {
        let (_d, layout, cfg) = setup();
        let abs = layout.runtimes().join("rt/bin/java");
        for bad in [
            "/bin/sh",
            "../../evil",
            "",
            "rt/../../../bin/sh",
            abs.to_str().unwrap(),
        ] {
            let r = plan(&layout, &installed(bad), &cfg, &session(), &host());
            assert!(r.is_err(), "{bad}");
        }
    }

    #[test]
    fn colon_in_library_path_is_refused() {
        let (_d, layout, cfg) = setup();
        let mut inst = installed("j");
        inst.version.libraries[0].rel_path = "a:b.jar".into();
        assert!(plan(&layout, &inst, &cfg, &session(), &host()).is_err());
        for bad in ["1.21/1:21.jar", "1.21/x\n.jar"] {
            let mut inst = installed("j");
            inst.version.client.rel_path = bad.into();
            let e = plan(&layout, &inst, &cfg, &session(), &host()).unwrap_err();
            assert!(matches!(e, Error::BadData(_)), "{bad:?}: {e:?}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn log_is_never_overwritten_or_followed() {
        let (dir, layout, cfg) = setup();
        let p = || plan(&layout, &installed("j"), &cfg, &session(), &host()).unwrap();
        let existing = dir.path().join("exists.log");
        std::fs::write(&existing, "old").unwrap();
        assert!(spawn(p(), &existing, &[]).await.is_err());
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "old");
        let link = dir.path().join("link.log");
        std::os::unix::fs::symlink(dir.path().join("target.log"), &link).unwrap();
        assert!(spawn(p(), &link, &[]).await.is_err());
        assert!(!dir.path().join("target.log").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_redacts_plan_secrets_without_caller_list() {
        use crate::os::fs::PermissionsExt;
        let (dir, layout, cfg) = setup();
        std::fs::create_dir_all(layout.runtimes()).unwrap();
        let java = layout.runtimes().join("java");
        std::fs::write(
            &java,
            "#!/bin/sh\necho \"leak $5\"\nprintf 'tail %s' \"$5\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut inst = installed("java");
        inst.version.jvm_args = vec![];
        inst.version.game_args = vec!["${auth_access_token}".into()];
        let mut h = host();
        h.gamemoderun = None;
        let p = plan(&layout, &inst, &cfg, &session(), &h).unwrap();
        let log = dir.path().join("logs/x.log");
        // `prepare` creates the game folder; `plan` never touches the disk.
        std::fs::create_dir_all(&p.cwd).unwrap();
        spawn(p, &log, &[]).await.unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(!text.contains(TOKEN));
        assert!(text.contains("leak ***"));
        assert!(text.contains("tail ***"));
    }

    /// Every path under `root`, recursively.
    fn tree(root: &Path) -> Vec<PathBuf> {
        let mut out = vec![root.to_path_buf()];
        if let Ok(rd) = std::fs::read_dir(root) {
            for e in rd.flatten() {
                out.extend(tree(&e.path()));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn plan_has_no_side_effects() {
        let (dir, layout, mut cfg) = setup();
        cfg.gamescope.enabled = true;
        let before = tree(dir.path());
        let p = plan(
            &layout,
            &installed("rt/bin/java"),
            &cfg,
            &session(),
            &host(),
        )
        .unwrap();
        assert_eq!(tree(dir.path()), before);
        assert!(!p.cwd.exists());
    }

    #[test]
    fn warnings_display_in_english() {
        assert_eq!(
            LaunchWarning::NestedGamescopeSkipped.to_string(),
            "nested gamescope skipped in gaming mode"
        );
        assert_eq!(
            LaunchWarning::GamescopeMissing.to_string(),
            "gamescope requested but not installed"
        );
    }

    fn script(dir: &Path, body: &str) -> LaunchPlan {
        LaunchPlan {
            program: "/bin/sh".into(),
            args: vec![Arg::Plain("-c".into()), Arg::Plain(body.into())],
            cwd: dir.into(),
            warnings: vec![],
            env: Vec::new(),
            redact: Vec::new(),
            user_env: Vec::new(),
        }
    }

    /// A game for this host: `/bin/sh -c sh` on unix; elsewhere the fake game (`examples/fake_game.rs`) copied into
    /// `dir` with the commands `win`.
    fn game(dir: &Path, sh: &str, win: &str) -> LaunchPlan {
        if cfg!(unix) {
            return script(dir, sh);
        }
        let exe = dir.join("fake.exe");
        crate::testing::write_fake_program(&exe, b"", win);
        LaunchPlan {
            program: exe,
            args: Vec::new(),
            cwd: dir.into(),
            warnings: vec![],
            env: Vec::new(),
            redact: Vec::new(),
            user_env: Vec::new(),
        }
    }

    /// A plan's environment reaches the game (never its argv), and neither the values nor the extra redacted ones
    /// reach the log, however the game prints them.
    #[tokio::test]
    async fn plan_env_reaches_the_game_and_never_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("logs/x.log");
        let mut p = game(
            dir.path(),
            "echo \"env=$PGL_JOIN\"; echo \"key=${PGL_JOIN#*:}\"; tr '\\0' ' ' < /proc/$$/cmdline; echo",
            "out env=$ENV{PGL_JOIN}\nout key=$ENV{PGL_JOIN}\nout $@",
        );
        p.env.push((
            "PGL_JOIN".into(),
            Secret::new("41234:0123abcd0123abcd".to_string()),
        ));
        p.redact.push(Secret::new("0123abcd0123abcd".to_string()));
        let status = spawn(p, &log, &[]).await.unwrap();
        assert!(status.success());
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(!text.contains("0123abcd"), "{text}");
        assert!(text.contains("env=") && text.contains("key=***"), "{text}");
        assert!(
            !text.contains("env=\n"),
            "the game got the variable: {text}"
        );
    }

    /// The game's own variables reach it as plain values (not redacted: a `MANGOHUD=1` must not blank every „1”), and
    /// the launcher's own variable of the same name wins.
    #[tokio::test]
    async fn the_games_own_variables_reach_it_and_the_launchers_win() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("logs/x.log");
        let mut p = game(
            dir.path(),
            "echo \"own=$PGL_OWN_TEST join=$PGL_JOIN\"",
            "out own=$ENV{PGL_OWN_TEST} join=$ENV{PGL_JOIN}",
        );
        p.user_env.push(("PGL_OWN_TEST".into(), "1".into()));
        p.user_env.push(("PGL_JOIN".into(), "players".into()));
        p.env
            .push(("PGL_JOIN".into(), Secret::new("41234:abcdef".to_string())));
        assert!(spawn(p, &log, &[]).await.unwrap().success());
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("own=1 join=***"), "{text}");
    }

    /// The log on disk has a repeated line once, with its count; `watch` still gets every line (`logcap`).
    #[tokio::test]
    async fn a_game_that_repeats_itself_leaves_a_short_log() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("logs/x.log");
        let p = game(
            dir.path(),
            "echo start; i=0; while [ $i -lt 500 ]; do echo 'Failed to poll device (19)'; i=$((i+1)); done; \
             echo end; echo end",
            "out start\nrepeat 500 Failed to poll device (19)\nout end\nout end",
        );
        let mut seen = 0;
        spawn_in_group_watching(
            p,
            &log,
            &[],
            &Stop::new(),
            Duration::from_secs(5),
            &mut |_| {
                seen += 1;
            },
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "start\nFailed to poll device (19)\n(repeated 499 times)\nend\nend\n"
        );
        assert_eq!(seen, 503);
    }

    /// Waits for a file the script writes (it tells the test the script is running), by the clock: a loaded
    /// host stretches a count of polls, never these 30 s.
    async fn wait_for(path: impl AsRef<Path>) -> String {
        let path = path.as_ref();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while std::time::Instant::now() < deadline {
            if let Ok(text) = std::fs::read_to_string(path)
                && text.ends_with('\n')
            {
                return text;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{} never appeared", path.display());
    }

    /// Waits until `pid` runs `comm` (its `exec` is done), by the clock like [`wait_for`]. A shell writes `$!` before
    /// the background child has exec'd; until then the child is a copy of the shell, and a signal the shell traps
    /// that arrives in that window is lost when the child resets its traps for the `exec` (bash), so the child then
    /// outlives the stop and holds the game's output open.
    #[cfg(target_os = "linux")]
    async fn wait_for_exec(pid_file: impl AsRef<Path>, comm: &str) {
        let pid = wait_for(pid_file).await;
        let path = format!("/proc/{}/comm", pid.trim());
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while std::time::Instant::now() < deadline {
            if std::fs::read_to_string(&path).is_ok_and(|c| c.trim_end() == comm) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("{path} never read {comm}");
    }

    /// The game exits by itself on the group's TERM, and the call returns on that exit, not at the grace. The
    /// grace is long so that no load can stretch the stop past it: a result before the grace ran out, with the
    /// game's own exit code, is the proof (the AMD test machine at load 14: the old 5 s bound read 10 s because the
    /// wrapper's `sleep` was still a forked shell when the TERM came, missed it and held the output open until the
    /// kill; the readiness now waits for its `exec`).
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn stop_asks_the_whole_group_first() {
        const GRACE: Duration = Duration::from_secs(120);
        let dir = tempfile::tempdir().unwrap();
        // The game and a child of it (as a wrapper would have); both trap TERM and say so in a file, the
        // game exits by itself after it. The child's own child (`sleep`) is running before the stop is asked.
        let plan = script(
            dir.path(),
            "trap 'echo asked > asked; exit 7' TERM; \
             (trap 'echo got > childgot; exit 0' TERM; sleep 60 & echo $! > sleep; echo up > childup; wait) & \
             echo $! > child; echo $$ > up; wait",
        );
        let stop = Stop::new();
        let log = dir.path().join("game.log");
        let run = spawn_in_group(plan, &log, &[], &stop, GRACE);
        tokio::pin!(run);
        tokio::select! {
            r = &mut run => panic!("exited by itself: {r:?}"),
            _ = async {
                wait_for(dir.path().join("up")).await;
                wait_for(dir.path().join("childup")).await;
                wait_for_exec(dir.path().join("sleep"), "sleep").await;
            } => {}
        }
        let started = std::time::Instant::now();
        stop.request();
        assert!(stop.is_requested());
        let status = run.await.unwrap();
        assert_eq!(status.code(), Some(7), "its own exit, not a kill");
        let took = started.elapsed();
        assert!(took < GRACE, "waited out the grace: {took:?}");
        assert_eq!(wait_for(&dir.path().join("asked")).await, "asked\n");
        // The wrapper's child was in the group and was asked too (not killed): it says so itself.
        assert_eq!(wait_for(&dir.path().join("childgot")).await, "got\n");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stop_kills_a_game_that_ignores_the_request_after_the_grace() {
        use std::os::unix::process::ExitStatusExt;
        let dir = tempfile::tempdir().unwrap();
        let plan = script(dir.path(), "trap '' TERM; echo $$ > up; sleep 60");
        let stop = Stop::new();
        let log = dir.path().join("game.log");
        let run = spawn_in_group(plan, &log, &[], &stop, Duration::from_millis(300));
        tokio::pin!(run);
        tokio::select! {
            r = &mut run => panic!("exited by itself: {r:?}"),
            _ = wait_for(dir.path().join("up")) => {}
        }
        let started = std::time::Instant::now();
        stop.request();
        let status = run.await.unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        // Not before the grace (strict); the upper bound only says it did not hang (the kill itself is proved by
        // the signal), so a loaded host cannot break it.
        let took = started.elapsed();
        assert!(
            (Duration::from_millis(300)..Duration::from_secs(60)).contains(&took),
            "{took:?}"
        );
    }

    /// Windows: the ask is `taskkill /T` (WM_CLOSE to the tree's windows); a game without a window
    /// cannot be asked, so it is ended at the grace. (A real game's window closing on the ask: the split run.)
    #[cfg(windows)]
    #[tokio::test]
    async fn stop_ends_a_windowless_game_at_the_grace() {
        let dir = tempfile::tempdir().unwrap();
        let plan = game(dir.path(), "", "write up $$\nwait");
        let stop = Stop::new();
        let log = dir.path().join("game.log");
        let run = spawn_in_group(plan, &log, &[], &stop, Duration::from_millis(300));
        tokio::pin!(run);
        tokio::select! {
            r = &mut run => panic!("exited by itself: {r:?}"),
            _ = wait_for(dir.path().join("up")) => {}
        }
        let started = std::time::Instant::now();
        stop.request();
        let status = run.await.unwrap();
        assert!(!status.success());
        let took = started.elapsed();
        assert!(
            (Duration::from_millis(300)..Duration::from_secs(60)).contains(&took),
            "{took:?}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_a_group_spawn_asks_the_game_to_close() {
        let dir = tempfile::tempdir().unwrap();
        let plan = script(
            dir.path(),
            "trap 'echo asked > asked; exit 0' TERM; echo $$ > up; sleep 60 & wait",
        );
        let stop = Stop::new();
        let log = dir.path().join("game.log");
        {
            let run = spawn_in_group(plan, &log, &[], &stop, STOP_GRACE);
            tokio::pin!(run);
            tokio::select! {
                r = &mut run => panic!("exited by itself: {r:?}"),
                _ = wait_for(dir.path().join("up")) => {}
            }
        }
        assert_eq!(wait_for(&dir.path().join("asked")).await, "asked\n");
    }

    #[cfg(unix)]
    /// The player's own stop asks for a shorter grace than the game was started with: the kill comes after that
    /// one, not the start's.
    #[tokio::test]
    async fn a_stop_within_a_shorter_grace_kills_after_that_grace() {
        use std::os::unix::process::ExitStatusExt;
        let dir = tempfile::tempdir().unwrap();
        let plan = script(dir.path(), "trap '' TERM; echo $$ > up; sleep 60");
        let stop = Stop::new();
        assert_eq!(stop.grace(), None);
        let log = dir.path().join("game.log");
        let run = spawn_in_group(plan, &log, &[], &stop, Duration::from_secs(3600));
        tokio::pin!(run);
        tokio::select! {
            r = &mut run => panic!("exited by itself: {r:?}"),
            _ = wait_for(dir.path().join("up")) => {}
        }
        let started = std::time::Instant::now();
        stop.request_within(Duration::from_millis(300));
        // A later, longer request does not make it longer.
        stop.request_within(Duration::from_secs(30));
        assert_eq!(stop.grace(), Some(Duration::from_millis(300)));
        let status = run.await.unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        let took = started.elapsed();
        // Not before the asked grace; far from the start's hour, which no load stretches it to.
        assert!(
            (Duration::from_millis(300)..Duration::from_secs(600)).contains(&took),
            "{took:?}"
        );
    }

    /// A group whose members are all zombies is over (nothing reaps them where PID 1 waits for no one); a member in any
    /// other state keeps it alive; names with spaces and parentheses are read whole; an unreadable root says nothing.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_group_of_zombies_is_over() {
        let root = tempfile::tempdir().unwrap();
        let proc_entry = |pid: &str, stat: &str| {
            std::fs::create_dir_all(root.path().join(pid)).unwrap();
            std::fs::write(root.path().join(pid).join("stat"), stat).unwrap();
        };
        proc_entry("1", "1 (sleep) S 0 1 1 0 -1");
        proc_entry("700", "700 (java) Z 1 700 700 0 -1");
        proc_entry("701", "701 (a (b) c) Z 1 700 700 0 -1");
        std::fs::create_dir_all(root.path().join("self")).unwrap();
        assert_eq!(group_has_live_member(root.path(), 700), Some(false));
        proc_entry("702", "702 (a (b) c) S 1 700 700 0 -1");
        assert_eq!(group_has_live_member(root.path(), 700), Some(true));
        assert_eq!(group_has_live_member(root.path(), 1), Some(true));
        assert_eq!(group_has_live_member(root.path(), 9), Some(false));
        assert_eq!(group_has_live_member(&root.path().join("none"), 700), None);
        assert_eq!(stat_state_and_group("12 (x) R 1 34 34"), Some(('R', 34)));
        assert_eq!(stat_state_and_group("garbage"), None);
    }

    /// A game whose helper outlives it (started in its group, its output elsewhere, as a pack's crash watcher's own
    /// JVM is): the call returns only once the helper has ended too, so the tile never says ready while anything the
    /// game started still runs. A helper that never ends is waited for at most the bound, and left alone.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_game_is_over_when_its_group_is() {
        use std::os::unix::process::CommandExt as _;
        let dir = tempfile::tempdir().unwrap();
        let stop = Stop::new();
        let log = dir.path().join("game.log");
        let started = std::time::Instant::now();
        let status = spawn_in_group(
            script(
                dir.path(),
                "(sleep 1.5; echo done > helper) </dev/null >/dev/null 2>&1 & echo bye; exit 0",
            ),
            &log,
            &[],
            &stop,
            STOP_GRACE,
        )
        .await
        .unwrap();
        assert_eq!(status.code(), Some(0));
        assert!(
            started.elapsed() >= Duration::from_millis(1400),
            "returned before the helper ended: {:?}",
            started.elapsed()
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("helper")).unwrap(),
            "done\n"
        );

        // The bound: a group that outlives it is answered `false` then, untouched.
        let mut child = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "(sleep 30) </dev/null >/dev/null 2>&1 & echo $! > helper2; exit 0",
            ])
            .current_dir(dir.path())
            .process_group(0)
            .spawn()
            .unwrap();
        let pgid = child.id();
        child.wait().unwrap();
        let started = std::time::Instant::now();
        assert!(!group_ended(Some(pgid), Duration::from_millis(300)).await);
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert!(group_alive(pgid as i32), "left alone");
        signal_group(Some(pgid), rustix::process::Signal::KILL);
        assert!(group_ended(Some(pgid), Duration::from_secs(10)).await);
        assert!(group_ended(None, Duration::from_secs(10)).await);
    }

    /// Windows: a game whose helper outlives it, started through a process that has ended before it (as a pack
    /// mod's watcher JVM may be) and holding none of the game's output (started by the shell, no handles inherited): the
    /// call returns only once the helper has ended too. A helper that never ends is waited for at most the bound, and
    /// left alone.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_game_is_over_when_its_job_is() {
        let dir = tempfile::tempdir().unwrap();
        // PowerShell's Start-Process: the shell's start, so the helper inherits no handle of the game's.
        let helper = |sleep_ms: u32, out: &str| {
            format!(
                "Start-Process -WindowStyle Hidden -WorkingDirectory '{}' -FilePath powershell.exe -ArgumentList \
                 '-NoProfile','-Command','Set-Content {out}.pid $PID; Start-Sleep -Milliseconds {sleep_ms}; \
                 Set-Content {out} done'",
                dir.path().display()
            )
        };
        let plan = LaunchPlan {
            program: "powershell.exe".into(),
            args: [
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &helper(3000, "helper"),
            ]
            .into_iter()
            .map(|a| Arg::Plain(a.to_string()))
            .collect(),
            cwd: dir.path().into(),
            warnings: vec![],
            env: Vec::new(),
            redact: Vec::new(),
            user_env: Vec::new(),
        };
        let stop = Stop::new();
        let log = dir.path().join("game.log");
        let status = spawn_in_group(plan, &log, &[], &stop, STOP_GRACE)
            .await
            .unwrap();
        assert_eq!(status.code(), Some(0));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("helper"))
                .map(|t| t.trim().to_string())
                .unwrap_or_default(),
            "done",
            "returned before the helper ended"
        );

        // The bound: a job that outlives it is answered `false` then, untouched.
        let mut child = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &helper(60_000, "helper2"),
            ])
            .spawn()
            .unwrap();
        let job = GameJob::of(std::os::windows::io::AsRawHandle::as_raw_handle(&child)).unwrap();
        assert!(child.wait().unwrap().success());
        let pid = wait_for(dir.path().join("helper2.pid")).await;
        let started = std::time::Instant::now();
        assert!(!until_over(|| job.alive(), Duration::from_millis(300)).await);
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert!(job.alive(), "left alone");
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/PID", pid.trim()])
            .output();
        assert!(until_over(|| job.alive(), Duration::from_secs(10)).await);
        assert!(!dir.path().join("helper2").exists());
    }

    #[tokio::test]
    async fn a_game_that_exits_by_itself_is_not_signalled() {
        let dir = tempfile::tempdir().unwrap();
        let stop = Stop::new();
        let log = dir.path().join("game.log");
        let status = spawn_in_group(
            game(dir.path(), "echo hi; exit 4", "out hi\nexit 4"),
            &log,
            &[],
            &stop,
            STOP_GRACE,
        )
        .await
        .unwrap();
        assert_eq!(status.code(), Some(4));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "hi\n");
    }

    #[test]
    fn log_path_formats_utc() {
        let layout = Layout::new("/r");
        assert_eq!(
            log_path(&layout, "main", UNIX_EPOCH).unwrap(),
            PathBuf::from("/r/logs/main-19700101-000000.log")
        );
        // 13:45:09 UTC
        let t = UNIX_EPOCH + Duration::from_secs(1_709_214_309);
        assert_eq!(timestamp(t), "20240229-134509");
        assert_eq!(
            log_path(&layout, "fab", t).unwrap(),
            PathBuf::from("/r/logs/fab-20240229-134509.log")
        );
    }

    /// The instance name becomes part of a file name: one that could leave `logs/` or pass
    /// for an option is refused before anything is written.
    #[test]
    fn log_path_refuses_a_name_that_is_not_one_file_name() {
        let layout = Layout::new("/r");
        for bad in ["", ".", "..", "../x", "a/b", "a\\b", "-rf", "a:b", "a\nb"] {
            assert!(log_path(&layout, bad, UNIX_EPOCH).is_err(), "{bad:?}");
        }
    }

    /// `scripts/arm64-check.sh` (qemu-user on an x86_64 box): starts an already installed instance in `PGL_HOME` with
    /// a made-up session through the real plan, and prints how far the game got. No display and no real sign-in
    /// exist there, so the game is expected to stop at its window or sign-in; what the check wants to see is the
    /// JVM running the game's main class with the arm64 natives found. Ignored: only the script runs it.
    #[tokio::test]
    #[ignore = "arm64-check.sh only"]
    async fn arm64_qemu_start() {
        let name = std::env::var("PGL_QEMU_INSTANCE").expect("PGL_QEMU_INSTANCE");
        let layout = Layout::from_env().unwrap();
        let ctx = Ctx::new(
            layout.clone(),
            crate::Endpoints::default(),
            crate::ClientOpts::default(),
        )
        .unwrap();
        let s = session();
        let plan = prepare_with(
            &ctx,
            &name,
            &s,
            &HostInfo::detect(),
            &PlanOpts::default(),
            |_| {},
        )
        .await
        .unwrap();
        // `PGL_QEMU_JAVA=<java binary>`: the one deviation from the real plan, to try an old game on a modern Java.
        let mut plan = plan;
        if let Ok(j) = std::env::var("PGL_QEMU_JAVA") {
            plan.program = j.into();
        }
        println!("PLAN program: {}", plan.program.display());
        for a in &plan.args {
            match a {
                Arg::Plain(t) => println!("PLAN arg: {t}"),
                Arg::Secret(_) => println!("PLAN arg: <secret>"),
            }
        }
        let log = layout.root().join("qemu-start.log");
        let _ = std::fs::remove_file(&log);
        let started = std::time::Instant::now();
        let secs = std::env::var("PGL_QEMU_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(600);
        let stop = Stop::new();
        // The title screen asks Realms for its news: the first lines that need a window, textures and a session.
        // Old versions (Alpha, Beta) say nothing there: `PGL_QEMU_WATCH=` (empty) watches for nothing and the script
        // judges by a screenshot taken `XRUN_SHOT_AT` seconds in; any other text is the line that means "title screen".
        let needle = std::env::var("PGL_QEMU_WATCH").unwrap_or_else(|_| "Realms".into());
        let mut watch = |line: &str| {
            if !needle.is_empty() && line.contains(&needle) && !stop.is_requested() {
                println!("PLAN title screen reached after {:?}", started.elapsed());
                stop.request();
            }
        };
        let r = tokio::time::timeout(
            Duration::from_secs(secs),
            spawn_in_group_watching(
                plan,
                &log,
                &[s.access_token()],
                &stop,
                Duration::from_secs(10),
                &mut watch,
            ),
        )
        .await;
        println!("PLAN result after {:?}: {r:?}", started.elapsed());
        println!("PLAN log: {}", log.display());
    }
}
