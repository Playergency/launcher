//! The launcher's on-screen keyboard (`docs/on-screen-keyboard.md`, shared with the pad mod):
//! the grid and its state ([`keyboard`]), the text it edits ([`edit`]), what each pad control
//! does ([`controls`], one table) and when held controls repeat ([`timing`]). All of it pure;
//! the shell only draws [`Keyboard`] and feeds it.

pub mod controls;
pub mod edit;
pub mod keyboard;
pub mod timing;

pub use controls::{Action, OskInput};
pub use edit::{Op, TextEdit};
pub use keyboard::{Key, KeyKind, Keyboard, Page, Shift};

use crate::input::NavInput;

impl Keyboard {
    /// One pad input while the keyboard is open: what the field is to do, if anything.
    pub fn input(&mut self, input: OskInput) -> Option<Op> {
        match input {
            OskInput::Move(d) => {
                self.step(d);
                None
            }
            OskInput::Polish(held) => {
                self.set_polish(held);
                None
            }
            OskInput::Act(action) => self.act(action),
        }
    }

    fn act(&mut self, action: Action) -> Option<Op> {
        match action {
            Action::Press => self.press(),
            Action::Backspace => Some(Op::Backspace),
            Action::Space => Some(Op::Type(' ')),
            Action::Shift => self.toggle_shift(),
            Action::CaretLeft => Some(Op::Left),
            Action::CaretRight => Some(Op::Right),
            Action::Page => self.toggle_page(),
            Action::Done => Some(Op::Done),
            Action::Hide => Some(Op::Hide),
            Action::Move | Action::Polish | Action::Nothing => None,
        }
    }

    /// A pad input that came as menu navigation while the keyboard is open: the pad thread had
    /// not switched to the keyboard's controls yet, or the test rig's pipe sent it. It means
    /// what the same button means on the keyboard.
    pub fn nav(&mut self, input: NavInput) -> Option<Op> {
        use controls::Control;
        let control = match input {
            NavInput::Move(d) => return self.input(OskInput::Move(d)),
            NavInput::Accept => Control::A,
            NavInput::Back => Control::B,
            NavInput::PrevTab => Control::Lb,
            NavInput::NextTab => Control::Rb,
            NavInput::Menu => Control::Start,
            NavInput::Options => Control::Y,
        };
        // Through the one table, so a change of the controls changes this too. (A press
        // without its release cannot hold RT's Polish letters.)
        self.act(controls::action(control))
    }

    /// A click (or a tap) on the key covering grid cell `(row, col)`: focus and press it.
    pub fn click(&mut self, row: usize, col: usize) -> Option<Op> {
        self.focus(row, col);
        self.press()
    }
}

/// The panel's measures in rem: the window is at least 80×45 rem (`theme::MIN_WINDOW`), so the
/// keyboard is drawn the same in every window and at the Deck's 1280×800, scaled by the rem.
pub mod size {
    use super::keyboard::{COLUMNS, ROWS};

    pub const KEY_W: f32 = 5.0;
    pub const KEY_H: f32 = 2.5;
    pub const GAP: f32 = 0.375;
    pub const PAD: f32 = 0.75;
    /// The field's own line at the top of the panel (its label, its text, the caret).
    pub const ECHO_H: f32 = 3.0;
    /// The hint strip under the keys (one line).
    pub const HINTS_H: f32 = 2.0;

    /// The key grid's width and height.
    pub fn grid() -> (f32, f32) {
        let cols = COLUMNS as f32;
        let rows = ROWS as f32;
        (
            cols * KEY_W + (cols - 1.0) * GAP,
            rows * KEY_H + (rows - 1.0) * GAP,
        )
    }

    /// The panel's height: padding, the field's line, the keys, the hints.
    pub fn panel_h() -> f32 {
        2.0 * PAD + ECHO_H + GAP + grid().1 + GAP + HINTS_H
    }

    /// A key's width for `span` cells.
    pub fn key_w(span: usize) -> f32 {
        let s = span as f32;
        s * KEY_W + (s - 1.0) * GAP
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Dir;

    #[test]
    fn the_buttons_give_their_ops() {
        let mut k = Keyboard::default();
        let act = |k: &mut Keyboard, a| k.input(OskInput::Act(a));
        assert_eq!(act(&mut k, Action::Space), Some(Op::Type(' ')));
        assert_eq!(act(&mut k, Action::Backspace), Some(Op::Backspace));
        assert_eq!(act(&mut k, Action::CaretLeft), Some(Op::Left));
        assert_eq!(act(&mut k, Action::CaretRight), Some(Op::Right));
        assert_eq!(act(&mut k, Action::Done), Some(Op::Done));
        assert_eq!(act(&mut k, Action::Hide), Some(Op::Hide));
        assert_eq!(act(&mut k, Action::Shift), None);
        assert_eq!(k.shift(), Shift::Once);
        assert_eq!(act(&mut k, Action::Press), Some(Op::Type('Q')));
        assert_eq!(act(&mut k, Action::Page), None);
        assert_eq!(k.page(), Page::Symbols);
        assert_eq!(k.input(OskInput::Move(Dir::Down)), None);
        assert_eq!(act(&mut k, Action::Press), Some(Op::Type('-')));
        k.toggle_page();
        assert_eq!(k.input(OskInput::Polish(true)), None);
        assert_eq!(k.click(2, 0), Some(Op::Type('ą')));
        k.input(OskInput::Polish(false));
        assert_eq!(k.click(2, 0), Some(Op::Type('a')));
    }

    #[test]
    fn menu_input_means_the_same_button_on_the_keyboard() {
        let mut k = Keyboard::default();
        assert_eq!(k.nav(NavInput::Accept), Some(Op::Type('q')));
        assert_eq!(k.nav(NavInput::Back), Some(Op::Backspace));
        assert_eq!(k.nav(NavInput::PrevTab), Some(Op::Left));
        assert_eq!(k.nav(NavInput::NextTab), Some(Op::Right));
        assert_eq!(k.nav(NavInput::Menu), Some(Op::Done));
        k.nav(NavInput::Move(Dir::Right));
        assert_eq!(k.nav(NavInput::Accept), Some(Op::Type('w')));
    }

    #[test]
    fn the_panel_fits_the_smallest_window_and_leaves_the_header_and_a_field_row() {
        // 80×45 rem is the least a window gives (the Deck's 1280×800 is 80×50).
        let (w, _) = size::grid();
        assert!(
            w + 2.0 * size::PAD <= 80.0 - 2.0 * crate::theme::SAFE_X,
            "{w}"
        );
        assert!(45.0 - size::panel_h() >= 20.0, "{}", size::panel_h());
        assert_eq!(size::key_w(10), w);
    }
}
