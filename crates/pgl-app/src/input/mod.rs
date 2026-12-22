//! Gamepad input for the real app: device filtering (Steam's virtual pad hides the physical
//! ones), stick hysteresis, key repeat and the gilrs thread. The thread's logic is a pure state
//! machine ([`pad::PadState`]) so the tests never open `/dev/input`.

pub mod bridge;
pub mod filter;
#[cfg(target_os = "linux")]
pub mod kbm;
pub mod pad;
pub mod repeat;

/// A direction on the pad (D-pad or left stick).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// What the UI navigates with. `Menu`, `PrevTab` and `NextTab` have no consumer yet (tabs come
/// in stage 3); the reducer ignores them explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavInput {
    Move(Dir),
    Accept,
    Back,
    Menu,
    PrevTab,
    NextTab,
    /// Y (keyboard Delete, a right click): the focused card's menu (notes 16, 19).
    Options,
}

/// What the player touched last: the hint bar draws its glyphs for it (`AppState::glyph_style`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Pad,
    Keyboard,
    /// A click, a step on a setting's arrow, or the pointer really moving (a hover alone is not
    /// one: GPUI also reports it when a new screen comes up under a resting pointer).
    Mouse,
}

/// How a hint glyph is drawn: a pad button, or the key cap of the key bound to the same input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlyphStyle {
    Pad,
    Keys,
}

/// The label on a pad button (`Pad`) or on the key cap of the key that does the same
/// (`Keys`, as `shell::bind_keys` binds them: Enter, Esc, Q and E, the arrows). `None` for an
/// input drawn as a picture (Menu's lines, the pad's D-pad cross).
pub fn glyph_label(input: NavInput, style: GlyphStyle) -> Option<&'static str> {
    Some(match (style, input) {
        (GlyphStyle::Pad, NavInput::Accept) => "A",
        (GlyphStyle::Pad, NavInput::Back) => "B",
        (GlyphStyle::Pad, NavInput::PrevTab) => "LB",
        (GlyphStyle::Pad, NavInput::NextTab) => "RB",
        (GlyphStyle::Keys, NavInput::Accept) => "Enter",
        (GlyphStyle::Keys, NavInput::Back) => "Esc",
        (GlyphStyle::Keys, NavInput::PrevTab) => "Q",
        (GlyphStyle::Keys, NavInput::NextTab) => "E",
        (GlyphStyle::Pad, NavInput::Options) => "Y",
        (GlyphStyle::Keys, NavInput::Options) => "Del",
        (GlyphStyle::Keys, NavInput::Move(Dir::Left | Dir::Right)) => "←→",
        (GlyphStyle::Keys, NavInput::Move(Dir::Up | Dir::Down)) => "↑↓",
        (_, NavInput::Menu) | (GlyphStyle::Pad, NavInput::Move(_)) => return None,
    })
}

/// A gamepad as gilrs names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadInfo {
    pub name: String,
    pub vendor: Option<u16>,
    pub product: Option<u16>,
}

impl PadInfo {
    /// `Name (vvvv:pppp)`, the form the diagnostics report and the device checks use.
    pub fn label(&self) -> String {
        let hex = |v: Option<u16>| v.map_or_else(|| "????".to_string(), |v| format!("{v:04x}"));
        format!("{} ({}:{})", self.name, hex(self.vendor), hex(self.product))
    }
}

/// Whether the keyboard reaches the launcher now: always while no game runs, and while one does only when the
/// launcher's own window is the active one (the player came back to it, to end the game). The pad never does while
/// a game runs (`pad::spawn`).
pub fn keys_take_input(game_running: bool, window_active: bool) -> bool {
    !game_running || window_active
}

/// What the gilrs thread sends to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PadEvent {
    /// A navigation input from an accepted pad whose node is not known (and every hand-made one: the shell's
    /// tests, the rig's navigation pipe).
    Nav(NavInput),
    /// A navigation input from the accepted pad on this device node (`/dev/input/eventN`): the same as
    /// [`PadEvent::Nav`] everywhere but the split setup, where each pad drives only its own card.
    NavOf(String, NavInput),
    /// A navigation key of one keyboard by its device node (the split setup with several keyboards, `kbm`): its own
    /// card only.
    KeysOf(String, NavInput),
    /// A left click of one mouse by its device node (`kbm`): the keyboard card waiting for its mouse takes it.
    ClickOf(String),
    /// The right stick of an accepted pad, `[x, y]` in steps of a twentieth of its throw
    /// (`pad::LOOK_STEPS`; x right, y up), 0 inside its dead zone; sent when a step changes.
    /// What turns the skin preview.
    Look([i8; 2]),
    /// An input of an accepted pad while the on-screen keyboard is open (its controls and
    /// repeat timings, `osk::controls`), instead of [`PadEvent::Nav`].
    Osk(crate::osk::OskInput),
    /// A pad appeared, or its acceptance changed (for example the Steam virtual pad arrived
    /// after the physical one); the flag says whether its input is used.
    Connected(PadInfo, bool),
    /// A pad went away.
    Disconnected(PadInfo),
    /// The device on this node drives the launcher (`true`: here and accepted) or no longer does (`false`: gone,
    /// asleep, or hidden behind Steam's virtual pad). What the split setup's cards are kept by.
    Drives(String, bool),
    /// gilrs could not start (no udev, no permission); the text says why.
    Unavailable(String),
    /// One gilrs event exactly as it arrived, before any filtering (`#<pad> <event>`). Sent
    /// only while someone asked for it (the diagnostics screen, the hand-over probe).
    Raw(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_label_names_vendor_and_product() {
        let info = PadInfo {
            name: "Steam Virtual Gamepad".into(),
            vendor: Some(0x28de),
            product: Some(0x11ff),
        };
        assert_eq!(info.label(), "Steam Virtual Gamepad (28de:11ff)");
        let unknown = PadInfo {
            vendor: None,
            product: None,
            ..info
        };
        assert_eq!(unknown.label(), "Steam Virtual Gamepad (????:????)");
        assert_eq!(
            pad::raw_line(3, &gilrs::Button::DPadDown),
            "#3 DPadDown",
            "raw events are gilrs's own words"
        );
    }
}
