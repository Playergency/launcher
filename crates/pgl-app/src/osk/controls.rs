//! What each pad control does while the keyboard is open: one table, [`CONTROLS`], read by the
//! pad thread (what a press sends, what repeats) and by the hint strip (which glyph names an
//! action). `docs/on-screen-keyboard.md` ("Controls") says the same in words, and a test keeps
//! the two equal; the pad mod's `mod/layout.md` ("On the keyboard") is the game's copy. A change
//! of the controls is this table and the doc's row here, and that column there.

use crate::input::Dir;

/// A control of the pad, as the doc names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    DPad,
    LeftStick,
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    Lt,
    Rt,
    Start,
    Select,
    L3,
    R3,
    RightStick,
}

impl Control {
    /// The name in the doc's Controls table.
    pub fn doc_name(self) -> &'static str {
        match self {
            Control::DPad => "D-pad",
            Control::LeftStick => "left stick",
            Control::A => "A",
            Control::B => "B",
            Control::X => "X",
            Control::Y => "Y",
            Control::Lb => "LB",
            Control::Rb => "RB",
            Control::Lt => "LT",
            Control::Rt => "RT (hold)",
            Control::Start => "Start (Menu)",
            Control::Select => "Select (View)",
            Control::L3 => "L3",
            Control::R3 => "R3",
            Control::RightStick => "right stick",
        }
    }

    /// A gilrs button as a control (gilrs calls the bumpers `LeftTrigger`/`RightTrigger` and the
    /// triggers `…Trigger2`; it turns an analog trigger into presses itself, at 0.75/0.65).
    pub fn of_button(b: gilrs::Button) -> Option<Control> {
        use gilrs::Button;
        Some(match b {
            Button::DPadUp | Button::DPadDown | Button::DPadLeft | Button::DPadRight => {
                Control::DPad
            }
            Button::South => Control::A,
            Button::East => Control::B,
            Button::West => Control::X,
            Button::North => Control::Y,
            Button::LeftTrigger => Control::Lb,
            Button::RightTrigger => Control::Rb,
            Button::LeftTrigger2 => Control::Lt,
            Button::RightTrigger2 => Control::Rt,
            Button::Start => Control::Start,
            Button::Select => Control::Select,
            Button::LeftThumb => Control::L3,
            Button::RightThumb => Control::R3,
            _ => return None,
        })
    }
}

/// What a control does on the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Move the focus between keys (D-pad, left stick).
    Move,
    /// Press the focused key.
    Press,
    Backspace,
    Space,
    /// Off → one letter → caps lock → off.
    Shift,
    CaretLeft,
    CaretRight,
    /// Letters ↔ symbols.
    Page,
    /// While held: the Polish forms of the letters.
    Polish,
    /// Finish the field; the keyboard closes.
    Done,
    /// Hide the keyboard; the text stays.
    Hide,
    Nothing,
}

/// How a held control repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// Once per press.
    Once,
    /// The menu repeat: the D-pad every 225 ms, the stick by its own curve (`timing`).
    Menu,
    /// As a held PC key: after 400 ms, then every 80 ms.
    Key,
    /// Its state lasts while held (RT).
    While,
}

impl Action {
    pub fn hold(self) -> Hold {
        match self {
            Action::Move => Hold::Menu,
            Action::Backspace | Action::CaretLeft | Action::CaretRight => Hold::Key,
            Action::Polish => Hold::While,
            _ => Hold::Once,
        }
    }

    /// The doc's words for it (the Controls table's right column).
    pub fn doc(self) -> &'static str {
        match self {
            Action::Move => "move the focus between keys; every edge wraps (row and column)",
            Action::Press => "press the focused key",
            Action::Backspace => "backspace (held: repeats)",
            Action::Space => "space",
            Action::Shift => "shift: off → one letter → caps lock → off",
            Action::CaretLeft | Action::CaretRight => "caret left / right (held: repeats)",
            Action::Page => "letters ↔ symbols page",
            Action::Polish => "Polish forms of the letters",
            Action::Done => "done: the host finishes the field (see \"Done\"), the keyboard closes",
            Action::Hide => "hide the keyboard; the text stays, the field keeps its focus",
            Action::Nothing => "nothing",
        }
    }
}

/// The keyboard's controls. A change is one
/// line here.
pub const CONTROLS: [(Control, Action); 15] = [
    (Control::DPad, Action::Move),
    (Control::LeftStick, Action::Move),
    (Control::A, Action::Press),
    (Control::B, Action::Backspace),
    (Control::X, Action::Space),
    (Control::Y, Action::Shift),
    (Control::Lb, Action::CaretLeft),
    (Control::Rb, Action::CaretRight),
    (Control::Lt, Action::Page),
    (Control::Rt, Action::Polish),
    (Control::Start, Action::Done),
    (Control::Select, Action::Hide),
    (Control::L3, Action::Nothing),
    (Control::R3, Action::Nothing),
    (Control::RightStick, Action::Nothing),
];

/// What `control` does on the keyboard.
pub fn action(control: Control) -> Action {
    CONTROLS
        .iter()
        .find(|(c, _)| *c == control)
        .map_or(Action::Nothing, |(_, a)| *a)
}

/// The first control that does `action` (what the hint strip shows for it).
pub fn control_for(action: Action) -> Option<Control> {
    CONTROLS.iter().find(|(_, a)| *a == action).map(|(c, _)| *c)
}

/// What the pad thread sends while the keyboard is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OskInput {
    /// One focus step (a press or a repeat).
    Move(Dir),
    /// A control's action, on its press or its repeat (never [`Action::Move`],
    /// [`Action::Polish`] or [`Action::Nothing`]).
    Act(Action),
    /// RT pressed (`true`) or let go.
    Polish(bool),
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = include_str!("../../../../docs/on-screen-keyboard.md");

    /// The rows of the doc's Controls table: the control cell and the action cell.
    fn doc_rows() -> Vec<(String, String)> {
        let section = DOC
            .split("## Controls")
            .nth(1)
            .expect("the doc has a Controls section");
        section
            .lines()
            .skip_while(|l| !l.starts_with('|'))
            .take_while(|l| l.starts_with('|'))
            .skip(2)
            .map(|l| {
                let cells: Vec<&str> = l.split('|').map(str::trim).collect();
                (cells[1].to_string(), cells[2].to_string())
            })
            .collect()
    }

    #[test]
    fn the_table_is_the_doc() {
        let mut seen = Vec::new();
        for (controls, words) in doc_rows() {
            for name in controls.split(", ").flat_map(|n| n.split(" / ")) {
                let control = CONTROLS
                    .iter()
                    .map(|(c, _)| *c)
                    .find(|c| c.doc_name() == name)
                    .unwrap_or_else(|| panic!("the doc names {name:?}, the table does not"));
                assert_eq!(action(control).doc(), words, "{name}");
                seen.push(control);
            }
        }
        for (c, _) in CONTROLS {
            assert!(seen.contains(&c), "{c:?} is not in the doc's table");
        }
        assert_eq!(seen.len(), CONTROLS.len());
    }

    #[test]
    fn every_pad_button_the_keyboard_uses_has_a_control() {
        use gilrs::Button;
        for b in [
            Button::South,
            Button::East,
            Button::West,
            Button::North,
            Button::LeftTrigger,
            Button::RightTrigger,
            Button::LeftTrigger2,
            Button::RightTrigger2,
            Button::Start,
            Button::Select,
            Button::DPadUp,
        ] {
            assert!(Control::of_button(b).is_some(), "{b:?}");
        }
        assert_eq!(control_for(Action::Space), Some(Control::X));
        assert_eq!(control_for(Action::Move), Some(Control::DPad));
    }
}
