//! Split screen, the launcher's backend (§3 "The chain on the device", stages S6.5 and
//! 4b: one chain on every channel – Flatpak, AUR, the installed binary).
//!
//! ```text
//! launcher ─ sway -c <session>/sway.conf (wlroots' X11 backend on DISPLAY: Steam's game Xwayland or the desktop's)
//!              └─ exec <session>/agent.sh: playergency-launcher --split-agent <session>/agent.json, then --split-exit
//!                   per player (splitall: no gamescope per player, [`Chain`]):
//!                     an SDL 3 game:  env -u DISPLAY SDL_VIDEO_DRIVER=wayland playergency-launcher --split-exec
//!                                       <session>/launch/p<N>/spec.json
//!                     an X11 game:    env -u DISPLAY playergency-launcher --split-x11 <W>x<H> -- (its own Xwayland)
//!                                       playergency-launcher --split-exec <session>/launch/p<N>/spec.json
//!                                      └─ java … -Dplayergency.pad=<its node> (its own account's token)
//! ```
//!
//! The agent floats each player's window onto its tile: the window whose client (the game, or the player's own
//! Xwayland) runs below the process the agent started, by the pid sway reads from the client's socket ([`sway`]). No bwrap and no user namespace (both are blocked inside a Flatpak): a pad player is isolated by the
//! pad mod's pin – each game opens only its pinned node (proven on the Deck) –,
//! and a pad that wakes as a new node is handed back through the player's pad file ([`SessionDir::pad_file`]). The
//! instance's `mods/`, `resourcepacks/` and `shaderpacks/` reach a non-primary player as hard links
//! ([`mirror_shared`]).
//!
//! This module is the pure part (layout, folders, overrides, argv, the files the agent and the exec step read)
//! plus the small file protocol between the launcher, the agent and each player's exec step; the agent itself is
//! in `pgl-app` (`split_agent`). The game's command line is an opaque [`LaunchPlan`] here: this module never builds
//! sign-in arguments (`launch::plan_in` does, from a verified [`crate::auth::Session`]).
//!
//! **No token on any command line but java's own** (single play's accepted exception, SECURITY-CHECKLIST): the
//! gamescope, agent and exec argv name only a spec file; the spec (0600 in the 0700 session folder, on
//! `$XDG_RUNTIME_DIR`'s tmpfs) is read and unlinked by the exec step before its java starts. Every game runs as the
//! same user with no sandbox of its own, so a spec is readable by the other players' processes until it is taken
//! (SECURITY-CHECKLIST "Split screen without a sandbox per player").

use crate::launch::{Arg, LaunchPlan};
use crate::os::libc;
use crate::os::rustix;
use crate::secret::Secret;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// The most players (and the fewest is 2).
pub const MAX_PLAYERS: u8 = 4;
/// The JVM properties the pad mod reads (`PlayergencyPad.PIN_PROPERTY`, `SplitConfig`).
pub const PAD_PROPERTY: &str = "playergency.pad";
/// [`PAD_PROPERTY`] of a keyboard-and-mouse player: matches no device (the mod's `Picker`: pinned and not present).
pub const NO_PAD: &str = "none";
pub const PLAYER_PROPERTY: &str = "playergency.player";
pub const SPLIT_PROPERTY: &str = "playergency.split";
pub const SPLIT_PORT_PROPERTY: &str = "playergency.split.port";
/// `true` when the launcher hands a woken pad back (the mod's `SplitConfig.REBIND_PROPERTY`): its lost-pad line then
/// asks for a button press instead of a new game, and the pad file ([`SessionDir::pad_file`]) names its pad.
pub const SPLIT_REBIND_PROPERTY: &str = "playergency.split.rebind";
/// `true` for player 1 when the setup's „Nowy świat” was picked (the mod's `SplitConfig.NEW_WORLD_PROPERTY`): its game
/// opens vanilla's create-world screen at its first title screen.
pub const SPLIT_NEW_WORLD_PROPERTY: &str = "playergency.split.newworld";
/// `-Dplayergency.split.tile=x,y,w,h,W,H` (the game places its own
/// borderless window): the player's tile in a `W`×`H` output; the pad mod maps it onto its display's usable bounds
/// (the work area, without the taskbar) in proportion, so the launcher needs neither the display's pixels nor its
/// scale. Only the Windows session passes it; without it the mod leaves its window alone.
pub const SPLIT_TILE_PROPERTY: &str = "playergency.split.tile";

/// Player 1's JVM argument for „Nowy świat” ([`SPLIT_NEW_WORLD_PROPERTY`]).
pub fn new_world_prop() -> &'static str {
    "-Dplayergency.split.newworld=true"
}
/// The instance folders every non-primary player gets from the instance's own `.minecraft` ([`mirror_shared`]).
pub const SHARED_RO: [&str; 3] = ["mods", "resourcepacks", "shaderpacks"];
/// The first LAN port tried (player N opens its world at base + N − 1, the pad mod's rule).
pub const LAN_PORT: u16 = 25565;
/// The agent's log line once every player has started.
pub const AGENT_READY: &str = "ready";
/// How long a split session's games get to save and quit after „Zakończ grę” (the agent asks each java first,
/// as `rig split quit` does) before their gamescopes are closed; the backend waits this plus a margin before it
/// closes the session's group.
pub const QUIT_GRACE: std::time::Duration = std::time::Duration::from_secs(12);
/// Where the split tools (sway, gamescope) may come from besides `PATH`: a prefix with `bin/` (the test hosts'
/// `scripts/split-compositor.sh`).
pub const TOOLS_ENV: &str = "PGL_SPLIT_TOOLS";

/// The program to run for split tool `name`: `<prefix>/bin/<name>` from the first of `prefixes` that has it
/// (`PGL_SPLIT_TOOLS`, then the installed binary's own unpacked sway, [`set_bundled`]), else the name (found on
/// `PATH`: `/app/bin` in the Flatpak, the system's for AUR – and gamescope for every non-Flatpak install).
pub fn tool_path(name: &str, prefixes: &[Option<&str>]) -> String {
    for dir in prefixes.iter().flatten() {
        let p = Path::new(dir).join("bin").join(name);
        if !dir.is_empty() && p.is_file() {
            return p.display().to_string();
        }
    }
    name.to_string()
}

static BUNDLED: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The installed binary's own sway, unpacked (`pgl_app::sway_bundle`): a prefix with `bin/sway`.
pub fn set_bundled(dir: &Path) {
    let _ = BUNDLED.set(dir.display().to_string());
}

/// [`tool_path`] with this process's `PGL_SPLIT_TOOLS` and bundled prefix.
pub fn tool(name: &str) -> String {
    let env = std::env::var(TOOLS_ENV).ok();
    tool_path(name, &[env.as_deref(), BUNDLED.get().map(String::as_str)])
}

/// Every process's parent from `proc_root` (`/proc`): pid → ppid.
fn parents(proc_root: &Path) -> std::collections::HashMap<u32, u32> {
    let mut parent = std::collections::HashMap::new();
    for e in std::fs::read_dir(proc_root).into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else {
            continue;
        };
        // `pid (comm) state ppid …`: the comm may hold spaces and parentheses, so read after the last ')'.
        let ppid = stat
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().nth(1))
            .and_then(|p| p.parse::<u32>().ok());
        if let Some(pp) = ppid {
            parent.insert(pid, pp);
        }
    }
    parent
}

/// The pids below `root` (children, theirs, …), sorted.
fn pids_under(proc_root: &Path, root: u32) -> Vec<u32> {
    let parent = parents(proc_root);
    let under = |mut p: u32| {
        for _ in 0..64 {
            match parent.get(&p) {
                Some(&pp) if pp == root => return true,
                Some(&pp) if pp > 1 => p = pp,
                _ => return false,
            }
        }
        false
    };
    let mut out: Vec<u32> = parent.keys().copied().filter(|&pid| under(pid)).collect();
    out.sort_unstable();
    out
}

/// The pids under `root` (children, theirs, …) whose program ends in `/bin/java`: a player's game inside its
/// gamescope and bwrap, as the host sees it.
pub fn java_under(proc_root: &Path, root: u32) -> Vec<u32> {
    pids_under(proc_root, root)
        .into_iter()
        .filter(|pid| {
            std::fs::read(proc_root.join(pid.to_string()).join("cmdline")).is_ok_and(|c| {
                c.split(|b| *b == 0)
                    .next()
                    .is_some_and(|a| a.ends_with(b"/bin/java"))
            })
        })
        .collect()
}

/// How long the agent waits for a player's game to draw ([`drawing_under`]) before it starts the next player's
/// gamescope anyway (a game that is slow to open its window delays the others by at most this).
pub const START_GATE: std::time::Duration = std::time::Duration::from_secs(45);

/// Whether the game under `root` (a player's gamescope) draws: a process below it – not the gamescope's own
/// Xwayland – holds a GPU device open (`/dev/dri/…`, `/dev/nvidia…`), which a game does once its window has its GL
/// or Vulkan context, on every vendor and every game version. The agents start the players' gamescopes one after
/// another on this (splitchain step 1): on NVIDIA's driver nested gamescopes aborted in its shader
/// compiler when they and their games started together (archive.md „D. mc-4”), so each one gets
/// through its own start and its game's first frames before the next one begins – the same order on every GPU.
pub fn drawing_under(proc_root: &Path, root: u32) -> bool {
    pids_under(proc_root, root).into_iter().any(|pid| {
        let dir = proc_root.join(pid.to_string());
        let comm = std::fs::read_to_string(dir.join("comm")).unwrap_or_default();
        if comm.trim_end().starts_with("Xwayland") {
            return false;
        }
        std::fs::read_dir(dir.join("fd"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|t| is_gpu_device(&t)))
    })
}

/// Whether anything but the gamescope's own Xwayland still runs under `root`: `false` once a player's game has
/// exited and its gamescope stayed (a nested gamescope may hang after "Primary child shut down"), so the next
/// player's start does not wait out [`START_GATE`] for a game that is gone.
pub fn game_under(proc_root: &Path, root: u32) -> bool {
    pids_under(proc_root, root).into_iter().any(|pid| {
        !std::fs::read_to_string(proc_root.join(pid.to_string()).join("comm"))
            .unwrap_or_default()
            .trim_end()
            .starts_with("Xwayland")
    })
}

/// A GPU device node: `/dev/dri/*` (Mesa, every vendor's DRM) or `/dev/nvidia*` (NVIDIA's proprietary driver).
pub fn is_gpu_device(p: &Path) -> bool {
    p.starts_with("/dev/dri")
        || p.parent() == Some(Path::new("/dev"))
            && p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("nvidia"))
}

/// The preflight line without sway: the installed binary's release build carries its own (`pgl_app::sway_bundle`),
/// the Flatpak too; only a build without it (AUR's package uses the system's) can say this.
pub const NEEDS_SWAY: &str =
    "Podzielony ekran wymaga programu sway: zainstaluj pakiet sway albo launcher z Flathuba.";
/// The player's own X server for an X11 game and the pick screen ([`x11`]): Xwayland, the system's (every Wayland
/// desktop and SteamOS have it) or the Flatpak's own.
pub const NEEDS_XWAYLAND: &str = "Podzielony ekran wymaga programu Xwayland: zainstaluj pakiet xwayland (xorg-xwayland) albo launcher z Flathuba.";

// ---------------------------------------------------------------- layout

/// One player's rectangle on the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    pub player: u8,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// How two players share the output; three and four have one layout each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    #[default]
    TopBottom,
    SideBySide,
}

impl Layout {
    /// The layout's word (the rig's CLI and logs).
    pub fn word(self) -> &'static str {
        match self {
            Layout::TopBottom => "top-bottom",
            Layout::SideBySide => "side-by-side",
        }
    }
}

/// The tiles: 2 = top/bottom (or side by side), 3 = one wide on top and two below, 4 = 2×2. The first row and
/// column get `floor(size / 2)` (as the script and the rig's `split::layout_in`). Empty outside 2..4.
/// The game's window size for its tile (`--width`/`--height`), so each game fills its tile: without them Minecraft
/// opens at 854×480 and its gamescope pillarboxes that 16:9 picture in a wide tile (found by the split end-to-end
/// run). Only for a game whose arguments are the named kind (`--gameDir` among `args`, 1.6 and newer);
/// the oldest versions take positional arguments only.
pub fn window_args(tile: &Tile, args: &[String]) -> Vec<String> {
    if !args.iter().any(|a| a == "--gameDir") {
        return Vec::new();
    }
    vec![
        "--width".into(),
        tile.w.to_string(),
        "--height".into(),
        tile.h.to_string(),
    ]
}

pub fn layout_in(players: u8, w: u32, h: u32, l: Layout) -> Vec<Tile> {
    let (w1, h1) = (w / 2, h / 2);
    let (w2, h2) = (w - w1, h - h1);
    let t = |player, x, y, w, h| Tile { player, x, y, w, h };
    match players {
        2 if l == Layout::SideBySide => vec![t(1, 0, 0, w1, h), t(2, w1, 0, w2, h)],
        2 => vec![t(1, 0, 0, w, h1), t(2, 0, h1, w, h2)],
        3 => vec![t(1, 0, 0, w, h1), t(2, 0, h1, w1, h2), t(3, w1, h1, w2, h2)],
        4 => vec![
            t(1, 0, 0, w1, h1),
            t(2, w1, 0, w2, h1),
            t(3, 0, h1, w1, h2),
            t(4, w1, h1, w2, h2),
        ],
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------- slots

/// What one player plays with: its pad's node(s) (a DualSense also its motion node), or keyboard and mouse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub player: u8,
    /// `/dev/input/event*` nodes; empty for the keyboard-and-mouse slot.
    pub pad_nodes: Vec<PathBuf>,
    pub keyboard_mouse: bool,
    /// A keyboard-and-mouse player's own keyboard and mice ([`seats`], splitall step 2), read by the agent; empty:
    /// sway's own X11 keyboard and pointer (one such player, the pinned focus).
    #[serde(default)]
    pub kbm_nodes: Vec<PathBuf>,
}

/// A `/dev/input/event<N>` path, nothing else.
pub fn is_event_node(node: &Path) -> bool {
    plain(node)
        && node.parent() == Some(Path::new("/dev/input"))
        && node
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("event"))
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

/// A Windows pad pin as the game's SDL3 names an XInput pad, `XInput#0`..`XInput#3`: the launcher
/// reads pads through XInput there (gilrs's xinput backend, whose pad id is the XInput slot), and SDL's path for an
/// XInput pad is that slot.
pub fn is_xinput_pin(node: &Path) -> bool {
    node.to_str()
        .and_then(|s| s.strip_prefix("XInput#"))
        .is_some_and(|d| d.len() == 1 && (b'0'..=b'3').contains(&d.as_bytes()[0]))
}

/// A Windows pad pin as SDL3 names any other pad (the pad bridge reads every pad): its HID path,
/// `\\?\HID#VID_054C&PID_05C4…` (a DualShock 4, DualSense, Switch Pro…), printable ASCII, at most 400 bytes.
pub fn is_hid_pin(node: &Path) -> bool {
    node.to_str().is_some_and(|s| {
        s.len() <= 400
            && s.starts_with("\\\\?\\HID#")
            && s.bytes().all(|b| (0x20..0x7f).contains(&b))
    })
}

/// A pad a split slot may hold on this platform: an event node ([`is_event_node`]), or on Windows an XInput pin
/// ([`is_xinput_pin`]) or a HID path ([`is_hid_pin`]): what the pad bridge's reader names a pad.
pub fn is_pad_node(node: &Path) -> bool {
    if cfg!(windows) {
        is_xinput_pin(node) || is_hid_pin(node)
    } else {
        is_event_node(node)
    }
}

/// The tile property ([`SPLIT_TILE_PROPERTY`]) of `tile` in an output of `outer`.
pub fn tile_prop(tile: &Tile, outer: (u32, u32)) -> String {
    format!(
        "-D{SPLIT_TILE_PROPERTY}={},{},{},{},{},{}",
        tile.x, tile.y, tile.w, tile.h, outer.0, outer.1
    )
}

fn plain(p: &Path) -> bool {
    p.is_absolute()
        && p.components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

/// The slots checked: players 1..n in order (2..4), each with pad nodes or keyboard and mouse (never both); one
/// keyboard-and-mouse slot at most unless each has its own devices ([`Slot::kbm_nodes`]: every one then, one
/// keyboard each); no node in two slots.
pub fn check_slots(slots: &[Slot]) -> Result<(), String> {
    let n = slots.len();
    if !(2..=usize::from(MAX_PLAYERS)).contains(&n) {
        return Err(format!(
            "split screen takes 2 to {MAX_PLAYERS} players, not {n}"
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for (i, s) in slots.iter().enumerate() {
        if usize::from(s.player) != i + 1 {
            return Err(format!("slot {} names player {}", i + 1, s.player));
        }
        match (s.keyboard_mouse, s.pad_nodes.is_empty()) {
            (true, false) => {
                return Err(format!("player {}: keyboard and mouse and a pad", s.player));
            }
            (false, true) => return Err(format!("player {}: no pad and no keyboard", s.player)),
            _ => {}
        }
        if !s.kbm_nodes.is_empty() && !s.keyboard_mouse {
            return Err(format!("player {}: a pad's slot with a keyboard", s.player));
        }
        for node in &s.kbm_nodes {
            if !is_event_node(node) {
                return Err(format!(
                    "player {}: {} is not an event node",
                    s.player,
                    node.display()
                ));
            }
            if !seen.insert(node.clone()) {
                return Err(format!("{} is in two slots", node.display()));
            }
        }
        for node in &s.pad_nodes {
            if !is_pad_node(node) {
                return Err(format!(
                    "player {}: {} is not {}",
                    s.player,
                    node.display(),
                    if cfg!(windows) {
                        "an XInput or HID pad"
                    } else {
                        "an event node"
                    }
                ));
            }
            if !seen.insert(node.clone()) {
                return Err(format!("{} is in two slots", node.display()));
            }
        }
    }
    let kbm: Vec<&Slot> = slots.iter().filter(|s| s.keyboard_mouse).collect();
    let own = kbm.iter().filter(|s| !s.kbm_nodes.is_empty()).count();
    if kbm.len() > 1 && own != kbm.len() {
        return Err(
            "keyboard and mouse go to one player at most without each one's own devices".into(),
        );
    }
    Ok(())
}

/// The keyboard-and-mouse player on sway's own X11 keyboard, whose tile keeps the focus (none when every such
/// player has his own devices).
pub fn pinned(slots: &[Slot]) -> Option<u8> {
    slots
        .iter()
        .find(|s| s.keyboard_mouse && s.kbm_nodes.is_empty())
        .map(|s| s.player)
}

// ---------------------------------------------------------------- per-player folders

/// A player's game folder: the device's primary account keeps `<instance>/.minecraft`; every other account gets
/// `<instance>/players/<uuid>` (design §4). The uuid becomes a path only after [`crate::accounts::valid_uuid`].
pub fn game_dir(instance_dir: &Path, uuid: &str, primary: bool) -> Result<PathBuf, String> {
    if primary {
        return Ok(instance_dir.join(".minecraft"));
    }
    if !crate::accounts::valid_uuid(uuid) {
        return Err(format!("{uuid:?} is no account id"));
    }
    Ok(instance_dir.join("players").join(uuid))
}

/// The shared folders of a non-primary player: (the instance's folder, the player's folder of the same name). None
/// for the primary (its folder is the instance's).
pub fn shared_dirs(instance_dir: &Path, game_dir: &Path, primary: bool) -> Vec<(PathBuf, PathBuf)> {
    if primary {
        return Vec::new();
    }
    let own = instance_dir.join(".minecraft");
    SHARED_RO
        .iter()
        .map(|d| (own.join(d), game_dir.join(d)))
        .collect()
}

/// Creates a player's folder (0700, never through a link) and the instance's shared folders and the player's own.
pub fn make_player_dirs(
    instance_dir: &Path,
    game_dir: &Path,
    primary: bool,
) -> std::io::Result<()> {
    make_private_dir(game_dir)?;
    for (src, dst) in shared_dirs(instance_dir, game_dir, primary) {
        std::fs::create_dir_all(&src)?;
        if std::fs::symlink_metadata(&dst).is_ok_and(|m| !m.is_dir() || m.file_type().is_symlink())
        {
            return Err(std::io::Error::other(format!(
                "{} is not a folder",
                dst.display()
            )));
        }
        std::fs::create_dir_all(&dst)?;
    }
    Ok(())
}

/// What [`mirror_shared`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Mirrored {
    /// Files already the instance's own (same device and inode).
    pub kept: usize,
    pub linked: usize,
    /// Files copied because a hard link was refused (another file system, a policy).
    pub copied: usize,
    pub removed: usize,
}

/// Makes a non-primary player's `mods/`, `resourcepacks/` and `shaderpacks/` the instance's (stage 4b, replacing
/// the per-player read-only binds the sandbox gave): every regular file of the instance's folder (folders recursed,
/// links skipped) is a hard link in the player's folder – free, both live under the instance –, a copy where a link
/// is refused; whatever the player's folder has that the instance has not (a mod that left the pack, a file a game
/// wrote) is removed. A file already the instance's own (same device and inode) is kept. Run before every split
/// start: a pack update between sessions arrives as new files in the instance, and the next run links them.
/// A hard link writes through: a game that edits a shared file in place edits the instance's (SECURITY-CHECKLIST).
pub fn mirror_shared(
    instance_dir: &Path,
    game_dir: &Path,
    primary: bool,
) -> std::io::Result<Mirrored> {
    let mut m = Mirrored::default();
    for (src, dst) in shared_dirs(instance_dir, game_dir, primary) {
        std::fs::create_dir_all(&src)?;
        mirror_dir(&src, &dst, &mut m, 0)?;
    }
    Ok(m)
}

fn mirror_dir(src: &Path, dst: &Path, m: &mut Mirrored, depth: u8) -> std::io::Result<()> {
    use crate::os::fs::MetadataExt;
    if depth > 16 {
        return Ok(());
    }
    // Never write through a link the player's folder has in a folder's place.
    if std::fs::symlink_metadata(dst).is_ok_and(|md| !md.is_dir() || md.file_type().is_symlink()) {
        remove_any(dst)?;
    }
    std::fs::create_dir_all(dst)?;
    let mut wanted = std::collections::BTreeSet::new();
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let name = e.file_name();
        let from = e.path();
        let to = dst.join(&name);
        let md = std::fs::symlink_metadata(&from)?;
        if md.is_dir() {
            wanted.insert(name);
            mirror_dir(&from, &to, m, depth + 1)?;
            continue;
        }
        if !md.is_file() {
            continue;
        }
        wanted.insert(name.clone());
        let have = std::fs::symlink_metadata(&to).ok();
        if have
            .as_ref()
            .is_some_and(|h| h.is_file() && h.dev() == md.dev() && h.ino() == md.ino())
        {
            m.kept += 1;
            continue;
        }
        if have.is_some() {
            remove_any(&to)?;
        }
        match std::fs::hard_link(&from, &to) {
            Ok(()) => m.linked += 1,
            Err(_) => {
                let tmp = dst.join(format!(".{}.pgl-tmp", name.to_string_lossy()));
                std::fs::copy(&from, &tmp)?;
                std::fs::rename(&tmp, &to)?;
                m.copied += 1;
            }
        }
    }
    for e in std::fs::read_dir(dst)? {
        let e = e?;
        if !wanted.contains(&e.file_name()) {
            remove_any(&e.path())?;
            m.removed += 1;
        }
    }
    Ok(())
}

/// Removes a file, a link or a whole folder (never following a link).
fn remove_any(p: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(p) {
        Ok(md) if md.is_dir() => std::fs::remove_dir_all(p),
        Ok(_) => std::fs::remove_file(p),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// A folder of ours, 0700: created when missing; a link or another folder is refused, looser modes tightened.
pub fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    use crate::os::fs::{MetadataExt, PermissionsExt};
    std::fs::create_dir_all(dir)?;
    let m = std::fs::symlink_metadata(dir)?;
    if m.file_type().is_symlink() || !m.is_dir() {
        return Err(std::io::Error::other(format!(
            "{} is not a plain folder",
            dir.display()
        )));
    }
    if m.uid() != rustix::process::geteuid().as_raw() {
        return Err(std::io::Error::other(format!(
            "{} is not ours",
            dir.display()
        )));
    }
    #[cfg(unix)]
    if m.mode() & 0o777 != 0o700 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

// ---------------------------------------------------------------- overrides (design §7)

/// The device row of design §7's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Deck,
    /// A PC with less than 24 GB (the TV PC, 16 GB).
    Ram16,
    /// A PC with 24 GB or more (the nephew's TV PC, 32 GB).
    Ram32,
}

impl Device {
    pub fn of(host: &crate::host::HostInfo) -> Device {
        if host.is_steam_deck {
            Device::Deck
        } else if host.total_ram_mb >= 24_000 {
            Device::Ram32
        } else {
            Device::Ram16
        }
    }
}

/// The per-session overrides of one player (device-local, never in a published pack file).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overrides {
    pub render: u8,
    pub simulation: u8,
    /// Iris shaders off (the pack's choice otherwise).
    pub shaders_off: bool,
    pub heap_mb: u32,
    /// Sodium's chunk-builder threads.
    pub sodium_threads: u8,
}

/// Design §7's table (an estimate, to be replaced by the proof's numbers).
pub fn overrides(device: Device, players: u8) -> Overrides {
    let two = players <= 2;
    let (render, simulation, shaders_off, heap_mb) = match (device, two) {
        (Device::Ram32, true) => (10, 8, false, 4096),
        (Device::Ram32, false) => (8, 6, players >= 4, 3072),
        (Device::Ram16, true) => (8, 6, false, 3072),
        (Device::Ram16, false) => (6, 5, true, 2048),
        (Device::Deck, true) => (6, 5, true, 2560),
        (Device::Deck, false) => (4, 4, true, 2048),
    };
    Overrides {
        render,
        simulation,
        shaders_off,
        heap_mb,
        sodium_threads: 2,
    }
}

/// A player's heap in a split session: the §7 table's `table_mb`, raised to the player's pack floor
/// (`packs.toml` `heap_floor_mb`, the 4 GB of Najlepsza grafika) where [`crate::host::HostInfo::heap_for`] lets a
/// floor count (12 GB of RAM or more, never on a Deck). The setup screen's memory line and the backend's plans read
/// the same number.
pub fn player_heap_mb(table_mb: u32, floor: Option<u32>, host: &crate::host::HostInfo) -> u32 {
    match floor {
        Some(f) if !host.is_steam_deck && host.total_ram_mb >= crate::host::HEAP_FLOOR_RAM_MB => {
            table_mb.max(f)
        }
        _ => table_mb,
    }
}

/// What one game takes beside its heap: 1 GB, 1.5 GB for a pack with a heap floor (shaders, far view). Measured on
/// the TV PC: a Lekka game at a 3 GB heap ~2.9 GB RSS, a Najlepsza grafika
/// game at 3 GB 4.9 GB; the rig admits a game at its heap + 1.5 GB.
pub const GAME_BESIDE_HEAP_MB: u32 = 1024;
pub const HEAVY_GAME_BESIDE_HEAP_MB: u32 = 1536;
/// What the rest of the machine keeps (Steam, sway, the launcher, the desktop): Zaawansowane's heap reserve.
pub const SESSION_RESERVE_MB: u64 = 2048;

/// Whether a session's games fit the machine: each player's `(heap, heavy)` – heavy for a pack with a heap
/// floor – with what a game takes beside its heap, plus [`SESSION_RESERVE_MB`], within `total_ram_mb`. An unknown
/// RAM (0) fits: nothing is said. The setup screen only says so (as a pack card's „Zalecane 16 GB RAM”); the start
/// is the player's choice.
pub fn session_fits(players: &[(u32, bool)], total_ram_mb: u64) -> bool {
    if total_ram_mb == 0 {
        return true;
    }
    let need: u64 = (players.iter())
        .map(|&(heap, heavy)| {
            u64::from(heap)
                + u64::from(if heavy {
                    HEAVY_GAME_BESIDE_HEAP_MB
                } else {
                    GAME_BESIDE_HEAP_MB
                })
        })
        .sum::<u64>()
        + SESSION_RESERVE_MB;
    need <= total_ram_mb
}

/// Whether the players can share worlds over LAN: every game on the same Minecraft
/// version. Different versions play together only on a server that takes both; the session then relays nothing
/// ([`SessionSpec::lan`]) and the setup offers no world of player 1's.
pub fn lan_join<S: AsRef<str>>(versions: &[S]) -> bool {
    versions
        .first()
        .is_none_or(|v| versions.iter().all(|o| o.as_ref() == v.as_ref()))
}

/// The file in a game folder that holds what [`apply_overrides`] replaced, until [`restore_overrides`].
pub const RESTORE_FILE: &str = ".pgl-split-restore.json";

/// What a session changed in one game folder: per file, per key, the value before (`None`: the key was absent).
type Restore =
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, Option<String>>>;

/// Sets `key` in a `key<sep>value` line file; returns the new text and the old value.
pub fn set_kv(text: &str, sep: char, key: &str, value: Option<&str>) -> (String, Option<String>) {
    let mut old = None;
    let mut out = String::new();
    for line in text.lines() {
        match line.split_once(sep) {
            Some((k, v)) if k == key => {
                if old.is_none() {
                    old = Some(v.to_string());
                    if let Some(v) = value {
                        out.push_str(&format!("{key}{sep}{v}\n"));
                    }
                }
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    if old.is_none()
        && let Some(v) = value
    {
        out.push_str(&format!("{key}{sep}{v}\n"));
    }
    (out, old)
}

/// The key-value edits of [`apply_overrides`]: (file, separator, key, value).
fn edits(o: &Overrides, player: u8) -> Vec<(&'static str, char, &'static str, String)> {
    let mut v = vec![
        ("options.txt", ':', "renderDistance", o.render.to_string()),
        (
            "options.txt",
            ':',
            "simulationDistance",
            o.simulation.to_string(),
        ),
        // Auto: the largest scale the tile fits (Minecraft's own rule), never a fixed scale too large for it.
        ("options.txt", ':', "guiScale", "0".to_string()),
        ("options.txt", ':', "pauseOnLostFocus", "false".to_string()),
    ];
    // Players 2–4's music at 0 and voice chat off are the pad mod's, for the session only, never here.
    let _ = player;
    if o.shaders_off {
        v.push((
            "config/iris.properties",
            '=',
            "enableShaders",
            "false".to_string(),
        ));
    }
    v
}

/// The Sodium key [`apply_overrides`] sets in `config/sodium-options.json` (when the file exists).
const SODIUM_FILE: &str = "config/sodium-options.json";
const SODIUM_KEY: &str = "performance.chunk_builder_threads";

/// Writes the session's overrides into `game_dir`, first recording what they replace in [`RESTORE_FILE`] (kept
/// when one is already there: an earlier session that never restored, whose record holds the player's values).
pub fn apply_overrides(game_dir: &Path, o: &Overrides, player: u8) -> std::io::Result<()> {
    let restore_path = game_dir.join(RESTORE_FILE);
    let earlier: Option<Restore> = std::fs::read(&restore_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let mut record: Restore = Restore::new();
    let mut texts: std::collections::BTreeMap<&str, String> = Default::default();
    for (file, sep, key, value) in edits(o, player) {
        let text = texts
            .entry(file)
            .or_insert_with(|| std::fs::read_to_string(game_dir.join(file)).unwrap_or_default());
        let (new, old) = set_kv(text, sep, key, Some(&value));
        *text = new;
        record
            .entry(file.to_string())
            .or_default()
            .insert(key.to_string(), old);
    }
    let sodium = game_dir.join(SODIUM_FILE);
    let mut sodium_new = None;
    if let Ok(t) = std::fs::read_to_string(&sodium)
        && let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&t)
        && let Some(perf) = v.get_mut("performance").and_then(|p| p.as_object_mut())
    {
        let old = perf.get("chunk_builder_threads").map(|x| x.to_string());
        perf.insert("chunk_builder_threads".into(), o.sodium_threads.into());
        record
            .entry(SODIUM_FILE.into())
            .or_default()
            .insert(SODIUM_KEY.into(), old);
        sodium_new = serde_json::to_string_pretty(&v).ok();
    }
    let record = earlier.unwrap_or(record);
    crate::fsutil::write_atomic(
        &restore_path,
        serde_json::to_string_pretty(&record)
            .unwrap_or_default()
            .as_bytes(),
        0o600,
    )
    .map_err(std::io::Error::other)?;
    for (file, text) in texts {
        let path = game_dir.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::fsutil::write_atomic(&path, text.as_bytes(), 0o644)
            .map_err(std::io::Error::other)?;
    }
    if let Some(text) = sodium_new {
        crate::fsutil::write_atomic(&sodium, text.as_bytes(), 0o644)
            .map_err(std::io::Error::other)?;
    }
    Ok(())
}

/// Puts back what [`apply_overrides`] replaced and removes the record; nothing to do without one. Run when a
/// session ends and before every single-play start (a session that never ended).
pub fn restore_overrides(game_dir: &Path) -> std::io::Result<bool> {
    let path = game_dir.join(RESTORE_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return Ok(false);
    };
    let record: Restore = serde_json::from_slice(&bytes).unwrap_or_default();
    for (file, keys) in &record {
        if file.contains("..") || Path::new(file).is_absolute() {
            continue;
        }
        let target = game_dir.join(file);
        let Ok(mut text) = std::fs::read_to_string(&target) else {
            continue;
        };
        if file == SODIUM_FILE {
            let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            if let Some(perf) = v.get_mut("performance").and_then(|p| p.as_object_mut()) {
                match keys.get(SODIUM_KEY).cloned().flatten() {
                    Some(old) => {
                        perf.insert(
                            "chunk_builder_threads".into(),
                            serde_json::from_str(&old).unwrap_or(serde_json::Value::Null),
                        );
                    }
                    None => {
                        perf.remove("chunk_builder_threads");
                    }
                }
            }
            text = serde_json::to_string_pretty(&v).unwrap_or(text);
        } else {
            let sep = if file.ends_with(".properties") {
                '='
            } else {
                ':'
            };
            for (key, old) in keys {
                text = set_kv(&text, sep, key, old.as_deref()).0;
            }
        }
        crate::fsutil::write_atomic(&target, text.as_bytes(), 0o644)
            .map_err(std::io::Error::other)?;
    }
    std::fs::remove_file(&path)?;
    Ok(true)
}

// ---------------------------------------------------------------- the session's files

/// A split session's private folder (0700, on `$XDG_RUNTIME_DIR`): what the launcher writes and the agent reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionDir {
    pub root: PathBuf,
}

impl SessionDir {
    /// `<runtime>/playergency-split/<id>`; `id` is digits and dashes.
    pub fn new(runtime: &Path, id: &str) -> Result<SessionDir, String> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
            return Err(format!("bad session id {id:?}"));
        }
        Ok(SessionDir {
            root: runtime.join("playergency-split").join(id),
        })
    }
    /// sway's config for the session ([`sway::config`]): the user's own sway config is never read.
    pub fn sway_config(&self) -> PathBuf {
        self.root.join("sway.conf")
    }
    pub fn agent_plan(&self) -> PathBuf {
        self.root.join("agent.json")
    }
    pub fn agent_sh(&self) -> PathBuf {
        self.root.join("agent.sh")
    }
    pub fn log(&self) -> PathBuf {
        self.root.join("split-agent.log")
    }
    /// The per-player state files the agent writes (`p<N>.json`, `session.json`).
    pub fn state(&self) -> PathBuf {
        self.root.join("state")
    }
    /// Every player's spec folder lives under here.
    pub fn launch(&self) -> PathBuf {
        self.root.join("launch")
    }
    pub fn launch_of(&self, player: u8) -> PathBuf {
        self.launch().join(format!("p{player}"))
    }
    pub fn spec_of(&self, player: u8) -> PathBuf {
        self.launch_of(player).join("spec.json")
    }
    /// The agent's pid (decimal), written when it starts: a session's „Zakończ grę” asks the agent, which asks
    /// every game first ([`QUIT_GRACE`]).
    pub fn agent_pid(&self) -> PathBuf {
        self.state().join("agent.pid")
    }
    /// Where the exec step writes java's exit code.
    pub fn exit_of(&self, player: u8) -> PathBuf {
        self.launch_of(player).join("exit")
    }
    /// Each player's gamescope runtime folder.
    pub fn run(&self) -> PathBuf {
        self.root.join("run")
    }
    /// The folder of every player's share folder.
    pub fn share(&self) -> PathBuf {
        self.root.join("share")
    }
    /// Player N's share folder (`-Dplayergency.split`). Its game writes `world-<N>.json` and `join-<N>.json` there
    /// (the pad mod, S6.4: a temp file and a rename); the agent copies those two into every other player's folder
    /// ([`relay`]).
    pub fn share_of(&self, player: u8) -> PathBuf {
        self.share().join(format!("p{player}"))
    }
    /// Player N's pad file in its share folder, written by the agent only ([`pad_file_text`]): the node the pad mod
    /// may open and the input device behind it, or `none` while the pad is lost. The mod re-reads it on every scan
    /// in a rebind session and opens a node only when its `/sys/class/input/<event>/device` is that input device, so
    /// a reused `eventN` number never hands it another player's pad.
    pub fn pad_file(&self, player: u8) -> PathBuf {
        self.share_of(player).join("pad")
    }
    /// Creates every folder, 0700.
    pub fn create(&self, players: u8) -> std::io::Result<()> {
        for d in [
            self.root.clone(),
            self.state(),
            self.launch(),
            self.run(),
            self.share(),
        ] {
            make_private_dir(&d)?;
        }
        for n in 1..=players {
            make_private_dir(&self.launch_of(n))?;
            make_private_dir(&self.share_of(n))?;
        }
        Ok(())
    }
}

/// A pad file's text: `<node> <inputN>\n`, or `none\n` (no pad: lost, or not yet known).
pub fn pad_file_text(pad: Option<(&Path, &str)>) -> String {
    match pad {
        Some((node, input)) => format!("{} {input}\n", node.display()),
        None => "none\n".into(),
    }
}

/// Writes a pad file (atomically, 0600; the agent's only way to tell a game its pad).
pub fn write_pad_file(file: &Path, pad: Option<(&Path, &str)>) -> Result<(), String> {
    crate::fsutil::write_atomic(file, pad_file_text(pad).as_bytes(), 0o600)
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// The input device (`inputN`) behind `/dev/input/<event>`, from `sys_input` (`/sys/class/input`).
pub fn input_of(sys_input: &Path, node: &Path) -> Option<String> {
    let event = node.file_name()?;
    std::fs::read_link(sys_input.join(event).join("device"))
        .ok()?
        .file_name()?
        .to_str()
        .map(str::to_string)
}

/// A word for a POSIX shell, single-quoted.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// `agent.sh`, sway's one `exec`: the agent, then `--split-exit` (sway's IPC `exit`), so sway ends with the agent
/// however the agent ended (sway has no `--exit-with-session`).
pub fn agent_sh(exe: &Path, plan: &Path) -> String {
    let exe = sh_quote(&exe.display().to_string());
    format!(
        "#!/bin/sh\n# The Playergency launcher's split-screen session agent (pgl_core::split).\n\
         {exe} --split-agent {}\n{exe} --split-exit\n",
        sh_quote(&plan.display().to_string())
    )
}

/// sway for the session: wlroots' X11 backend on `DISPLAY` (Steam's game Xwayland in Gaming Mode – Steam tags its
/// window as the game, S6.2a; the desktop's X server or Xwayland on a desktop), the session's own config, Steam's
/// overlay library and gamescope's WSI layer off for sway itself. `--unsupported-gpu`: sway refuses NVIDIA's driver
/// without it. sway carries no file capability, so its `/proc/<pid>/fdinfo` stays readable for Steam's performance
/// overlay (the reason KWin needed `setpriv --no-new-privs`, TV PC); the players' gamescopes get no new
/// privileges from the agent, which sets that flag on itself before starting them.
pub fn argv_sway(sway: &str, config: &Path) -> Vec<String> {
    [
        "env",
        "-u",
        "WAYLAND_DISPLAY",
        "-u",
        "LD_PRELOAD",
        "-u",
        "SWAYSOCK",
        "ENABLE_GAMESCOPE_WSI=0",
        "WLR_BACKENDS=x11",
        "WLR_X11_OUTPUTS=1",
        sway,
        "--unsupported-gpu",
        "-c",
        &config.display().to_string(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// How a player's game reaches sway (splitall, the chain without a gamescope per player is the
/// only one users get, on every device; per-tile FSR went with it – Sodium's or Iris' render scale instead).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Chain {
    /// An SDL 3 game (Minecraft 26.x: LWJGL's `lwjgl-sdl`): a native Wayland window of sway.
    #[default]
    Wayland,
    /// An X11-only game (LWJGL 2, GLFW) or the pick screen: its own rootful Xwayland at the tile's size ([`x11`]).
    Xwayland,
    /// The chain before splitall, a nested gamescope per player: only behind [`CHAIN_ENV`]`=gamescope` (the rig's
    /// and a developer's fallback, never offered to users).
    Gamescope,
}

/// `PGL_SPLIT_CHAIN=gamescope` brings back a gamescope per player; read by the process that writes the session
/// (the launcher's backend, the rig's `split up`), never by the agent.
pub const CHAIN_ENV: &str = "PGL_SPLIT_CHAIN";

impl Chain {
    /// Whether [`CHAIN_ENV`]'s value asks for the old chain.
    pub fn forced_gamescope(value: Option<&str>) -> bool {
        value == Some("gamescope")
    }

    /// The chain for a game by its command line: a classpath with LWJGL's SDL binding draws on Wayland, anything
    /// else is X11-only.
    pub fn of_args<'a>(args: impl IntoIterator<Item = &'a str>) -> Chain {
        if args.into_iter().any(|a| a.contains("lwjgl-sdl")) {
            Chain::Wayland
        } else {
            Chain::Xwayland
        }
    }

    /// [`Chain::of_args`] of a launch plan (its plain arguments; a secret is never a classpath).
    pub fn of_plan(plan: &LaunchPlan) -> Chain {
        Chain::of_args(plan.args.iter().filter_map(|a| match a {
            Arg::Plain(v) => Some(v.as_str()),
            Arg::Secret(_) => None,
        }))
    }
}

/// `cmd` on its own X server at `tile`'s size, through `exe`'s `--split-x11` ([`x11::serve`]); `DISPLAY` removed
/// first, so nothing reaches the X server sway itself runs on.
pub fn x11_argv(exe: &str, tile: &Tile, cmd: &[String]) -> Vec<String> {
    let mut a: Vec<String> = ["env", "-u", "DISPLAY", exe, "--split-x11"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    a.push(format!("{}x{}", tile.w, tile.h));
    a.push("--".into());
    a.extend(cmd.iter().cloned());
    a
}

/// The pick screen's argv for a player whose game argv is `argv` (`--split-pick <pick>` in place of its exec step):
/// on the plain chain the pick screen (GPUI on X11) gets its own X server; under a gamescope it uses the
/// gamescope's.
pub fn pick_argv(argv: &[String], chain: Chain, tile: &Tile, pick: &Path) -> Option<Vec<String>> {
    let at = argv.iter().position(|a| a == "--split-exec")?;
    let exe = argv.get(at.checked_sub(1)?)?;
    let pick = pick.to_string_lossy().into_owned();
    match chain {
        Chain::Gamescope => rejoin::pick_argv(argv, Path::new(&pick)),
        Chain::Wayland | Chain::Xwayland => Some(x11_argv(
            exe,
            tile,
            &[exe.clone(), "--split-pick".into(), pick],
        )),
    }
}

/// One player's process under sway: its exec step, in a gamescope ([`Chain::Gamescope`]) or straight as sway's
/// client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerBox {
    pub tile: Tile,
    pub chain: Chain,
    /// The tile is rendered at this size and scaled up with FSR (a 4K TV's 2×2 with shaders, design §7).
    pub render: Option<(u32, u32)>,
    /// The gamescope program ([`tool`]).
    pub gamescope: String,
    /// The player's own spec folder.
    pub spec_dir: PathBuf,
    pub exe: PathBuf,
    pub spec: PathBuf,
}

/// The plain chain: `env -u DISPLAY SDL_VIDEO_DRIVER=wayland <exe> --split-exec <spec>` (Wayland) or [`x11_argv`]
/// around it (Xwayland); the old one `gamescope --backend wayland -W/-H <tile> [-w/-h <render> -F fsr] -- <exe>
/// --split-exec <spec>`. Nothing in it carries a token.
pub fn argv_player(b: &PlayerBox) -> Result<Vec<String>, String> {
    let n = b.tile.player;
    if let Some(bad) = [&b.spec_dir, &b.exe, &b.spec]
        .into_iter()
        .find(|p| !plain(p) || p.to_str().is_none())
    {
        return Err(format!(
            "player {n}: {} is not a plain absolute path",
            bad.display()
        ));
    }
    if !b.spec.starts_with(&b.spec_dir) {
        return Err(format!("player {n}: the spec is not in its own folder"));
    }
    let s = |p: &Path| p.display().to_string();
    let exec = vec![s(&b.exe), "--split-exec".into(), s(&b.spec)];
    match b.chain {
        // SDL's Wayland driver, and no `DISPLAY`: else the game would open on the X server sway itself runs on.
        Chain::Wayland => {
            let mut a: Vec<String> = ["env", "-u", "DISPLAY", "SDL_VIDEO_DRIVER=wayland"]
                .iter()
                .map(|s| s.to_string())
                .collect();
            a.extend(exec);
            return Ok(a);
        }
        Chain::Xwayland => return Ok(x11_argv(&s(&b.exe), &b.tile, &exec)),
        Chain::Gamescope => {}
    }
    let (w, h) = (b.tile.w.to_string(), b.tile.h.to_string());
    let mut a: Vec<String> = vec![b.gamescope.clone(), "--backend".into(), "wayland".into()];
    a.extend(["-W".into(), w.clone(), "-H".into(), h.clone()]);
    match b.render {
        Some((rw, rh)) => a.extend([
            "-w".into(),
            rw.to_string(),
            "-h".into(),
            rh.to_string(),
            "-F".into(),
            "fsr".into(),
        ]),
        None => a.extend(["-w".into(), w, "-h".into(), h]),
    }
    a.extend(["--".into(), s(&b.exe), "--split-exec".into(), s(&b.spec)]);
    Ok(a)
}

/// The JVM properties of player `n` (S6.4's names): its pad ([`NO_PAD`] for keyboard and mouse), its number, the shared
/// folder and its own LAN port (base + n − 1); with `rebind` (the agent hands a woken pad back) the mod's rebind flag.
pub fn game_props(
    player: u8,
    pad: Option<&Path>,
    share: &Path,
    port_base: u16,
    rebind: bool,
) -> Vec<String> {
    let mut v = Vec::new();
    // Keyboard and mouse: a pin naming no device, so the mod takes no pad. Without a sandbox per player (stage 4b)
    // an unpinned mod takes the first pad it sees – another player's (TV PC desktop: the keyboard
    // player's game held player 1's event node).
    let pin = pad.map_or_else(|| NO_PAD.to_string(), |p| p.display().to_string());
    v.push(format!("-D{PAD_PROPERTY}={pin}"));
    v.push(format!("-D{PLAYER_PROPERTY}={player}"));
    v.push(format!("-D{SPLIT_PROPERTY}={}", share.display()));
    v.push(format!(
        "-D{SPLIT_PORT_PROPERTY}={}",
        port_base.saturating_add(u16::from(player.max(1)) - 1)
    ));
    if rebind && pad.is_some() {
        v.push(format!("-D{SPLIT_REBIND_PROPERTY}=true"));
    }
    v
}

/// The first port base from [`LAN_PORT`] whose `players` ports all accept a listener now.
pub fn pick_port_base(players: u8) -> u16 {
    let free = |p: u16| std::net::TcpListener::bind(("0.0.0.0", p)).is_ok();
    let mut base = LAN_PORT;
    while base < 65000 {
        if (0..u16::from(players)).all(|i| free(base + i)) {
            return base;
        }
        base += u16::from(players);
    }
    LAN_PORT
}

// ---------------------------------------------------------------- the agent's plan and the exec spec

/// What the agent runs (`agent.json`, no secret in it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPlan {
    pub players: u8,
    pub layout: Layout,
    /// The agent's log (`player N started pid P`, `pgl-splitscreen: tiled …`, `ready`, `player N exited …`,
    /// `error: …`).
    pub log: PathBuf,
    /// The output's size: the tiles are [`layout_in`] of it.
    #[serde(default)]
    pub outer: (u32, u32),
    /// Make sway's own window full screen on its X server (a desktop: it opens as an ordinary window; Gaming Mode's
    /// gamescope shows it full screen anyway).
    #[serde(default)]
    pub fullscreen: bool,
    /// Where the per-player state files go.
    pub state: PathBuf,
    /// Each player's gamescope runtime folder is `<runtime>/p<N>`; `None`: `$XDG_RUNTIME_DIR` (the rig).
    pub runtime: Option<PathBuf>,
    /// The keyboard-and-mouse player.
    pub pin: Option<u8>,
    /// Set `STEAM_GAME` on sway's window on `STEAM_GAME_DISPLAY_0` (the rig's headless stand-in; under real Steam
    /// the shortcut's compositor is tagged by Steam, S6.2a).
    pub steam_game: Option<u32>,
    /// Variables for every player (e.g. the user's own `XDG_CONFIG_HOME` back), and ones to drop.
    pub env: Vec<(String, String)>,
    pub env_remove: Vec<String>,
    pub slots: Vec<AgentSlot>,
    /// Each own-keyboard player's X server layout ([`seats::KeyLayout`]: the launcher's language).
    #[serde(default)]
    pub keys: seats::KeyLayout,
    /// The share root ([`SessionDir::share`]): the agent relays each player's own files to the others.
    #[serde(default)]
    pub share: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSlot {
    pub player: u8,
    pub argv: Vec<String>,
    /// How its game reaches sway: only [`Chain::Gamescope`] players start one after another (the NVIDIA shader
    /// compiler of nested gamescopes, splitchain step 1).
    #[serde(default)]
    pub chain: Chain,
    /// Its own keyboard and mice ([`Slot::kbm_nodes`]): the agent forwards them ([`seats`]).
    #[serde(default)]
    pub kbm_nodes: Vec<PathBuf>,
    /// The pad's nodes, watched for a lost pad (`/sys/class/input/<event>` gone).
    pub pads: Vec<PathBuf>,
    /// The player's pad file ([`SessionDir::pad_file`]): the agent writes `none` there when the pad is lost and the
    /// pad that comes back when it is handed back ([`padwake`]). `None` for keyboard and mouse.
    #[serde(default)]
    pub pad_file: Option<PathBuf>,
    /// The exit-code file the exec step writes.
    pub exit: PathBuf,
    /// The game's redacted log (for the summary).
    pub game_log: PathBuf,
    /// The player's own share files (`world-<N>.json`, `join-<N>.json` in its share folder): removed when its game
    /// exits (a crash included), so the others' join buttons go; [`relay`] then removes their copies.
    #[serde(default)]
    pub share_files: Vec<PathBuf>,
}

/// One argument of the exec spec.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecArg {
    pub value: String,
    #[serde(default)]
    pub secret: bool,
}

/// What the exec step inside a player's sandbox runs: java with its arguments (the token among them), in the game
/// folder, its output redacted into `log`, its exit code into `exit`. `Debug` hides every secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecSpec {
    pub program: PathBuf,
    pub args: Vec<SpecArg>,
    pub cwd: PathBuf,
    pub log: PathBuf,
    pub exit: PathBuf,
    /// The plan's environment ([`LaunchPlan::env`]: a pre-1.6 player's join ticket, `PGL_JOIN`), every value
    /// secret: set in the game's environment, redacted from its log, never in `Debug`.
    #[serde(default)]
    pub env: Vec<(String, String)>,
    /// The plan's further redactions ([`LaunchPlan::redact`]).
    #[serde(default)]
    pub redact: Vec<String>,
}

impl std::fmt::Debug for ExecSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let args: Vec<&str> = self
            .args
            .iter()
            .map(|a| if a.secret { "***" } else { a.value.as_str() })
            .collect();
        f.debug_struct("ExecSpec")
            .field("program", &self.program)
            .field("args", &args)
            .field("cwd", &self.cwd)
            .field("log", &self.log)
            .field(
                "env",
                &self.env.iter().map(|(k, _)| (k, "***")).collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl ExecSpec {
    /// From a launch plan (its secret arguments stay secret) plus `extra_jvm` right after the java program.
    pub fn from_plan(
        plan: &LaunchPlan,
        extra_jvm: &[String],
        log: PathBuf,
        exit: PathBuf,
    ) -> ExecSpec {
        let mut args: Vec<SpecArg> = extra_jvm
            .iter()
            .map(|v| SpecArg {
                value: v.clone(),
                secret: false,
            })
            .collect();
        args.extend(plan.args.iter().map(|a| match a {
            Arg::Plain(v) => SpecArg {
                value: v.clone(),
                secret: false,
            },
            Arg::Secret(s) => SpecArg {
                value: s.expose().to_string(),
                secret: true,
            },
        }));
        ExecSpec {
            program: plan.program.clone(),
            args,
            cwd: plan.cwd.clone(),
            log,
            exit,
            env: (plan.env.iter())
                .map(|(k, v)| (k.clone(), v.expose().to_string()))
                .collect(),
            redact: plan.redact.iter().map(|r| r.expose().to_string()).collect(),
        }
    }

    /// Back into a plan for [`crate::launch::spawn`].
    pub fn into_plan(self) -> LaunchPlan {
        LaunchPlan {
            program: self.program,
            args: self
                .args
                .into_iter()
                .map(|a| {
                    if a.secret {
                        Arg::Secret(Secret::new(a.value))
                    } else {
                        Arg::Plain(a.value)
                    }
                })
                .collect(),
            cwd: self.cwd,
            warnings: Vec::new(),
            // The game's own variables are single play's (`launch::plan_in` gives a split player none).
            user_env: Vec::new(),
            env: (self.env.into_iter())
                .map(|(k, v)| (k, Secret::new(v)))
                .collect(),
            redact: self.redact.into_iter().map(Secret::new).collect(),
        }
    }
}

/// Writes a spec (0600, atomically, in its 0700 folder).
pub fn write_spec(path: &Path, spec: &ExecSpec) -> Result<(), String> {
    let text = serde_json::to_vec(spec).map_err(|e| format!("spec: {e}"))?;
    crate::fsutil::write_atomic(path, &text, 0o600).map_err(|e| format!("spec: {e}"))
}

/// Reads a spec once: a regular file of ours, no link, no group or other bits; it is unlinked before it is parsed,
/// so the token is on the runtime tmpfs only until its game starts. Errors never quote the file.
pub fn take_spec(path: &Path) -> Result<ExecSpec, String> {
    use crate::os::fs::{MetadataExt, OpenOptionsExt};
    use std::io::Read;
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let m = f
        .metadata()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !m.is_file() || m.uid() != rustix::process::geteuid().as_raw() || m.mode() & 0o077 != 0 {
        return Err(format!("{}: not a private file of ours", path.display()));
    }
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|_| format!("{}: not a spec", path.display()))
}

/// One player of a session about to start.
#[derive(Debug)]
pub struct SessionPlayer {
    pub slot: Slot,
    /// The game's plan (`launch::plan_in`, bare, in its own folder; the rig's offline plan in the rig).
    pub plan: LaunchPlan,
    pub game_dir: PathBuf,
    /// The redacted log the exec step writes (a new file).
    pub game_log: PathBuf,
    /// The account's name, for the summary.
    pub name: String,
}

/// Everything [`write_session`] needs.
#[derive(Debug)]
pub struct SessionSpec {
    /// The session folder as the processes see it.
    pub dir: SessionDir,
    /// Where its files are written, when the writer sees it elsewhere (the rig writes from outside its sandbox).
    pub host_root: Option<PathBuf>,
    pub players: Vec<SessionPlayer>,
    pub outer: (u32, u32),
    pub layout: Layout,
    /// The launcher binary (agent and exec modes).
    pub exe: PathBuf,
    /// The sway and gamescope programs ([`tool`]).
    pub sway: String,
    pub gamescope: String,
    /// Every player on this chain; `None`: each by its game ([`Chain::of_plan`]).
    pub chain: Option<Chain>,
    pub port_base: u16,
    /// The agent's log; `None`: the session's `split-agent.log`.
    pub log: Option<PathBuf>,
    pub runtime: Option<PathBuf>,
    pub steam_game: Option<u32>,
    pub env: Vec<(String, String)>,
    pub env_remove: Vec<String>,
    /// Render each tile at this size with FSR: only the gamescope chain can ([`Chain::Gamescope`]).
    pub render: Option<(u32, u32)>,
    /// sway's window made full screen ([`AgentPlan::fullscreen`]).
    pub fullscreen: bool,
    /// The players' share files are relayed ([`relay`]): the pad mod's join buttons and its LAN opening on request.
    /// Off when the players run different Minecraft versions ([`lan_join`]): no game then sees another's
    /// world, so none offers a join that cannot work, and none opens its world to LAN. The mod's split module
    /// stays on (tag, no pause on lost focus, no frame caps, session defaults, the lost-pad line).
    pub lan: bool,
    /// The players' keyboard layout ([`AgentPlan::keys`]).
    pub keys: seats::KeyLayout,
}

/// Writes a session's files (folders 0700, files 0600; each player's spec with its token, each pad player's pad
/// file) and returns sway's argv. Nothing is started.
pub fn write_session(spec: &SessionSpec) -> Result<Vec<String>, String> {
    let slots: Vec<Slot> = spec.players.iter().map(|p| p.slot.clone()).collect();
    check_slots(&slots)?;
    let players = u8::try_from(slots.len()).map_err(|_| "too many players")?;
    let tiles = layout_in(players, spec.outer.0, spec.outer.1, spec.layout);
    if spec.layout == Layout::SideBySide && players != 2 {
        return Err(format!(
            "side by side is a two-player layout, not one for {players}"
        ));
    }
    let d = &spec.dir;
    // The same folder seen from the writer.
    let host = SessionDir {
        root: spec.host_root.clone().unwrap_or_else(|| d.root.clone()),
    };
    let on_host = |p: &Path| -> PathBuf {
        match p.strip_prefix(&d.root) {
            Ok(rel) => host.root.join(rel),
            Err(_) => p.to_path_buf(),
        }
    };
    host.create(players)
        .map_err(|e| format!("{}: {e}", host.root.display()))?;
    let io = |what: &Path, e: crate::error::Error| format!("{}: {e}", what.display());
    let w = |path: PathBuf, bytes: &[u8], mode: u32| {
        crate::fsutil::write_atomic(&path, bytes, mode).map_err(|e| io(&path, e))
    };
    let mut agent_slots = Vec::new();
    for (p, tile) in spec.players.iter().zip(&tiles) {
        let n = tile.player;
        // A player with his own keyboard and mouse needs his own X server (the agent's XTEST, [`seats`]).
        let chain = match spec.chain {
            Some(c) => c,
            None if !p.slot.kbm_nodes.is_empty() => Chain::Xwayland,
            None => Chain::of_plan(&p.plan),
        };
        let b = PlayerBox {
            tile: *tile,
            chain,
            render: spec.render,
            gamescope: spec.gamescope.clone(),
            spec_dir: d.launch_of(n),
            exe: spec.exe.clone(),
            spec: d.spec_of(n),
        };
        let argv = argv_player(&b)?;
        let pad = p.slot.pad_nodes.first().map(PathBuf::as_path);
        write_spec(&on_host(&d.spec_of(n)), &player_exec(spec, p, n))?;
        // The pad the game starts with, by its input device; `none` when it cannot be read (the mod then waits
        // for the agent, which writes the pad once it sees it).
        let pad_file = pad.map(|node| {
            let input = input_of(Path::new("/sys/class/input"), node);
            (
                d.pad_file(n),
                input.map(|i| pad_file_text(Some((node, &i)))),
            )
        });
        if let Some((file, text)) = &pad_file {
            w(
                on_host(file),
                text.clone()
                    .unwrap_or_else(|| pad_file_text(None))
                    .as_bytes(),
                0o600,
            )?;
        }
        agent_slots.push(AgentSlot {
            player: n,
            argv,
            chain,
            kbm_nodes: p.slot.kbm_nodes.clone(),
            pads: p.slot.pad_nodes.clone(),
            pad_file: pad_file.map(|(f, _)| f),
            exit: d.exit_of(n),
            game_log: p.game_log.clone(),
            share_files: SHARE_KINDS
                .iter()
                .map(|k| d.share_of(n).join(format!("{k}-{n}.json")))
                .collect(),
        });
    }
    let plan = AgentPlan {
        players,
        layout: spec.layout,
        log: spec.log.clone().unwrap_or_else(|| d.log()),
        outer: spec.outer,
        fullscreen: spec.fullscreen,
        state: d.state(),
        runtime: spec.runtime.clone(),
        pin: pinned(&slots),
        steam_game: spec.steam_game,
        env: spec.env.clone(),
        env_remove: spec.env_remove.clone(),
        slots: agent_slots,
        keys: spec.keys,
        share: spec.lan.then(|| d.share()),
    };
    let json = serde_json::to_vec_pretty(&plan).map_err(|e| e.to_string())?;
    w(on_host(&d.agent_plan()), &json, 0o600)?;
    w(
        on_host(&d.agent_sh()),
        agent_sh(&spec.exe, &d.agent_plan()).as_bytes(),
        0o700,
    )?;
    w(
        on_host(&d.sway_config()),
        sway::config(spec.outer.0, spec.outer.1, &d.agent_sh()).as_bytes(),
        0o600,
    )?;
    Ok(argv_sway(&spec.sway, &d.sway_config()))
}

/// Player `n`'s exec spec: its plan with the session's game properties (its pad, its share folder, the ports).
fn player_exec(spec: &SessionSpec, p: &SessionPlayer, n: u8) -> ExecSpec {
    let d = &spec.dir;
    let pad = p.slot.pad_nodes.first().map(PathBuf::as_path);
    let props = game_props(n, pad, &d.share_of(n), spec.port_base, pad.is_some());
    ExecSpec::from_plan(&p.plan, &props, p.game_log.clone(), d.exit_of(n))
}

/// Writes player `n`'s exec spec again at its spec path (a rejoin, [`rejoin`]): the exec step read and unlinked the
/// first one, so the agent's unchanged argv for that player starts the same game, which joins as the first did.
pub fn rewrite_spec(spec: &SessionSpec, n: u8) -> Result<(), String> {
    let p = spec
        .players
        .iter()
        .find(|p| p.slot.player == n)
        .ok_or_else(|| format!("no player {n}"))?;
    let d = &spec.dir;
    let path = match (&spec.host_root, d.spec_of(n).strip_prefix(&d.root)) {
        (Some(h), Ok(rel)) => h.join(rel),
        _ => d.spec_of(n),
    };
    let mut exec = player_exec(spec, p, n);
    // The exec step opens its log as a new file (`create_new`): every start of the tile gets its own, `<log>-2`, …
    exec.log = next_log(&p.game_log);
    write_spec(&path, &exec)
}

/// The first of `<stem>-2.log`, `<stem>-3.log`, … beside `log` that does not exist yet.
fn next_log(log: &Path) -> PathBuf {
    let stem = log.file_stem().and_then(|s| s.to_str()).unwrap_or("game");
    let ext = log.extension().and_then(|s| s.to_str()).unwrap_or("log");
    (2u32..)
        .map(|k| log.with_file_name(format!("{stem}-{k}.{ext}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| log.to_path_buf())
}

/// The pad mod's share files per player: `world-<N>.json` (a world it offers or opened to LAN) and
/// `join-<N>.json` (its join request as a guest).
pub const SHARE_KINDS: [&str; 2] = ["world", "join"];
/// The largest share file relayed.
const SHARE_MAX: u64 = 64 * 1024;

/// One relay round over `share` (the agent's, every 250 ms): each player's own `world-<N>.json` and
/// `join-<N>.json` (a regular file in `p<N>/`, no link, at most 64 kB) are copied into every other player's folder
/// when they differ, and a copy whose original is gone is removed. Only files named after a folder's owner are
/// read from it, so a game can write what the others see only under its own number; whatever it writes under
/// another number stays in its own folder (it fools only itself) and is overwritten by the next round.
pub fn relay(share: &Path, players: u8) {
    use crate::os::fs::OpenOptionsExt;
    use std::io::Read;
    let own = |n: u8, kind: &str| -> Option<Vec<u8>> {
        let f = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(share.join(format!("p{n}")).join(format!("{kind}-{n}.json")))
            .ok()?;
        let m = f.metadata().ok()?;
        if !m.is_file() || m.len() > SHARE_MAX {
            return None;
        }
        let mut b = Vec::new();
        f.take(SHARE_MAX).read_to_end(&mut b).ok()?;
        Some(b)
    };
    for n in 1..=players {
        for kind in SHARE_KINDS {
            let text = own(n, kind);
            for m in (1..=players).filter(|m| *m != n) {
                let dst = share.join(format!("p{m}")).join(format!("{kind}-{n}.json"));
                match &text {
                    Some(t) => {
                        if std::fs::read(&dst).ok().as_ref() != Some(t) {
                            let _ = crate::fsutil::write_atomic(&dst, t, 0o600);
                        }
                    }
                    None => {
                        let _ = std::fs::remove_file(&dst);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- state and the summary

/// Where a player is, as the agent sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Starting,
    Running,
    Exited,
}

/// `state/p<N>.json`, written atomically by the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerState {
    pub player: u8,
    pub phase: Phase,
    pub pid: Option<u32>,
    /// Java's exit code (from the exec step), when it exited.
    pub code: Option<i32>,
    pub pad_lost: bool,
    pub game_log: PathBuf,
}

/// How one player's game ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Played,
    Crashed {
        code: Option<i32>,
        log: PathBuf,
    },
    PadLost,
    /// Never seen running (the agent stopped first).
    NotStarted,
}

/// A player's outcome from its last state.
pub fn outcome(s: &PlayerState) -> Outcome {
    match (s.phase, s.code) {
        (Phase::Exited, _) if s.pad_lost => Outcome::PadLost,
        // 143: the JVM's exit on SIGTERM, a close the launcher (or the rig) asked for.
        (Phase::Exited, Some(0 | 143)) => Outcome::Played,
        (Phase::Exited, code) => Outcome::Crashed {
            code,
            log: s.game_log.clone(),
        },
        (_, _) if s.pad_lost => Outcome::PadLost,
        (Phase::Starting, _) => Outcome::NotStarted,
        (Phase::Running, _) => Outcome::Crashed {
            code: None,
            log: s.game_log.clone(),
        },
    }
}

/// The summary line of one player, in plain Polish.
pub fn summary_line(player: u8, name: &str, o: &Outcome) -> String {
    match o {
        Outcome::Played => format!("Gracz {player} ({name}): zagrane."),
        Outcome::Crashed { code, log } => format!(
            "Gracz {player} ({name}): gra przerwała się nieoczekiwanie{}. Dziennik: {}",
            code.map(|c| format!(" (kod {c})")).unwrap_or_default(),
            log.display()
        ),
        Outcome::PadLost => format!("Gracz {player} ({name}): pad został rozłączony."),
        Outcome::NotStarted => format!("Gracz {player} ({name}): gra się nie uruchomiła."),
    }
}

/// What the screen shows for a game that was simply played: the player's nick alone (no status word); `None` for an
/// outcome that has something to say, whose full line is shown.
pub fn summary_shown(name: &str, o: &Outcome) -> Option<String> {
    matches!(o, Outcome::Played).then(|| name.to_string())
}

/// [`summary_line`] in English (the launcher's English UI). The launcher's log keeps the Polish
/// line, which the rig reads.
pub fn summary_line_en(player: u8, name: &str, o: &Outcome) -> String {
    match o {
        Outcome::Played => format!("Player {player} ({name}): played."),
        Outcome::Crashed { code, log } => format!(
            "Player {player} ({name}): the game stopped unexpectedly{}. Log: {}",
            code.map(|c| format!(" (code {c})")).unwrap_or_default(),
            log.display()
        ),
        Outcome::PadLost => format!("Player {player} ({name}): the pad was disconnected."),
        Outcome::NotStarted => format!("Player {player} ({name}): the game did not start."),
    }
}

/// Reads every player's state (missing or broken files read as `Starting`).
pub fn read_states(state_dir: &Path, players: u8, game_logs: &[PathBuf]) -> Vec<PlayerState> {
    (1..=players)
        .map(|n| {
            std::fs::read(state_dir.join(format!("p{n}.json")))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_else(|| PlayerState {
                    player: n,
                    phase: Phase::Starting,
                    pid: None,
                    code: None,
                    pad_lost: false,
                    game_log: game_logs
                        .get(usize::from(n) - 1)
                        .cloned()
                        .unwrap_or_default(),
                })
        })
        .collect()
}

/// Writes a state file atomically (0600).
pub fn write_state(state_dir: &Path, s: &PlayerState) -> Result<(), String> {
    let bytes = serde_json::to_vec(s).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic(
        &state_dir.join(format!("p{}.json", s.player)),
        &bytes,
        0o600,
    )
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- which pad pressed A (for S6.6's join screen)

/// Steam's virtual pads' vendor and product (sysfs `id/vendor`, `id/product`).
pub const STEAM_VIRTUAL: (&str, &str) = ("28de", "11ff");
const EV_KEY: u16 = 1;
pub const BTN_SOUTH: u16 = 0x130;

/// One pad node now: its node, name, `uniq` and whether it is Steam's virtual pad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadNode {
    pub node: PathBuf,
    pub name: String,
    pub uniq: String,
    /// The device's `phys` (`usb-0000:0a:00.3-2.3/input0`): the USB port it hangs on, the only thing that tells two
    /// identical pads apart. Empty for Steam's virtual pads.
    pub phys: String,
    pub steam_virtual: bool,
}

impl PadNode {
    /// The pad's port, for the accounts index's "last account per pad" hint: `phys` without its interface
    /// (`usb-0000:0a:00.3-2.3`). `None` without one (Steam's virtual pads: a hint keyed on them would follow
    /// Steam's slot deal, not the pad).
    pub fn port(&self) -> Option<String> {
        port_of(&self.phys)
    }

    /// The pad's key for the "last account per pad" hint: its USB port, or for Steam's virtual pad the model of the
    /// real pad behind it from Steam's info file ([`steam_pad_key`]; `info` = that file's text, when readable).
    pub fn hint_key(&self, info: Option<&str>) -> Option<String> {
        if self.steam_virtual {
            return steam_pad_key(&self.name, info?);
        }
        self.port()
    }
}

/// Steam's file that says which real pad stands behind each of its virtual pads (read on the Deck
/// and the TV PC): the path is in the environment of every program Steam starts.
pub const STEAM_PAD_INFO_ENV: &str = "SteamVirtualGamepadInfo";

/// Steam's virtual pad info file's text: the path [`STEAM_PAD_INFO_ENV`] names, else the same file under `~/.steam/steam`
/// (the Flatpak sees `~/.steam` read-only; whether its symlink reaches the file there is not checked on a device).
pub fn steam_pad_info() -> Option<String> {
    let named = std::env::var_os(STEAM_PAD_INFO_ENV).map(PathBuf::from);
    let home = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".steam/steam/config/virtualgamepadinfo.txt"));
    named
        .into_iter()
        .chain(home)
        .find_map(|p| std::fs::read_to_string(p).ok())
}

/// The slot of a Steam virtual pad from its evdev name (`Microsoft X-Box 360 pad 0` → 0): the `[slot N]` of
/// [`STEAM_PAD_INFO_ENV`]'s file.
pub fn steam_slot(name: &str) -> Option<u32> {
    name.strip_prefix("Microsoft X-Box 360 pad ")?
        .trim()
        .parse()
        .ok()
}

/// Steam's virtual pad slots (`[slot N]` with `VID=0x…` and `PID=0x…`) as (slot, `vvvv:pppp`).
pub fn steam_pad_models(info: &str) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, Option<String>, Option<String>)> = Vec::new();
    for line in info.lines().map(str::trim) {
        if let Some(n) = line
            .strip_prefix("[slot ")
            .and_then(|r| r.strip_suffix(']'))
        {
            if let Ok(n) = n.trim().parse() {
                out.push((n, None, None));
            }
            continue;
        }
        let Some(last) = out.last_mut() else { continue };
        let hex = |v: &str| {
            let v = v.trim().trim_start_matches("0x").trim_start_matches("0X");
            u16::from_str_radix(v, 16).ok().map(|n| format!("{n:04x}"))
        };
        match line.split_once('=') {
            Some(("VID", v)) => last.1 = hex(v),
            Some(("PID", v)) => last.2 = hex(v),
            _ => {}
        }
    }
    out.into_iter()
        .filter_map(|(n, v, p)| Some((n, format!("{}:{}", v?, p?))))
        .collect()
}

/// The key of the "last account per pad" hint for a Steam virtual pad: `steam:vvvv:pppp`, the model of the real
/// pad behind its slot – only while no other slot of Steam's holds the same model. Steam's `handle` is no key: its
/// low bits change with every Steam start and its top digit is the connection order (TV PC: two Flydigi Apex 5 as
/// `0x037d72501764e65c` and `0x137d72501764e65c`), and the slot follows Steam's deal. So two identical pads get no
/// hint, as before; a Deck with a DualSense, or a Flydigi beside an Xbox pad, get one each.
pub fn steam_pad_key(name: &str, info: &str) -> Option<String> {
    let slot = steam_slot(name)?;
    let models = steam_pad_models(info);
    let model = &models.iter().find(|(n, _)| *n == slot)?.1;
    (models.iter().filter(|(_, m)| m == model).count() == 1).then(|| format!("steam:{model}"))
}

/// `phys` without its `/inputN` interface part; `None` when empty.
pub fn port_of(phys: &str) -> Option<String> {
    let root = phys.rsplit_once('/').map_or(phys, |(a, _)| a).trim();
    (!root.is_empty()).then(|| root.to_string())
}

/// The pad nodes of `sys_input` (`/sys/class/input`): event nodes with a joystick sibling (`js*`). While any
/// Steam virtual pad (28de:11ff) exists only those count (the launcher's pad filter, S6.2a: the game sees the
/// source nodes and Steam's both; bind the virtual one only).
pub fn pad_nodes_in(sys_input: &Path) -> Vec<PadNode> {
    let mut all: Vec<PadNode> = std::fs::read_dir(sys_input)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            name.starts_with("event").then_some(())?;
            let dev = e.path().join("device");
            let joystick = std::fs::read_dir(&dev)
                .ok()?
                .flatten()
                .any(|c| c.file_name().to_str().is_some_and(|n| n.starts_with("js")));
            joystick.then_some(())?;
            let read = |f: &str| {
                std::fs::read_to_string(dev.join(f))
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            };
            let id = |f: &str| {
                std::fs::read_to_string(dev.join("id").join(f))
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            };
            Some(PadNode {
                node: PathBuf::from("/dev/input").join(&name),
                name: read("name"),
                uniq: read("uniq"),
                phys: read("phys"),
                steam_virtual: (id("vendor").as_str(), id("product").as_str()) == STEAM_VIRTUAL,
            })
        })
        .collect();
    if all.iter().any(|p| p.steam_virtual) {
        all.retain(|p| p.steam_virtual);
    }
    all.sort_by(|a, b| a.node.cmp(&b.node));
    all
}

/// Each pad node followed by its motion node when it has one ([`motion_sibling`]), so a player's sandbox binds the
/// pad's gyro with the pad (gamepad plan Task 14: the mod reads it beside the pad, on the same clock). A pad without
/// a `uniq` (Steam's virtual pads) gets none.
pub fn with_motion(sys_input: &Path, pad_nodes: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = pad_nodes.to_vec();
    for n in pad_nodes {
        let Some(ev) = n.file_name().and_then(|e| e.to_str()) else {
            continue;
        };
        let uniq = std::fs::read_to_string(sys_input.join(ev).join("device/uniq"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let pad = PadNode {
            node: n.clone(),
            name: String::new(),
            uniq,
            phys: String::new(),
            steam_virtual: false,
        };
        if let Some(m) = motion_sibling(sys_input, &pad).filter(|m| !out.contains(m)) {
            out.push(m);
        }
    }
    out
}

/// A pad's motion node beside `pad` (same `uniq`, name ending in "Motion Sensors" – DualSense, DualShock 4, the
/// Deck's hid-steam – or "IMU" – the Switch Pro's hid-nintendo), to bind with it.
pub fn motion_sibling(sys_input: &Path, pad: &PadNode) -> Option<PathBuf> {
    if pad.uniq.is_empty() {
        return None;
    }
    std::fs::read_dir(sys_input).ok()?.flatten().find_map(|e| {
        let name = e.file_name().to_str()?.to_string();
        name.starts_with("event").then_some(())?;
        let dev = e.path().join("device");
        let r = |f: &str| {
            std::fs::read_to_string(dev.join(f))
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        (r("uniq") == pad.uniq
            && (r("name").ends_with("Motion Sensors") || r("name").ends_with(" IMU")))
        .then(|| PathBuf::from("/dev/input").join(name))
    })
}

/// Whether the keyboard-and-mouse slot can be offered: some keyboard (an event node with key repeat and Enter, no
/// joystick sibling) hangs on a port no pad hangs on. A pad's dongle often adds keyboard and mouse nodes of its own
/// (the Flydigi Apex 5's, the Deck controller's): they share the pad's port and never count. GPUI's key events do not
/// say which keyboard typed, so this is decided per device, not per key.
pub fn keyboard_slot_offered(sys_input: &Path) -> bool {
    // Windows: no sysfs to tell a pad's dongle from a keyboard, and every PC the launcher runs on there has
    // a keyboard; the slot is offered.
    if cfg!(windows) {
        let _ = sys_input;
        return true;
    }
    let read = |dev: &Path, f: &str| {
        std::fs::read_to_string(dev.join(f))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let words = |s: String| -> Vec<u64> {
        s.split_whitespace()
            .rev()
            .filter_map(|w| u64::from_str_radix(w, 16).ok())
            .collect()
    };
    let mut pad_ports = Vec::new();
    let mut keyboards = Vec::new();
    for e in std::fs::read_dir(sys_input).into_iter().flatten().flatten() {
        let Some(name) = e.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !name.starts_with("event") {
            continue;
        }
        let dev = e.path().join("device");
        let joystick = std::fs::read_dir(&dev)
            .into_iter()
            .flatten()
            .flatten()
            .any(|c| c.file_name().to_str().is_some_and(|n| n.starts_with("js")));
        let port = port_of(&read(&dev, "phys"));
        if joystick {
            pad_ports.extend(port);
            continue;
        }
        let ev = words(read(&dev, "capabilities/ev"));
        let key = words(read(&dev, "capabilities/key"));
        let has = |w: &[u64], bit: usize| w.get(bit / 64).is_some_and(|x| x >> (bit % 64) & 1 == 1);
        // EV_KEY (1) and EV_REP (20); KEY_ENTER (28).
        if has(&ev, 1) && has(&ev, 20) && has(&key, 28) {
            keyboards.push(port);
        }
    }
    keyboards
        .iter()
        .any(|k| k.as_ref().is_none_or(|p| !pad_ports.contains(p)))
}

/// A world folder player 1 may quick-play into: a plain folder name of `saves/` (no separator, no `..`, no control
/// characters), at most 255 bytes.
pub fn valid_world_folder(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}

/// A server address every player may quick-play into: `host[:port]` of letters, digits, `.`, `-`, `_`, `:` and
/// brackets (IPv6), at most 253 bytes; never an option (`-…`).
pub fn valid_server_address(addr: &str) -> bool {
    !addr.is_empty()
        && addr.len() <= 253
        && !addr.starts_with('-')
        && addr
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c))
}

/// The quick-play arguments of player `player` (1-based) for a session that starts in `world` (`None`: title
/// screens). A world is player 1's alone (the others join it from their title screens); a server is everyone's.
/// `minecraft` and `args` are that player's game (players may run different versions): quick play came with
/// 1.20; a 1.6–1.19 game joins a server with `--server`/`--port`, and an older one (positional arguments only, no
/// `--gameDir` among `args`) or a world on anything before 1.20 gets nothing – its title screen.
pub fn quick_play_args(
    player: u8,
    world: Option<&QuickPlay>,
    minecraft: &str,
    args: &[String],
) -> Vec<String> {
    let named = args.iter().any(|a| a == "--gameDir");
    let quick = named && has_quick_play(minecraft);
    match world {
        Some(QuickPlay::World(folder)) if player == 1 && quick => {
            vec!["--quickPlaySingleplayer".into(), folder.clone()]
        }
        Some(QuickPlay::Server(addr)) if quick => {
            vec!["--quickPlayMultiplayer".into(), addr.clone()]
        }
        Some(QuickPlay::Server(addr)) if named => {
            let (host, port) = split_address(addr);
            let mut v = vec!["--server".into(), host];
            if let Some(port) = port {
                v.extend(["--port".into(), port]);
            }
            v
        }
        _ => Vec::new(),
    }
}

/// The game argument our pad jar reads to join a server once the game's first resource load is over (its
/// `LateJoin`): given instead of `--server`/`--port` to a game that [`connects_too_early`]. Minecraft's `Main` lets
/// unknown options through ("Completely ignored arguments"), so a game without the jar just shows its title screen.
pub const LATE_JOIN_ARG: &str = "--playergencyJoin";

/// Whether Minecraft `id` crashes when it is started with `--server`: it connects from its constructor, during its
/// first resource load, and dies drawing the world or the connect screen before their resources exist. Measured with
/// vanilla through `scripts/xver-join.sh` without a hold (oldgui5: "Tesselating block in world" on 1.14.4, 1.15.2 and
/// 1.16.5 on Java 8 and 17; oldgui6: 1.14, 20w45a, 1.17.1, 1.18, 1.18.2, 21w37a, 22w11a, 22w15a, 22w18a and 1.19 crash
/// too, 21w11a/21w18a/21w19a already on the connect screen, "Rendering screen"; 1.13.2, 1.19.2, 1.19.4 and 1.20.1
/// join). javap: 1.19.1-pre6 moved the connect out of the constructor into its own method run after the load (pre5
/// and rc1, which came between pre2 and pre3, still connect from it). So: 1.14–1.19 with their pre-releases and release
/// candidates, 1.19.1-pre1–pre5 and 1.19.1-rc1, and the weekly snapshots 18w43a (the first 1.14 one) to
/// [`LAST_EARLY_SNAPSHOT`].
pub fn connects_too_early(id: &str) -> bool {
    let mut parts = id.split(['.', '-', ' ']);
    match (parts.next(), parts.next()) {
        (Some("1"), Some(minor)) => match minor.parse::<u32>() {
            Ok(14..=18) => true,
            Ok(19) => {
                // 1.19 and its pre-releases and rcs; of 1.19.1 only pre1–pre5 and rc1.
                let rest = &id[id.find("19").map_or(0, |i| i + 2)..];
                match rest.strip_prefix(".1-") {
                    Some(tail) => {
                        let n = |p: &str| tail.strip_prefix(p).and_then(|n| n.parse::<u32>().ok());
                        n("pre").is_some_and(|n| n <= 5) || n("rc") == Some(1)
                    }
                    None => !rest.starts_with('.'),
                }
            }
            _ => false,
        },
        (Some(first), _) if first.contains('w') => {
            let week = |s: &str| {
                let (yy, ww) = s.split_once('w')?;
                let ww: String = ww.chars().take_while(char::is_ascii_digit).collect();
                Some((yy.parse::<u32>().ok()?, ww.parse::<u32>().ok()?))
            };
            match (week(first), week(LAST_EARLY_SNAPSHOT)) {
                (Some(w), Some(last)) => w >= (18, 43) && w <= last,
                _ => false,
            }
        }
        _ => false,
    }
}

/// The newest weekly snapshot that [`connects_too_early`] (22w24a, the 1.19.1 snapshot).
pub const LAST_EARLY_SNAPSHOT: &str = "22w24a";

/// The server-join arguments a player's game really gets (single play's LAN join and split): [`quick_play_args`],
/// except for a game that [`connects_too_early`], which gets [`LATE_JOIN_ARG`] when our pad jar is in it
/// (`joins_late`: `pad::joins_late`) and nothing without it – the caller refuses then rather than start a game that
/// crashes.
pub fn join_args(
    player: u8,
    world: Option<&QuickPlay>,
    minecraft: &str,
    args: &[String],
    joins_late: bool,
) -> Vec<String> {
    match world {
        Some(QuickPlay::Server(addr)) if connects_too_early(minecraft) => {
            if joins_late && args.iter().any(|a| a == "--gameDir") {
                vec![LATE_JOIN_ARG.into(), addr.clone()]
            } else {
                Vec::new()
            }
        }
        _ => quick_play_args(player, world, minecraft, args),
    }
}

/// Whether Minecraft `id` takes `--quickPlay…` (1.20 and newer, the year-numbered releases, every snapshot named
/// by week from 23w14a): only a `1.N[.M]` release below 1.20 or an Alpha/Beta/pre-release-era id does not.
pub fn has_quick_play(id: &str) -> bool {
    let mut parts = id.split(['.', '-', ' ']);
    match (parts.next(), parts.next()) {
        (Some("1"), Some(minor)) => minor.parse::<u32>().is_ok_and(|m| m >= 20),
        (Some(first), _) if first.contains('w') => {
            // A weekly snapshot `YYwWWx`: 23w14a was the first with quick play.
            let (yy, ww) = first.split_once('w').unwrap_or(("", ""));
            let ww: String = ww.chars().take_while(char::is_ascii_digit).collect();
            match (yy.parse::<u32>(), ww.parse::<u32>()) {
                (Ok(y), Ok(w)) => y > 23 || (y == 23 && w >= 14),
                _ => false,
            }
        }
        (Some(first), _) => first.parse::<u32>().is_ok_and(|y| y >= 24),
        _ => false,
    }
}

/// `host[:port]` (an IPv6 literal in brackets keeps its colons) as the host and the port, if any.
fn split_address(addr: &str) -> (String, Option<String>) {
    if let Some(rest) = addr.strip_prefix('[')
        && let Some((host, tail)) = rest.split_once(']')
    {
        let port = tail.strip_prefix(':').map(str::to_string);
        return (host.to_string(), port);
    }
    match addr.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.bytes().all(|b| b.is_ascii_digit()) => {
            (h.to_string(), Some(p.to_string()))
        }
        _ => (addr.to_string(), None),
    }
}

/// Where a session's games start, checked ([`valid_world_folder`], [`valid_server_address`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickPlay {
    World(String),
    Server(String),
}

/// One node's `(type, code, value)` events in one window.
pub type NodeEvents = (PathBuf, Vec<(u16, u16, i32)>);

/// The press-A judge: given each node's events in one window, the one node that saw A pressed. Two nodes at once
/// is an error (one pad reaching two players: stop, S6.2a); none is `None` (try again: Steam feeds a new game's
/// virtual pads only after a moment).
pub fn pressed_of(events: &[NodeEvents]) -> Result<Option<PathBuf>, String> {
    let hits: Vec<&PathBuf> = events
        .iter()
        .filter(|(_, ev)| {
            ev.iter()
                .any(|&(t, c, v)| t == EV_KEY && c == BTN_SOUTH && v == 1)
        })
        .map(|(n, _)| n)
        .collect();
    match hits.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some((*one).clone())),
        many => Err(format!("A came from {} pads at once", many.len())),
    }
}

/// Which of `nodes` A is pressed on next, within `timeout` (raw `input_event` reads, non-blocking, 20 ms polls).
/// The core function S6.6's „Naciśnij A” screen calls over [`pad_nodes_in`]'s set.
pub fn which_pad_pressed(
    nodes: &[PathBuf],
    timeout: std::time::Duration,
) -> Result<Option<PathBuf>, String> {
    use crate::os::fs::OpenOptionsExt;
    use std::io::Read;
    let mut open: Vec<(PathBuf, std::fs::File)> = nodes
        .iter()
        .filter_map(|n| {
            std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(n)
                .ok()
                .map(|f| (n.clone(), f))
        })
        .collect();
    let drain = |f: &mut std::fs::File| {
        let mut out = Vec::new();
        let mut buf = [0u8; 24 * 64];
        while let Ok(n) = f.read(&mut buf) {
            if n == 0 {
                break;
            }
            for c in buf[..n].as_chunks::<24>().0 {
                out.push((
                    u16::from_ne_bytes([c[16], c[17]]),
                    u16::from_ne_bytes([c[18], c[19]]),
                    i32::from_ne_bytes([c[20], c[21], c[22], c[23]]),
                ));
            }
        }
        out
    };
    for (_, f) in open.iter_mut() {
        drain(f);
    }
    let start = std::time::Instant::now();
    loop {
        let events: Vec<NodeEvents> = open
            .iter_mut()
            .map(|(n, f)| (n.clone(), drain(f)))
            .collect();
        if let Some(n) = pressed_of(&events)? {
            return Ok(Some(n));
        }
        if start.elapsed() >= timeout {
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

pub mod direct;
pub mod padwake;
pub mod rejoin;
pub mod seats;
pub mod sway;
pub mod x11;

#[cfg(test)]
mod tests;
