//! Several keyboards and mice in one split session (splitall step 2): each keyboard-and-mouse
//! player gets his own keyboard and mouse, picked by a key press and a click in the split setup.
//!
//! How the input reaches only his game: such a player always runs on his own X server ([`super::Chain::Xwayland`],
//! an SDL 3 game through SDL's X11 driver), and the agent (`pgl-app`'s `split_seats`) reads his devices' evdev nodes
//! itself: his keys go into his X server by XTEST (one X server, one game window: the focus is always his), his mouse
//! moves a pointer of his own sway seat (`p<N>`, a virtual pointer), so sway draws his cursor and his X server gets
//! it like any pointer; the agent keeps that cursor inside his tile ([`Confine`]). sway's own X11 keyboard and pointer
//! (every device of the X server sway runs on, merged) are switched off for such a session, so nothing arrives twice.
//!
//! The agent must be able to read the devices: SteamOS gives the user every input node (ACL); a desktop does not (a
//! keyboard readable by every program of the user is a keylogger's door), so there the launcher offers a narrow udev
//! rule ([`RULE_TEXT`]: `uaccess` for keyboards and mice, the user at the active seat only, as on X11), installed
//! through `pkexec` ([`install_argv`]); the Flatpak cannot ask for root and shows the command ([`copy_command`]).
//! Without it split still runs with one keyboard-and-mouse player (sway's own X11 keyboard, the pinned focus).

use super::Tile;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What a device is to split screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevKind {
    Keyboard,
    Mouse,
}

/// A keyboard or a mouse: its event node and the name its driver gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KbmDev {
    pub node: PathBuf,
    pub name: String,
    pub kind: DevKind,
    /// Its physical device (`phys` up to the last `/`, `super::port_of`): a keyboard's several interfaces are one.
    pub port: Option<String>,
}

/// A capability bitmap of sysfs (`capabilities/<kind>`: hex words, the last word the lowest bits).
fn bits(text: &str) -> Vec<u64> {
    text.split_whitespace()
        .rev()
        .filter_map(|w| u64::from_str_radix(w, 16).ok())
        .collect()
}

fn has(words: &[u64], bit: usize) -> bool {
    words
        .get(bit / 64)
        .is_some_and(|x| x >> (bit % 64) & 1 == 1)
}

const EV_KEY: usize = 1;
const EV_REL: usize = 2;
const EV_REP: usize = 20;
const KEY_ENTER: usize = 28;
const REL_X: usize = 0;
const REL_Y: usize = 1;
/// `BTN_LEFT`.
pub const BTN_LEFT: u16 = 0x110;

/// Every keyboard (`EV_KEY`, `EV_REP`, `KEY_ENTER`) and mouse (`REL_X`, `REL_Y`, `BTN_LEFT`) under `sys_input`
/// (`/sys/class/input`) that is not a pad (no joystick node beside it), by event node, sorted.
pub fn kbm_devices(sys_input: &Path) -> Vec<KbmDev> {
    let read = |dev: &Path, f: &str| {
        std::fs::read_to_string(dev.join(f))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let mut out = Vec::new();
    // A pad's dongle (the Deck's controller, a Flydigi receiver) adds keyboard and mouse nodes on the pad's own port:
    // they are the pad's, never a player's keyboard (as `super::keyboard_slot_offered`).
    let mut pad_ports = Vec::new();
    for e in std::fs::read_dir(sys_input).into_iter().flatten().flatten() {
        let Some(event) = e.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !event.starts_with("event") {
            continue;
        }
        let dev = e.path().join("device");
        let joystick = std::fs::read_dir(&dev)
            .into_iter()
            .flatten()
            .flatten()
            .any(|c| c.file_name().to_str().is_some_and(|n| n.starts_with("js")));
        let port = super::port_of(&read(&dev, "phys"));
        if joystick {
            pad_ports.extend(port);
            continue;
        }
        let ev = bits(&read(&dev, "capabilities/ev"));
        let key = bits(&read(&dev, "capabilities/key"));
        let rel = bits(&read(&dev, "capabilities/rel"));
        let kind = if has(&ev, EV_KEY) && has(&ev, EV_REP) && has(&key, KEY_ENTER) {
            DevKind::Keyboard
        } else if has(&ev, EV_REL)
            && has(&rel, REL_X)
            && has(&rel, REL_Y)
            && has(&key, usize::from(BTN_LEFT))
        {
            DevKind::Mouse
        } else {
            continue;
        };
        out.push(KbmDev {
            node: Path::new("/dev/input").join(&event),
            name: read(&dev, "name"),
            kind,
            port,
        });
    }
    out.retain(|d| d.port.as_ref().is_none_or(|p| !pad_ports.contains(p)));
    out.sort_by_key(|d| event_number(&d.node));
    out
}

/// The number of `/dev/input/event<N>` (for sorting; `u32::MAX` for anything else).
fn event_number(node: &Path) -> u32 {
    node.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("event"))
        .and_then(|n| n.parse().ok())
        .unwrap_or(u32::MAX)
}

/// Whether this process can read `node` (a real open, not a look at its mode: an ACL, a group, a Flatpak's device
/// access all count).
pub fn readable(node: &Path) -> bool {
    use crate::os::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(crate::os::libc::O_NONBLOCK | crate::os::libc::O_CLOEXEC)
        .open(node)
        .is_ok()
}

/// Whether split can give keyboards and mice to several players here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Every keyboard and mouse can be read: one keyboard-and-mouse player per keyboard.
    Ready,
    /// More than one keyboard, and some cannot be read: one keyboard-and-mouse player until the rule is there.
    Missing,
    /// At most one keyboard: nothing to give out.
    OneKeyboard,
    /// At most one keyboard, and it (or a mouse) cannot be read: a second keyboard plugged in would need the rule too.
    /// A game without pads then has no second player until „Zezwól”; with pads, as
    /// [`Access::OneKeyboard`].
    OneLocked,
}

impl Access {
    /// The rule is missing here: some keyboard or mouse cannot be read.
    pub fn locked(self) -> bool {
        matches!(self, Access::Missing | Access::OneLocked)
    }
}

/// [`Access`] of `devs` with `can_read` (the real check: [`readable`]).
pub fn access(devs: &[KbmDev], can_read: impl Fn(&Path) -> bool) -> Access {
    // Keyboards by physical device: one keyboard's several interfaces (media keys, a gaming mouse's key node) are one.
    let mut ports: Vec<Option<&str>> = Vec::new();
    for d in devs.iter().filter(|d| d.kind == DevKind::Keyboard) {
        let p = d.port.as_deref();
        if p.is_none() || !ports.contains(&p) {
            ports.push(p);
        }
    }
    let keyboards = ports.len();
    if keyboards < 2 {
        if devs.iter().all(|d| can_read(&d.node)) {
            Access::OneKeyboard
        } else {
            Access::OneLocked
        }
    } else if devs.iter().all(|d| can_read(&d.node)) {
        Access::Ready
    } else {
        Access::Missing
    }
}

/// The keyboard layout of each player's own X server: it follows the launcher's language – a
/// Polish launcher gives Polish (`pl`: AltGr with a, c, e, l, n, o, s, x, z gives ą ć ę ł ń ó ś ź ż), any other
/// language English (`us`) – never the desktop's layout. Written into the agent's plan; the agent puts it into each
/// player's X server when it first reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyLayout {
    #[default]
    Us,
    Pl,
}

impl KeyLayout {
    /// The layout for the launcher's language code (`pl`, `en`, …).
    pub fn for_lang(code: &str) -> Self {
        if code == "pl" {
            KeyLayout::Pl
        } else {
            KeyLayout::Us
        }
    }

    /// The language code it was made for ([`Self::for_lang`]).
    pub fn lang(self) -> &'static str {
        match self {
            KeyLayout::Pl => "pl",
            KeyLayout::Us => "en",
        }
    }
}

/// Right Alt's X keycode (evdev 100): AltGr (`ISO_Level3_Shift` on Mod5) in Polish, `Alt_R` (Mod1) in English.
pub const ALTGR: u8 = 108;
/// The modifier map's rows: Mod1 (Alt) and Mod5 (AltGr).
const MOD1_ROW: usize = 3;
const MOD5_ROW: usize = 7;

/// The letters AltGr changes in the Polish layout: X keycode, the letter, its capital, AltGr's letter, its capital
/// (X keysyms).
const POLISH: [(u8, u32, u32, u32, u32); 9] = [
    (38, 0x61, 0x41, 0x1b1, 0x1a1), // a ą
    (54, 0x63, 0x43, 0x1e6, 0x1c6), // c ć
    (26, 0x65, 0x45, 0x1ea, 0x1ca), // e ę
    (46, 0x6c, 0x4c, 0x1b3, 0x1a3), // l ł
    (57, 0x6e, 0x4e, 0x1f1, 0x1d1), // n ń
    (32, 0x6f, 0x4f, 0xf3, 0xd3),   // o ó
    (39, 0x73, 0x53, 0x1b6, 0x1a6), // s ś
    (53, 0x78, 0x58, 0x1bc, 0x1ac), // x ź
    (52, 0x7a, 0x5a, 0x1bf, 0x1af), // z ż
];

/// The core keymap entries `layout` sets, six keysyms each (group 1's two levels, group 2's, then group 1's levels
/// 3 and 4 – where X keeps AltGr's): the nine letters and right Alt. Both layouts write every one of these keys, so
/// either replaces the other (an X server that got the desktop's map from sway included).
pub fn layout_keys(layout: KeyLayout) -> Vec<(u8, [u32; 6])> {
    let mut keys: Vec<(u8, [u32; 6])> = POLISH
        .iter()
        .map(|&(code, lo, up, alo, aup)| {
            let (l3, l4) = match layout {
                KeyLayout::Pl => (alo, aup),
                KeyLayout::Us => (0, 0),
            };
            (code, [lo, up, lo, up, l3, l4])
        })
        .collect();
    keys.push(match layout {
        // ISO_Level3_Shift
        KeyLayout::Pl => (ALTGR, [0xfe03, 0, 0xfe03, 0, 0, 0]),
        // Alt_R, Meta_R
        KeyLayout::Us => (ALTGR, [0xffea, 0xffe8, 0xffea, 0xffe8, 0, 0]),
    });
    keys
}

/// The modifier map `mods` (8 rows of `per` keycodes, 0 = none) with right Alt on Mod5 (Polish) or Mod1 (English)
/// and on no other row; a row with no free place gets one more column. Returns the new `per` and map.
pub fn layout_modmap(mods: &[u8], per: u8, layout: KeyLayout) -> (u8, Vec<u8>) {
    let per_us = usize::from(per);
    let mut rows: Vec<Vec<u8>> = (0..8)
        .map(|r| {
            (mods
                .get(r * per_us..(r + 1) * per_us)
                .unwrap_or_default()
                .iter())
            .copied()
            .filter(|k| *k != 0 && *k != ALTGR)
            .collect()
        })
        .collect();
    let row = match layout {
        KeyLayout::Pl => MOD5_ROW,
        KeyLayout::Us => MOD1_ROW,
    };
    rows[row].push(ALTGR);
    let width = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let mut out = Vec::with_capacity(8 * width);
    for r in rows {
        let n = r.len();
        out.extend(r);
        out.extend(std::iter::repeat_n(0, width - n));
    }
    (u8::try_from(width).unwrap_or(u8::MAX), out)
}

/// The rule's file: before `73-seat-late.rules`, which turns the `uaccess` tag into the active user's ACL.
pub const RULE_PATH: &str = "/etc/udev/rules.d/70-playergency-input.rules";

/// The rule: keyboards and mice (as udev's `input_id` names them) readable by the user at the active seat, the
/// way logind already gives him pads, sound and the GPU – nothing else, nobody else.
pub const RULE_TEXT: &str = "# Playergency Launcher: split screen with a keyboard and a mouse for each player.\n\
# Programs of the user at the active seat may read keyboards and mice (as on X11 or SteamOS).\n\
SUBSYSTEM==\"input\", KERNEL==\"event*\", ENV{ID_INPUT_KEYBOARD}==\"1\", TAG+=\"uaccess\"\n\
SUBSYSTEM==\"input\", KERNEL==\"event*\", ENV{ID_INPUT_MOUSE}==\"1\", TAG+=\"uaccess\"\n";

/// The shell line that installs [`RULE_TEXT`] at [`RULE_PATH`] and applies it to the devices there now.
pub fn install_script() -> String {
    format!(
        "printf '%s' {} > {RULE_PATH} && chmod 0644 {RULE_PATH} && udevadm control --reload && \
         udevadm trigger --subsystem-match=input --action=change",
        super::sh_quote(RULE_TEXT)
    )
}

/// The desktop's way: the system's password dialog (polkit), no terminal.
pub fn install_argv() -> Vec<String> {
    vec!["pkexec".into(), "sh".into(), "-c".into(), install_script()]
}

/// The Flatpak's way (no root from inside it): the one command the user runs in a terminal.
pub fn copy_command() -> String {
    format!("sudo sh -c {}", super::sh_quote(&install_script()))
}

// ---------------------------------------------------------------- the agent's input

/// One evdev event of a keyboard or a mouse, as the agent forwards it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ev {
    /// A key or button (`code`), pressed or released; repeats are left out (the X server repeats keys itself).
    Key { code: u16, down: bool },
    /// Relative motion.
    Rel { dx: i32, dy: i32 },
    /// The wheel: notches, positive up (`REL_WHEEL`), or right (`REL_HWHEEL`).
    Wheel { vertical: bool, notches: i32 },
    /// The end of one report (`SYN_REPORT`).
    Sync,
}

/// The event in one 24-byte `input_event` (64-bit time), or `None` for what the agent does not forward.
pub fn decode(c: &[u8; 24]) -> Option<Ev> {
    let kind = u16::from_ne_bytes([c[16], c[17]]);
    let code = u16::from_ne_bytes([c[18], c[19]]);
    let value = i32::from_ne_bytes([c[20], c[21], c[22], c[23]]);
    match (kind, code) {
        (0, 0) => Some(Ev::Sync),
        (1, _) if value == 0 || value == 1 => Some(Ev::Key {
            code,
            down: value == 1,
        }),
        (2, 0) => Some(Ev::Rel { dx: value, dy: 0 }),
        (2, 1) => Some(Ev::Rel { dx: 0, dy: value }),
        (2, 8) => Some(Ev::Wheel {
            vertical: true,
            notches: value,
        }),
        (2, 6) => Some(Ev::Wheel {
            vertical: false,
            notches: value,
        }),
        _ => None,
    }
}

/// Whether evdev `code` is a pointer button (`BTN_MOUSE`..`BTN_TASK`), which goes to the player's pointer, not
/// his X server's keyboard.
pub fn is_button(code: u16) -> bool {
    (0x110..=0x117).contains(&code)
}

/// The X keycode of evdev key `code` (X's evdev rules: plus 8).
pub fn x_keycode(code: u16) -> Option<u8> {
    u8::try_from(code.checked_add(8)?).ok()
}

/// A player's cursor kept inside his tile. The agent sends every motion as it came (a game that holds the pointer
/// gets all of it); when the cursor would leave the tile, it is put back at the edge (sway's `seat <name> cursor
/// set`), so a click can never land in another player's tile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Confine {
    pub tile: Tile,
    pub x: f64,
    pub y: f64,
}

impl Confine {
    /// Starts at the tile's middle.
    pub fn new(tile: Tile) -> Confine {
        Confine {
            tile,
            x: f64::from(tile.x) + f64::from(tile.w) / 2.0,
            y: f64::from(tile.y) + f64::from(tile.h) / 2.0,
        }
    }

    /// The motion `(dx, dy)` happened: `Some((x, y))` where the cursor must be put back (it left the tile).
    pub fn moved(&mut self, dx: i32, dy: i32) -> Option<(i32, i32)> {
        let (x0, y0) = (f64::from(self.tile.x), f64::from(self.tile.y));
        let (x1, y1) = (
            x0 + f64::from(self.tile.w) - 1.0,
            y0 + f64::from(self.tile.h) - 1.0,
        );
        let (nx, ny) = (self.x + f64::from(dx), self.y + f64::from(dy));
        self.x = nx.clamp(x0, x1);
        self.y = ny.clamp(y0, y1);
        // Whole pixels only: `as` on a value already clamped into the tile.
        #[allow(clippy::cast_possible_truncation)]
        ((nx, ny) != (self.x, self.y)).then_some((self.x as i32, self.y as i32))
    }

    /// The sway command that puts seat `seat`'s cursor at `(x, y)`.
    pub fn warp_command(seat: &str, x: i32, y: i32) -> String {
        format!("seat {seat} cursor set {x} {y}")
    }
}

/// The sway seat of player `n`.
pub fn seat_name(n: u8) -> String {
    format!("p{n}")
}

/// The commands that make every keyboard-and-mouse player's seat and switch sway's own X11 devices off (they carry
/// every device of the outer X server, merged: with them on, a key would reach a game twice).
pub fn setup_commands(players: &[u8], tiles: &[Tile]) -> Vec<String> {
    let mut out = merged_input(false).to_vec();
    for &n in players {
        out.push(format!("seat {} fallback false", seat_name(n)));
        if let Some(t) = tiles.iter().find(|t| t.player == n) {
            let c = Confine::new(*t);
            #[allow(clippy::cast_possible_truncation)]
            out.push(Confine::warp_command(&seat_name(n), c.x as i32, c.y as i32));
        }
    }
    out
}

/// What tells one keyboard or mouse from another whatever number its node got: a replugged device comes back as
/// another `event<N>`, and its old number may be someone else's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevId {
    name: String,
    phys: String,
    uniq: String,
}

/// The identity of `node` (`/dev/input/event<N>`) from `sys_input` (`/sys/class/input`).
pub fn dev_id(sys_input: &Path, node: &Path) -> Option<DevId> {
    let dev = sys_input.join(node.file_name()?).join("device");
    let read = |f: &str| {
        std::fs::read_to_string(dev.join(f))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let id = DevId {
        name: read("name"),
        phys: read("phys"),
        uniq: read("uniq"),
    };
    (!id.name.is_empty()).then_some(id)
}

/// The node `id` has now, when exactly one device is it.
pub fn node_of(sys_input: &Path, id: &DevId) -> Option<PathBuf> {
    let mut same = std::fs::read_dir(sys_input)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
        .map(|e| Path::new("/dev/input").join(e.file_name()))
        .filter(|n| dev_id(sys_input, n).as_ref() == Some(id));
    let node = same.next()?;
    same.next().is_none().then_some(node)
}

/// The commands that switch sway's own X11 keyboard and pointer (every device of the outer X server, merged) on or off.
pub fn merged_input(on: bool) -> [String; 2] {
    let state = if on { "enabled" } else { "disabled" };
    ["keyboard", "pointer"].map(|k| format!("input \"0:0:x11-{k}\" events {state}"))
}

/// The file in a player's runtime folder where his X server's display number is ([`super::x11::serve`] writes it).
pub const DISPLAY_FILE: &str = "x11-display";

/// The display a player's X server has now (`:<N>` from [`DISPLAY_FILE`] in `runtime`).
pub fn display_of(runtime: &Path) -> Option<String> {
    let t = std::fs::read_to_string(runtime.join(DISPLAY_FILE)).ok()?;
    let d: u32 = t.trim().parse().ok()?;
    Some(format!(":{d}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn dev(root: &Path, event: &str, name: &str, ev: &str, key: &str, rel: &str, js: bool) {
        let d = root.join(event).join("device");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("phys"), format!("usb-{event}/input0")).unwrap();
        std::fs::create_dir_all(d.join("capabilities")).unwrap();
        std::fs::write(d.join("name"), name).unwrap();
        std::fs::write(d.join("capabilities/ev"), ev).unwrap();
        std::fs::write(d.join("capabilities/key"), key).unwrap();
        std::fs::write(d.join("capabilities/rel"), rel).unwrap();
        if js {
            std::fs::create_dir_all(d.join("js0")).unwrap();
        }
    }

    /// Two keyboards on one hub, unplugged and back with each other's numbers: each is found by what it is.
    #[cfg(unix)]
    #[test]
    fn a_replugged_device_is_found_by_what_it_is_not_by_its_number() {
        let sys = tempfile::tempdir().unwrap();
        let s = sys.path();
        let node = |n: u8| PathBuf::from(format!("/dev/input/event{n}"));
        let set = |n: u8, name: &str, phys: &str| {
            let d = s.join(format!("event{n}/device"));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("name"), format!("{name}\n")).unwrap();
            std::fs::write(d.join("phys"), format!("{phys}\n")).unwrap();
            std::fs::write(d.join("uniq"), "\n").unwrap();
        };
        set(3, "Keychron", "usb-1/input0");
        set(4, "Keychron", "usb-2/input0");
        let (a, b) = (dev_id(s, &node(3)).unwrap(), dev_id(s, &node(4)).unwrap());
        assert_ne!(a, b);
        assert_eq!(node_of(s, &a), Some(node(3)));
        set(3, "Keychron", "usb-2/input0");
        assert_eq!(node_of(s, &a), None, "gone: never the other player's");
        set(4, "Keychron", "usb-1/input0");
        assert_eq!(node_of(s, &a), Some(node(4)));
        assert_eq!(node_of(s, &b), Some(node(3)));
        // Two that cannot be told apart: neither.
        set(9, "Keychron", "usb-1/input0");
        assert_eq!(node_of(s, &a), None);
        assert_eq!(dev_id(s, &node(77)), None);
    }

    #[test]
    fn the_players_layout_follows_the_launchers_language() {
        assert_eq!(KeyLayout::for_lang("pl"), KeyLayout::Pl);
        assert_eq!(KeyLayout::for_lang("en"), KeyLayout::Us);
        assert_eq!(KeyLayout::for_lang("de"), KeyLayout::Us);
        let pl = layout_keys(KeyLayout::Pl);
        let us = layout_keys(KeyLayout::Us);
        // The same keys in both, so either one replaces the other.
        assert_eq!(
            pl.iter().map(|k| k.0).collect::<Vec<_>>(),
            us.iter().map(|k| k.0).collect::<Vec<_>>()
        );
        let a = |m: &[(u8, [u32; 6])]| m.iter().find(|k| k.0 == 38).map(|k| k.1);
        assert_eq!(a(&pl), Some([0x61, 0x41, 0x61, 0x41, 0x1b1, 0x1a1]));
        assert_eq!(a(&us), Some([0x61, 0x41, 0x61, 0x41, 0, 0]));
        let altgr = |m: &[(u8, [u32; 6])]| m.iter().find(|k| k.0 == ALTGR).map(|k| k.1[0]);
        assert_eq!(altgr(&pl), Some(0xfe03));
        assert_eq!(altgr(&us), Some(0xffea));
        // Xwayland's default: right Alt beside left Alt (64) on Mod1, Mod5 with ISO_Level3 (92) only.
        let mut def = vec![0u8; 8 * 2];
        def[0] = 50; // Shift
        def[3 * 2] = 64;
        def[3 * 2 + 1] = ALTGR;
        def[7 * 2] = 92;
        let (per, m) = layout_modmap(&def, 2, KeyLayout::Pl);
        assert_eq!(per, 2);
        assert_eq!(&m[3 * 2..3 * 2 + 2], &[64, 0]);
        assert_eq!(&m[7 * 2..7 * 2 + 2], &[92, ALTGR]);
        assert_eq!(m[0], 50);
        let (per, back) = layout_modmap(&m, per, KeyLayout::Us);
        assert_eq!((per, back), (2, def.clone()));
        // A full row gets one more column.
        let full = vec![1u8; 8];
        let (per, m) = layout_modmap(&full, 1, KeyLayout::Pl);
        assert_eq!(per, 2);
        assert_eq!(&m[7 * 2..], &[1, ALTGR]);
        assert_eq!(&m[..2], &[1, 0]);
    }

    #[cfg(unix)] // Linux paths (/dev/input, /run/user): split's devices and chain are Linux only
    #[test]
    fn keyboards_and_mice_but_no_pads() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        // A keyboard: EV_SYN|EV_KEY|EV_MSC|EV_LED|EV_REP = 0x120013; KEY_ENTER is bit 28.
        dev(t, "event3", "AT keyboard", "120013", "10000000", "0", false);
        // A mouse: EV_SYN|EV_KEY|EV_REL|EV_MSC = 0x17; BTN_LEFT (0x110) is word 4 bit 16; REL_X|REL_Y|WHEEL.
        dev(
            t,
            "event12",
            "USB mouse",
            "17",
            "10000 0 0 0 0",
            "103",
            false,
        );
        // A pad's node (its js sibling) and a power button: neither.
        dev(t, "event5", "Pad", "120013", "10000000", "0", true);
        dev(t, "event1", "Power", "3", "100000 0", "0", false);
        let d = kbm_devices(t);
        assert_eq!(
            d.iter()
                .map(|d| (d.node.display().to_string(), d.kind))
                .collect::<Vec<_>>(),
            [
                ("/dev/input/event3".to_string(), DevKind::Keyboard),
                ("/dev/input/event12".to_string(), DevKind::Mouse)
            ]
        );
        assert_eq!(d[0].name, "AT keyboard");
        assert_eq!(access(&d, |_| true), Access::OneKeyboard);
        // One keyboard the user cannot read: the rule is missing (a game without pads offers „Zezwól”).
        assert_eq!(access(&d, |_| false), Access::OneLocked);
        assert!(Access::OneLocked.locked() && Access::Missing.locked());
        assert!(!Access::OneKeyboard.locked() && !Access::Ready.locked());
        dev(
            t,
            "event4",
            "Second keyboard",
            "120013",
            "10000000",
            "0",
            false,
        );
        let d = kbm_devices(t);
        assert_eq!(access(&d, |_| true), Access::Ready);
        assert_eq!(
            access(&d, |n| n != Path::new("/dev/input/event4")),
            Access::Missing
        );
        // A second interface of the first keyboard (its phys `…/input1`) is still one keyboard.
        let t2 = tempfile::tempdir().unwrap();
        dev(t2.path(), "event3", "Kb", "120013", "10000000", "0", false);
        dev(
            t2.path(),
            "event9",
            "Kb media",
            "120013",
            "10000000",
            "0",
            false,
        );
        std::fs::write(t2.path().join("event9/device/phys"), "usb-event3/input1").unwrap();
        assert_eq!(
            access(&kbm_devices(t2.path()), |_| true),
            Access::OneKeyboard
        );
        // A pad dongle's keyboard node (on the pad's port) is the pad's.
        dev(t2.path(), "event20", "Pad", "120013", "10000000", "0", true);
        dev(
            t2.path(),
            "event21",
            "Pad keys",
            "120013",
            "10000000",
            "0",
            false,
        );
        std::fs::write(t2.path().join("event21/device/phys"), "usb-event20/input2").unwrap();
        let d = kbm_devices(t2.path());
        assert!(d.iter().all(|d| d.name != "Pad keys"));
        assert_eq!(access(&d, |_| true), Access::OneKeyboard);
    }

    #[test]
    fn the_rule_is_narrow_and_installed_in_one_step() {
        assert!(RULE_PATH < "/etc/udev/rules.d/73-seat-late.rules");
        let lines: Vec<&str> = RULE_TEXT.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| l.contains("TAG+=\"uaccess\"")
            && l.starts_with("SUBSYSTEM==\"input\", KERNEL==\"event*\"")));
        assert!(!RULE_TEXT.contains("MODE") && !RULE_TEXT.contains("GROUP"));
        let a = install_argv();
        assert_eq!(a[..3], ["pkexec", "sh", "-c"]);
        assert!(a[3].contains("udevadm trigger --subsystem-match=input"));
        assert!(copy_command().starts_with("sudo sh -c '"));
    }

    fn raw(kind: u16, code: u16, value: i32) -> [u8; 24] {
        let mut c = [0u8; 24];
        c[16..18].copy_from_slice(&kind.to_ne_bytes());
        c[18..20].copy_from_slice(&code.to_ne_bytes());
        c[20..24].copy_from_slice(&value.to_ne_bytes());
        c
    }

    #[test]
    fn events() {
        assert_eq!(
            decode(&raw(1, 17, 1)),
            Some(Ev::Key {
                code: 17,
                down: true
            })
        );
        assert_eq!(decode(&raw(1, 17, 2)), None, "a repeat");
        assert_eq!(decode(&raw(2, 0, -3)), Some(Ev::Rel { dx: -3, dy: 0 }));
        assert_eq!(decode(&raw(2, 1, 4)), Some(Ev::Rel { dx: 0, dy: 4 }));
        assert_eq!(
            decode(&raw(2, 8, -1)),
            Some(Ev::Wheel {
                vertical: true,
                notches: -1
            })
        );
        assert_eq!(decode(&raw(2, 11, 120)), None, "hi-res wheel");
        assert_eq!(decode(&raw(0, 0, 0)), Some(Ev::Sync));
        assert_eq!(decode(&raw(4, 4, 7)), None, "MSC_SCAN");
        assert!(is_button(BTN_LEFT) && is_button(0x111) && !is_button(28));
        assert_eq!(x_keycode(17), Some(25), "W");
        assert_eq!(x_keycode(300), None);
    }

    #[test]
    fn the_cursor_stays_in_its_tile() {
        let t = Tile {
            player: 2,
            x: 0,
            y: 400,
            w: 1280,
            h: 400,
        };
        let mut c = Confine::new(t);
        assert_eq!((c.x, c.y), (640.0, 600.0));
        assert_eq!(c.moved(10, -50), None);
        assert_eq!(c.moved(0, -500), Some((650, 400)), "back at the top edge");
        assert_eq!(c.moved(5000, 0), Some((1279, 400)));
        assert_eq!(c.moved(-1, 1), None);
        assert_eq!(Confine::warp_command("p2", 1, 2), "seat p2 cursor set 1 2");
        let cmds = setup_commands(&[2], &[t]);
        assert_eq!(cmds[2], "seat p2 fallback false");
        assert_eq!(cmds[3], "seat p2 cursor set 640 600");
        assert!(cmds[0].contains("x11-keyboard") && cmds[1].contains("x11-pointer"));
    }

    #[test]
    fn display_file() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(display_of(tmp.path()), None);
        std::fs::write(tmp.path().join(DISPLAY_FILE), "33\n").unwrap();
        assert_eq!(display_of(tmp.path()).as_deref(), Some(":33"));
    }
}
