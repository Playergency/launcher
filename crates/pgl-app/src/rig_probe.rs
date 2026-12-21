//! The test rig's state probe: with `PGL_RIG_STATE=<absolute path>` the shell appends one JSON
//! line to that file each time what is on screen changes (screen, message, focus and where it
//! is drawn, language, window size, rem). The rig asserts pad navigation from it instead of
//! reading the screen. Only the rig sets the variable; without it nothing is written.
//!
//! The line holds names and numbers only: a screen's name, a message's kind, a focus id. Never
//! a text, an account name, a code or a path.
//!
//! Behind the same gate, `PGL_RIG_NAV=<absolute path>` names a FIFO the rig made (this user's,
//! mode 0600) from which navigation words arrive, one per line, as if from a pad: the rig's CI
//! run has no `/dev/uinput` for a virtual pad. Without both variables nothing is opened.

use pgl_core::os::fs::{MetadataExt as _, OpenOptionsExt as _};
use pgl_core::os::{libc, rustix};
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    Bounds, Div, IntoElement, ParentElement as _, Pixels, Stateful, Styled as _, canvas, rems,
};
use serde::Serialize;

use crate::backend::SteamOutcome;
use crate::focus::FocusId;
use crate::i18n::Lang;
use crate::input::{Dir, NavInput, PadEvent};
use crate::state::{AppState, Hero, Modal, Screen, SteamView};
use crate::theme;

/// Where the probe writes; only the rig sets it.
pub const STATE_ENV: &str = "PGL_RIG_STATE";

/// The rig's navigation FIFO; read only while [`STATE_ENV`] is set too.
pub const NAV_ENV: &str = "PGL_RIG_NAV";

/// The longest line the nav FIFO may carry; a longer one is dropped whole.
const NAV_LINE_MAX: usize = 32;

/// The node a `kb:` word on the nav FIFO comes from: the split setup takes it as the keyboard and mouse
/// player's input (`Who::Keyboard`), as a real keyboard's Enter and arrows. No pad's `devpath` looks like it.
pub const KEYBOARD_NODE: &str = "rig:keyboard";

/// A nav FIFO line: a word for the launcher as any pad, or `kb:` and a word for the split setup's keyboard player.
pub fn nav_line(line: &str) -> Option<PadEvent> {
    match line.strip_prefix("kb:") {
        Some(word) => nav_word(word).map(|n| PadEvent::NavOf(KEYBOARD_NODE.into(), n)),
        None => nav_word(line).map(PadEvent::Nav),
    }
}

/// A navigation word as the rig writes it (`pgl-rig`'s `NAV_WORDS`).
pub fn nav_word(word: &str) -> Option<NavInput> {
    Some(match word {
        "up" => NavInput::Move(Dir::Up),
        "down" => NavInput::Move(Dir::Down),
        "left" => NavInput::Move(Dir::Left),
        "right" => NavInput::Move(Dir::Right),
        "accept" => NavInput::Accept,
        "back" => NavInput::Back,
        "menu" => NavInput::Menu,
        "prevtab" => NavInput::PrevTab,
        "nexttab" => NavInput::NextTab,
        "options" => NavInput::Options,
        _ => return None,
    })
}

/// Opens the nav FIFO for reading. Read and write (`O_RDWR`), so it never sees an end of file while
/// the rig is between two writes and the open never waits for a writer (allowed on the rig's
/// read-only bind: a FIFO is not written through its file system). Never through a link, and
/// checked on the open descriptor: a FIFO of this user's, mode 0600. Anything else is refused.
pub fn open_nav(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    // Nothing but a FIFO is ever opened (some devices act on open); the descriptor is checked again below.
    if !pgl_core::os::fs::FileTypeExt::is_fifo(&std::fs::symlink_metadata(path)?.file_type()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "refused: not a FIFO",
        ));
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    let fifo = pgl_core::os::fs::FileTypeExt::is_fifo(&meta.file_type());
    let mine = meta.uid() == rustix::process::getuid().as_raw();
    if !fifo || !mine || meta.mode() & 0o7777 != 0o600 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "refused: {} (want this user's FIFO, 0600; owner {} mode {:o})",
                if fifo { "a FIFO" } else { "not a FIFO" },
                meta.uid(),
                meta.mode() & 0o7777
            ),
        ));
    }
    // Opened without waiting; read blocking from here on.
    rustix::fs::fcntl_setfl(&file, rustix::fs::OFlags::empty())?;
    Ok(file)
}

/// Starts the nav reader when [`STATE_ENV`] and [`NAV_ENV`] are both absolute paths; `None`
/// (nothing opened) otherwise. Each known word becomes a pad navigation input on `tx`; unknown and
/// overlong lines are dropped.
pub fn spawn_nav(
    tx: async_channel::Sender<PadEvent>,
) -> Option<std::io::Result<std::thread::JoinHandle<()>>> {
    spawn_nav_from(|k| std::env::var_os(k), tx)
}

/// [`spawn_nav`] with the environment given.
pub fn spawn_nav_from(
    env: impl Fn(&str) -> Option<OsString>,
    tx: async_channel::Sender<PadEvent>,
) -> Option<std::io::Result<std::thread::JoinHandle<()>>> {
    let absolute = |k: &str| env(k).map(PathBuf::from).filter(|p| p.is_absolute());
    absolute(STATE_ENV)?;
    let path = absolute(NAV_ENV)?;
    Some(open_nav(&path).and_then(|file| {
        std::thread::Builder::new()
            .name("rig-nav".into())
            .spawn(move || read_nav(file, &tx))
    }))
}

fn read_nav(mut file: std::fs::File, tx: &async_channel::Sender<PadEvent>) {
    use std::io::Read as _;
    let mut line: Vec<u8> = Vec::new();
    let mut overlong = false;
    let mut buf = [0u8; 256];
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                eprintln!("{NAV_ENV}: {e}");
                return;
            }
        };
        for &b in &buf[..n] {
            if b != b'\n' {
                if line.len() < NAV_LINE_MAX {
                    line.push(b);
                } else {
                    overlong = true;
                }
                continue;
            }
            let word = std::str::from_utf8(&line).ok().filter(|_| !overlong);
            match word.and_then(nav_line) {
                Some(event) => {
                    if tx.send_blocking(event).is_err() {
                        return;
                    }
                }
                None => eprintln!("{NAV_ENV}: dropped a line that is not a navigation word"),
            }
            line.clear();
            overlong = false;
        }
    }
}

/// One state as the rig sees it. `focus_bounds` (x, y, width, height) and `viewport` are in
/// logical px, as GPUI lays out; `t_ns` is `CLOCK_MONOTONIC`, the clock of the rig's pad
/// timings. `scenario` is the demo scenario playing (`None` outside a scenario demo) and
/// `epoch` counts its starts (1 at the start, one more per switch): a new epoch always gives a
/// new line, so the rig sees a switch land even when the screen looks the same.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StateLine<'a> {
    pub screen: &'a str,
    pub modal: Option<&'a str>,
    pub focus: String,
    pub focus_bounds: [f32; 4],
    pub lang: &'a str,
    pub viewport: [f32; 2],
    pub rem: f32,
    pub scenario: Option<String>,
    pub epoch: u32,
    /// On Home, what the Java tile is doing ([`hero_name`]); `None` on every other screen. A
    /// path that only changes the tile (A on Play: "starting") shows in the line by this.
    pub hero: Option<&'a str>,
    /// On the Steam screen, how far adding to Steam got ([`steam_name`]); `None` on every
    /// other screen. An answer changes only what is said under the buttons, so this is what
    /// shows in the line that it arrived.
    pub steam: Option<&'a str>,
    pub t_ns: u64,
}

/// The open probe file and the last line written (without its time).
#[derive(Debug)]
pub struct Probe {
    path: PathBuf,
    last: RefCell<Option<String>>,
}

impl Probe {
    /// The probe when [`STATE_ENV`] names an absolute path, else `None`.
    pub fn from_env() -> Option<Probe> {
        Self::from_value(std::env::var_os(STATE_ENV))
    }

    /// The probe writing to `path` when it is absolute, whatever the environment says.
    pub fn at(path: impl Into<PathBuf>) -> Option<Probe> {
        Self::from_value(Some(path.into().into_os_string()))
    }

    fn from_value(value: Option<OsString>) -> Option<Probe> {
        let path = PathBuf::from(value?);
        path.is_absolute().then(|| Probe {
            path,
            last: RefCell::new(None),
        })
    }

    /// Appends `s` as one line (the file is created 0600), unless it equals the last line
    /// written apart from its time. A failed write is reported once per change, never fatal.
    /// A file that is not this user's, or that others may read or write, is refused (its mode
    /// is only set when the probe creates it).
    pub fn record(&self, s: &StateLine) {
        let timeless = StateLine {
            t_ns: 0,
            ..s.clone()
        };
        let Ok(key) = serde_json::to_string(&timeless) else {
            return;
        };
        if self.last.borrow().as_deref() == Some(key.as_str()) {
            return;
        }
        if let Ok(line) = serde_json::to_string(s) {
            self.append(&line);
        }
        *self.last.borrow_mut() = Some(key);
    }

    /// One pad event as the shell received it (`{"pad": "<event>", "t_ns": …}`), into `<state file>.pads` beside the
    /// state lines (whose readers expect state lines only), so the rig sees each navigation the pad gave and from which
    /// node, not only the focus it ended on (W7: one RB under Steam Input made two tab steps). Names and numbers only,
    /// like the state lines: a pad's node and name, a navigation word.
    pub fn pad(&self, event: &PadEvent) {
        #[derive(Serialize)]
        struct PadLine {
            pad: String,
            t_ns: u64,
        }
        if let Ok(line) = serde_json::to_string(&PadLine {
            pad: format!("{event:?}"),
            t_ns: monotonic_ns(),
        }) {
            let mut pads = self.path.clone().into_os_string();
            pads.push(".pads");
            append_to(std::path::Path::new(&pads), &line);
        }
    }

    fn append(&self, line: &str) {
        append_to(&self.path, line);
    }
}

/// Appends one line to `path` (the file is created 0600); refused for a file that is not this user's or that others
/// may read or write. A failed write is reported, never fatal.
fn append_to(path: &std::path::Path, line: &str) {
    let write = || -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            // Never through a link someone put at the path.
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let meta = file.metadata()?;
        let mine = meta.uid() == rustix::process::getuid().as_raw();
        if !mine || meta.mode() & 0o077 != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "refused: owner {} mode {:o} (want this user's, 0600)",
                    meta.uid(),
                    meta.mode() & 0o7777
                ),
            ));
        }
        file.write_all(format!("{line}\n").as_bytes())
    };
    if let Err(e) = write() {
        eprintln!("{STATE_ENV} {}: {e}", path.display());
    }
}

/// The shell's side of the probe. Bounds exist only after layout, so the line is written from
/// the frame's prepaint: the focused item marks its bounds ([`Hook::mark`]), and a last,
/// empty element over the whole window ([`Hook::recorder`]), prepainted after everything
/// else, writes the line with them.
#[derive(Clone)]
pub struct Hook {
    probe: Rc<Probe>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Hook {
    /// The hook when [`STATE_ENV`] is set (see [`Probe::from_env`]).
    pub fn from_env() -> Option<Hook> {
        Probe::from_env().map(Hook::new)
    }

    /// The hook writing to `path` (absolute), whatever the environment says: for tests.
    pub fn at(path: impl Into<PathBuf>) -> Option<Hook> {
        Probe::at(path).map(Hook::new)
    }

    /// One pad event into the probe file ([`Probe::pad`]).
    pub fn pad(&self, event: &PadEvent) {
        self.probe.pad(event);
    }

    fn new(probe: Probe) -> Hook {
        Hook {
            probe: Rc::new(probe),
            bounds: Rc::new(Cell::new(None)),
        }
    }

    /// Adds an invisible layer over `el` (the focused item) that notes its bounds. An absolute
    /// child is placed inside the border, and every focusable widget has the focus border
    /// (`widgets::control`), so the layer reaches out by that much: the bounds are the whole
    /// widget, the ring included.
    pub fn mark(&self, el: Stateful<Div>) -> Stateful<Div> {
        let bounds = self.bounds.clone();
        let out = rems(-theme::focus_border().0);
        el.child(
            canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                .absolute()
                .top(out)
                .left(out)
                .right(out)
                .bottom(out),
        )
    }

    /// The window's last child: writes the state's line once the frame is laid out. An item
    /// that marked nothing this frame (a diagnostics grid tile) is reported with zero bounds.
    pub fn recorder(
        &self,
        state: &AppState,
        viewport: [f32; 2],
        rem: f32,
    ) -> impl IntoElement + use<> {
        self.bounds.set(None);
        let (probe, bounds) = (self.probe.clone(), self.bounds.clone());
        let parts = Parts::of(state);
        canvas(
            move |_, _, _| {
                let focus_bounds = bounds.get().map_or([0.0; 4], |b| {
                    [
                        b.origin.x.as_f32(),
                        b.origin.y.as_f32(),
                        b.size.width.as_f32(),
                        b.size.height.as_f32(),
                    ]
                });
                probe.record(&parts.line(focus_bounds, viewport, rem, monotonic_ns()));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

/// What a state line takes from the state itself (the rest comes from the frame).
#[derive(Debug, Clone)]
pub struct Parts {
    screen: String,
    modal: Option<&'static str>,
    focus: String,
    lang: &'static str,
    scenario: Option<String>,
    epoch: u32,
    hero: Option<&'static str>,
    steam: Option<&'static str>,
}

impl Parts {
    pub fn of(state: &AppState) -> Parts {
        Parts {
            // A shell page is a screen of its own here (`LibraryMods`), as in `shots.toml`.
            screen: match state.screen() {
                Screen::Library(page) => format!("Library{page:?}"),
                screen => format!("{screen:?}"),
            },
            modal: state.modal().map(modal_name),
            focus: focus_name(state.focus.current()),
            lang: match state.lang {
                Lang::Pl => "pl",
                Lang::En => "en",
            },
            scenario: state.scenario.clone(),
            epoch: state.epoch,
            hero: (state.screen() == Screen::Home).then(|| hero_name(state.hero())),
            steam: (state.screen() == Screen::Steam).then(|| steam_name(&state.steam)),
        }
    }

    /// The line with the frame's facts.
    pub fn line(
        &self,
        focus_bounds: [f32; 4],
        viewport: [f32; 2],
        rem: f32,
        t_ns: u64,
    ) -> StateLine<'_> {
        StateLine {
            screen: &self.screen,
            modal: self.modal,
            focus: self.focus.clone(),
            focus_bounds,
            lang: self.lang,
            viewport,
            rem,
            scenario: self.scenario.clone(),
            epoch: self.epoch,
            hero: self.hero,
            steam: self.steam,
            t_ns,
        }
    }
}

/// `java#0`: a focus id as the rig's screen matrix names it.
pub fn focus_name(id: FocusId) -> String {
    format!("{}#{}", id.name, id.index)
}

/// What the Java tile on Home is doing, by name: `checking`, `no-game`, `sign-in`, `install`, `update`,
/// `repair`, `play`, `crashed` (ready, after a game that ended with an error), `starting`,
/// `updating-java`, `installing` (also an update or a repair at work), `running`. Never a
/// number or a text.
pub fn hero_name(hero: Hero) -> &'static str {
    match hero {
        Hero::Checking => "checking",
        Hero::NoGame => "no-game",
        Hero::SignIn => "sign-in",
        Hero::Install => "install",
        Hero::Update => "update",
        Hero::Repair => "repair",
        Hero::Play => "play",
        Hero::Crashed(_) => "crashed",
        Hero::Starting => "starting",
        Hero::UpdatingJava(_) => "updating-java",
        Hero::Installing(_) => "installing",
        Hero::Launching => "launching",
        Hero::Running => "running",
    }
}

/// The kind of an open message, never its text.
pub fn modal_name(modal: &Modal) -> &'static str {
    match modal {
        Modal::ConfirmLogout => "ConfirmLogout",
        Modal::ConfirmRemoveAccount { .. } => "ConfirmRemoveAccount",
        Modal::OfferSteam => "OfferSteam",
        Modal::UpdateOffer => "UpdateOffer",
        Modal::UpdateReady => "UpdateReady",
        Modal::ConfirmSteamRestart => "ConfirmSteamRestart",
        Modal::ConfirmRepair => "ConfirmRepair",
        Modal::ConfirmRestoreVersions => "ConfirmRestoreVersions",
        Modal::Failure(_) => "Failure",
        Modal::Missing(_) => "Missing",
        Modal::Mods(_) => "Mods",
        Modal::ConfirmStopGame => "ConfirmStopGame",
        Modal::Info(_) => "Info",
        Modal::Qr(_) => "Qr",
        Modal::Library(_) => "Library",
        Modal::Card(_) => "Card",
        Modal::VersionPick => "VersionPick",
    }
}

/// `CLOCK_MONOTONIC` now, in nanoseconds.
pub fn monotonic_ns() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    u64::try_from(t.tv_sec).unwrap_or(0) * 1_000_000_000 + u64::try_from(t.tv_nsec).unwrap_or(0)
}

/// How far adding to Steam got, by name: `idle` (nothing asked since the screen opened),
/// `working`, `closing` (Steam is closed first), or how it ended: `applied`, `flatpak-only`,
/// `desktop-only`, `no-steam`, `timed-out`. Never an account or a path.
pub fn steam_name(view: &SteamView) -> &'static str {
    match view {
        SteamView::Idle => "idle",
        SteamView::Working { closing: false } => "working",
        SteamView::Working { closing: true } => "closing",
        SteamView::Done(outcome) => match outcome {
            SteamOutcome::Applied { .. } => "applied",
            SteamOutcome::FlatpakOnly { .. } => "flatpak-only",
            // Asked as a question at once; never kept as the screen's state.
            SteamOutcome::NeedsRestart => "needs-restart",
            SteamOutcome::DesktopOnly => "desktop-only",
            SteamOutcome::NoSteam => "no-steam",
            SteamOutcome::ShutdownTimedOut => "timed-out",
            SteamOutcome::AccountUnknown => "account-unknown",
        },
    }
}

/// Where a pad path from Home leads, as the probe would name it: the launcher opened on demo scenario `scenario`
/// (frozen, its answers immediate, the library's requests answered by the live demo's sample services), then each of
/// `steps` pressed on the pad (`up down left right accept back menu prevtab nexttab`, the rig's words). The rig's
/// screen matrix proves its paths with it in `cargo test`, not only on a real machine.
pub fn walk(scenario: &str, steps: &[&str]) -> Result<Walked, String> {
    use crate::backend::Cmd;
    use crate::backend::demo::{Scenario, frozen_clock};
    use crate::input::{Dir, NavInput, PadEvent};
    use crate::state::Msg;
    let scenario: Scenario = scenario.parse()?;
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let svc = crate::library::Services::demo(scratch.path());
    let mut state = AppState::new(&crate::settings::AppSettings::default());
    state.demo = true;
    state.begin_scenario(&scenario, frozen_clock());
    let serve = |state: &mut AppState, mut queue: Vec<Cmd>| {
        for _ in 0..8 {
            for cmd in std::mem::take(&mut queue) {
                for (_, event) in scenario.answer(&cmd) {
                    queue.extend(state.update(Msg::Backend(event)));
                }
            }
            for r in state.take_library_requests() {
                for e in svc.serve(r) {
                    queue.extend(state.update(Msg::Library(e)));
                }
            }
        }
    };
    serve(&mut state, vec![Cmd::Refresh]);
    for step in steps {
        let nav = match *step {
            "up" => NavInput::Move(Dir::Up),
            "down" => NavInput::Move(Dir::Down),
            "left" => NavInput::Move(Dir::Left),
            "right" => NavInput::Move(Dir::Right),
            "accept" => NavInput::Accept,
            "back" => NavInput::Back,
            "menu" => NavInput::Menu,
            "prevtab" => NavInput::PrevTab,
            "nexttab" => NavInput::NextTab,
            other => return Err(format!("no pad step {other:?}")),
        };
        let cmds = state.update(Msg::Pad(PadEvent::Nav(nav)));
        serve(&mut state, cmds);
    }
    let parts = Parts::of(&state);
    Ok(Walked {
        screen: parts.screen,
        focus: parts.focus,
        modal: parts.modal,
        hero: parts.hero,
    })
}

/// What [`walk`] ended on: the screen (`LibraryMods` for a shell page), the focus (`java#0`), the open message and,
/// on Home, the Java tile's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walked {
    pub screen: String,
    pub focus: String,
    pub modal: Option<&'static str>,
    pub hero: Option<&'static str>,
}

#[cfg(test)]
mod tests {
    /// A pad path from Home ends where the launcher took it: nowhere (Home, the tile), Konto, Ustawienia, a wrong
    /// word.
    #[test]
    fn walk_follows_a_pad_path_from_home() {
        let home = walk("ready", &[]).unwrap();
        assert_eq!(
            (home.screen.as_str(), home.focus.as_str()),
            ("Home", "java#0")
        );
        assert_eq!((home.modal, home.hero), (None, Some("play")));
        let account = walk("ready", &["down", "accept"]).unwrap();
        assert_eq!(account.screen, "Account");
        let settings = walk("ready", &["down", "right", "accept"]).unwrap();
        assert_eq!(settings.screen, "Settings");
        assert_eq!(settings.focus, "open-account#0");
        assert!(walk("ready", &["jump"]).is_err());
        assert!(walk("no-such-scenario", &[]).is_err());
    }

    use super::*;
    #[cfg(unix)]
    use pgl_core::os::fs::PermissionsExt as _;

    fn line(focus: &str, t_ns: u64) -> StateLine<'static> {
        StateLine {
            screen: "Home",
            modal: None,
            focus: focus.into(),
            focus_bounds: [10.0, 20.0, 300.0, 80.0],
            lang: "pl",
            viewport: [1280.0, 800.0],
            rem: 16.0,
            scenario: Some("ready".into()),
            epoch: 1,
            hero: Some("play"),
            steam: None,
            t_ns,
        }
    }

    #[test]
    fn probe_off_without_env() {
        assert!(Probe::from_value(None).is_none());
        // A relative path would land wherever the app was started: refused.
        assert!(Probe::from_value(Some("state.jsonl".into())).is_none());
        assert!(Probe::from_value(Some("".into())).is_none());
        let abs = std::env::temp_dir().join("x").join("state.jsonl");
        assert!(Probe::from_value(Some(abs.into_os_string())).is_some());
        // The test process is not run by the rig.
        if std::env::var_os(STATE_ENV).is_none() {
            assert!(Probe::from_env().is_none());
        }
    }

    #[test]
    fn probe_line_has_no_secret_fields() {
        let value = serde_json::to_value(line("java#0", 5)).expect("serialises");
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "epoch",
                "focus",
                "focus_bounds",
                "hero",
                "lang",
                "modal",
                "rem",
                "scenario",
                "screen",
                "steam",
                "t_ns",
                "viewport"
            ]
        );
    }

    #[test]
    fn probe_writes_only_on_change() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.jsonl");
        let probe = Probe::from_value(Some(path.clone().into())).expect("absolute");
        probe.record(&line("java#0", 1));
        // Only the time differs: nothing new.
        probe.record(&line("java#0", 2));
        probe.record(&line("account#0", 3));
        probe.record(&line("account#0", 4));
        probe.record(&line("java#0", 5));
        let text = std::fs::read_to_string(&path).expect("written");
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        let seen: Vec<(&str, u64)> = lines
            .iter()
            .map(|v| {
                (
                    v["focus"].as_str().expect("focus"),
                    v["t_ns"].as_u64().expect("t_ns"),
                )
            })
            .collect();
        assert_eq!(seen, [("java#0", 1), ("account#0", 3), ("java#0", 5)]);
        assert_eq!(lines[0]["modal"], serde_json::Value::Null);
        assert_eq!(lines[0]["focus_bounds"][2], 300.0);
        pgl_core::testing::assert_mode(&path, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn probe_never_follows_a_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("elsewhere");
        std::fs::write(&target, "").expect("write");
        let path = dir.path().join("state.jsonl");
        std::os::unix::fs::symlink(&target, &path).expect("symlink");
        let probe = Probe::from_value(Some(path.into())).expect("absolute");
        probe.record(&line("java#0", 1));
        assert_eq!(std::fs::read_to_string(&target).expect("read"), "");
    }

    #[cfg(unix)]
    #[test]
    fn probe_refuses_a_file_others_may_read() {
        use pgl_core::os::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.jsonl");
        std::fs::write(&path, "").expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let probe = Probe::from_value(Some(path.clone().into())).expect("absolute");
        probe.record(&line("java#0", 1));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "");
        // At 0600 the same file is written.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        probe.record(&line("account#0", 2));
        assert_eq!(
            std::fs::read_to_string(&path)
                .expect("read")
                .lines()
                .count(),
            1
        );
    }

    #[test]
    fn monotonic_time_moves_forward() {
        let a = monotonic_ns();
        let b = monotonic_ns();
        assert!(a > 0 && b >= a);
    }

    // ------------------------------------------------------------ nav

    #[cfg(unix)]
    fn fifo(dir: &std::path::Path, mode: u32) -> PathBuf {
        let path = dir.join("nav");
        let ok = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .expect("mkfifo")
            .success();
        assert!(ok);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
        path
    }

    #[cfg(unix)]
    #[test]
    fn nav_is_inert_without_the_probe_gate() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = fifo(dir.path(), 0o600);
        let (tx, _rx) = async_channel::unbounded();
        let only_nav = |k: &str| (k == NAV_ENV).then(|| path.clone().into_os_string());
        assert!(spawn_nav_from(only_nav, tx.clone()).is_none());
        let nothing = |_: &str| None;
        assert!(spawn_nav_from(nothing, tx.clone()).is_none());
        let relative = |k: &str| match k {
            STATE_ENV => Some("/rig/logs/state.jsonl".into()),
            NAV_ENV => Some("nav".into()),
            _ => None,
        };
        assert!(spawn_nav_from(relative, tx).is_none());
    }

    #[test]
    fn nav_words_are_the_rigs() {
        use crate::input::Dir;
        assert_eq!(nav_word("up"), Some(NavInput::Move(Dir::Up)));
        assert_eq!(nav_word("right"), Some(NavInput::Move(Dir::Right)));
        assert_eq!(nav_word("accept"), Some(NavInput::Accept));
        assert_eq!(nav_word("back"), Some(NavInput::Back));
        assert_eq!(nav_word("menu"), Some(NavInput::Menu));
        assert_eq!(nav_word("prevtab"), Some(NavInput::PrevTab));
        assert_eq!(nav_word("nexttab"), Some(NavInput::NextTab));
        for bad in ["", "Up", "up ", "quit", "accept\n"] {
            assert_eq!(nav_word(bad), None, "{bad:?}");
        }
        assert_eq!(nav_line("accept"), Some(PadEvent::Nav(NavInput::Accept)));
        assert_eq!(
            nav_line("kb:down"),
            Some(PadEvent::NavOf(
                KEYBOARD_NODE.into(),
                NavInput::Move(Dir::Down)
            ))
        );
        assert_eq!(nav_line("kb:"), None);
        assert_eq!(nav_line("pad:accept"), None);
    }

    #[cfg(unix)]
    #[test]
    fn nav_takes_only_our_private_fifo() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A plain file, a FIFO others may write and a link to a good FIFO are all refused.
        let plain = dir.path().join("plain");
        std::fs::write(&plain, "accept\n").expect("write");
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        assert!(open_nav(&plain).is_err());
        let open = dir.path().join("open");
        std::fs::create_dir(&open).expect("mkdir");
        assert!(open_nav(&fifo(&open, 0o622)).is_err());
        let good = fifo(dir.path(), 0o600);
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&good, &link).expect("symlink");
        assert!(open_nav(&link).is_err());
        assert!(open_nav(&good).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn nav_feeds_words_as_pad_navigation() {
        use crate::input::{Dir, PadEvent};
        use std::io::Write as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = fifo(dir.path(), 0o600);
        let (tx, rx) = async_channel::unbounded();
        let gate = |k: &str| match k {
            STATE_ENV => Some("/rig/logs/state.jsonl".into()),
            NAV_ENV => Some(path.clone().into_os_string()),
            _ => None,
        };
        spawn_nav_from(gate, tx).expect("gated on").expect("opened");
        let mut w = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("writer");
        let long = "x".repeat(200);
        w.write_all(format!("down\nnonsense\n{long}\naccept\n").as_bytes())
            .expect("write");
        let got: Vec<PadEvent> = (0..2).map(|_| rx.recv_blocking().expect("event")).collect();
        assert_eq!(
            got,
            [
                PadEvent::Nav(NavInput::Move(Dir::Down)),
                PadEvent::Nav(NavInput::Accept)
            ]
        );
    }
}
