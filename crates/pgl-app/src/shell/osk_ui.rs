//! The on-screen keyboard's panel and the physical keyboard's typing into a text field. The
//! model is `crate::osk`; this only draws it and turns clicks and key events into messages.

use gpui::{
    Context, Div, InteractiveElement as _, KeyDownEvent, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems, rgb,
};

use super::Shell;
use crate::focus::FocusId;
use crate::i18n::{Str, t};
use crate::input::GlyphStyle;
use crate::library::ids as lid;
use crate::osk::controls::{self, Action};
use crate::osk::edit::Extend;
use crate::osk::{Key, KeyKind, Keyboard, Page, Shift, keyboard, size};
use crate::state::{FieldInput, Msg};
use crate::theme::{self, TextStyleExt as _, space};
use crate::ui::{chrome, widgets};

/// The debug selectors of the panel, its field line, its keys (`osk-key-<row>-<col>`) and its
/// hint strip.
pub const OSK: &str = "osk";
pub const OSK_FIELD: FocusId = FocusId::new("osk-field");
pub const OSK_HINTS: &str = "osk-hints";

/// The hint strip on the pad, in order: the control's action and its word.
const HINTS: [(Action, Str); 9] = [
    (Action::Press, Str::OskType),
    (Action::Backspace, Str::OskBackspace),
    (Action::Space, Str::OskSpace),
    (Action::Shift, Str::OskShift),
    (Action::CaretLeft, Str::OskCaret),
    (Action::Page, Str::OskSymbols),
    (Action::Polish, Str::OskPolish),
    (Action::Done, Str::OskDone),
    (Action::Hide, Str::OskHide),
];

impl Shell {
    /// A key typed while a text field has the focus (the bindings left it to the field: see
    /// `bind_keys`). Keys with Ctrl or Super are not text; Ctrl+A, C, X and V (and Shift+Insert, Ctrl+Insert) are the
    /// clipboard's, through GPUI's own (audit item 5). Ctrl with Alt is AltGr on Windows (ą, ć, ź): left as text.
    pub(super) fn on_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.focused_field().is_none() {
            return;
        }
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let command = (m.control && !m.alt) || m.platform;
        let selected = || {
            (self.state.focused_field())
                .and_then(|(page, id)| self.state.library.field(page, id))
                .map(|f| f.selected().to_string())
                .unwrap_or_default()
        };
        let copy = |cx: &mut Context<Self>, text: String| {
            if !text.is_empty() {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            }
        };
        let paste = |cx: &mut Context<Self>| {
            (cx.read_from_clipboard())
                .and_then(|item| item.text())
                .map(FieldInput::Paste)
        };
        let input = match k.key.as_str() {
            "a" if command => Some(FieldInput::SelectAll),
            "c" if command => {
                copy(cx, selected());
                None
            }
            "insert" if command => {
                copy(cx, selected());
                None
            }
            "x" if command => {
                copy(cx, selected());
                Some(FieldInput::Cut)
            }
            "v" if command => paste(cx),
            "insert" if m.shift => paste(cx),
            _ if command => return,
            _ => Some(match k.key.as_str() {
                "backspace" => FieldInput::Backspace,
                "delete" => FieldInput::Delete,
                "left" if m.shift => FieldInput::Extend(Extend::Left),
                "right" if m.shift => FieldInput::Extend(Extend::Right),
                "home" if m.shift => FieldInput::Extend(Extend::Home),
                "end" if m.shift => FieldInput::Extend(Extend::End),
                "left" => FieldInput::Left,
                "right" => FieldInput::Right,
                "home" => FieldInput::Home,
                "end" => FieldInput::End,
                _ => match &k.key_char {
                    Some(text) if !text.is_empty() && !text.chars().any(char::is_control) => {
                        FieldInput::Text(text.clone())
                    }
                    _ => return,
                },
            }),
        };
        cx.stop_propagation();
        if let Some(input) = input {
            self.dispatch(Msg::Field(input), window, cx);
        }
    }

    /// The keyboard's panel docked at the bottom, while it is open: the field's own line (so
    /// the text and the caret are in view whatever the page shows above), the keys, the hints.
    pub(super) fn osk_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let kb = self.state.osk()?;
        let (page, id) = self.state.focused_field()?;
        let edit = self.state.library.field(page, id)?;
        let lang = self.state.lang;
        let label = match id {
            lid::SERVER_NAME => Str::LibServerName,
            lid::SERVER_ADDRESS => Str::LibServerAddress,
            _ => self.state.library.search_label(),
        };
        // Narrower than the keys (a window under the grid's minimum): keys, gaps and words at one smaller scale, so
        // no key is cut at the sides.
        let k = self.osk_scale();
        let grid_w = size::grid().0 * k;
        // One line: the field's name, then its text with the caret or its selection, drawn as the
        // field draws it (the end of a long text).
        let line = div()
            .debug_selector(|| format!("{}-text", widgets::selector(OSK_FIELD)))
            .w(rems(grid_w))
            .h(rems(size::ECHO_H * k))
            .flex()
            .items_center()
            .gap(space(4))
            .px(space(5))
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded(theme::radius())
            .border(theme::thin())
            .border_color(rgb(theme::CONTROL_LINE))
            .bg(rgb(theme::RAISE))
            .child(
                div()
                    .flex_none()
                    .text(theme::CAPTION.scaled(k))
                    .text_color(rgb(theme::MUTED))
                    .child(t(lang, label)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .text(theme::LABEL.scaled(k))
                    .text_color(rgb(theme::INK))
                    .children(widgets::field_text(OSK_FIELD, edit, true)),
            );
        let mut rows = Vec::new();
        for row in keyboard::keys(kb.page()) {
            let mut keys = Vec::new();
            for key in row {
                keys.push(self.osk_key(kb, key, cx));
            }
            rows.push(div().flex().gap(rems(size::GAP * k)).children(keys));
        }
        Some(
            div()
                .debug_selector(|| OSK.into())
                // The page under it takes no hover (a hover focuses, and the field would lose
                // the keyboard).
                .occlude()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(rems(size::GAP * k))
                .p(rems(size::PAD))
                .bg(rgb(theme::SURFACE))
                .border_t(theme::thin())
                .border_color(rgb(theme::LINE))
                .font_family(theme::FONT_FAMILY)
                .child(line)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rems(size::GAP * k))
                        .children(rows),
                )
                .child(self.osk_hints(kb, k)),
        )
    }

    /// The keyboard's scale: 1 where its keys fit across the window ([`Shell::fit_across`]).
    fn osk_scale(&self) -> f32 {
        self.fit_across(size::grid().0, 2.0 * size::PAD)
    }

    fn osk_key(&self, kb: &Keyboard, key: Key, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let lang = self.state.lang;
        let k = self.osk_scale();
        let focused = kb.focused() == key;
        let label: String = match key.kind {
            KeyKind::Char(_) => kb.character(&key).map(String::from).unwrap_or_default(),
            KeyKind::Shift => match kb.shift() {
                Shift::Lock => "CAPS".into(),
                _ => "Shift".into(),
            },
            KeyKind::Page => match kb.page() {
                Page::Letters => "?123".into(),
                Page::Symbols => "abc".into(),
            },
            KeyKind::Space => t(lang, Str::OskSpace).into(),
            // The arrow is in the embedded font (the key caps use it); ⌫ is not.
            KeyKind::Backspace => "←".into(),
            KeyKind::Enter => "Enter".into(),
        };
        // A shift that is on, and RT's Polish letters, are lit.
        let lit = (key.kind == KeyKind::Shift && kb.shift() != Shift::Off)
            || (kb.polish()
                && matches!(key.kind, KeyKind::Char(c) if keyboard::composes(c))
                && kb.page() == Page::Letters);
        let (row, col) = (key.row, key.col);
        let id = FocusId::at("osk-key", (row * keyboard::COLUMNS + col) as u32);
        widgets::control(id, focused, label.clone().into())
            .debug_selector(move || format!("osk-key-{row}-{col}"))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(rems(size::key_w(key.span) * k))
            .h(rems(size::KEY_H * k))
            .text(theme::LABEL.scaled(k))
            .text_color(rgb(if lit { theme::BRAND_HI } else { theme::INK }))
            .child(label)
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.dispatch(Msg::OskKey { row, col }, window, cx);
            }))
    }

    /// What the pad's buttons do on the keyboard; after the keyboard or the mouse, one line
    /// that says they work too.
    fn osk_hints(&self, kb: &Keyboard, k: f32) -> Div {
        let lang = self.state.lang;
        // Where its hints do not fit across the panel on one line (a narrow window) they go on to a second one.
        let strip = div()
            .debug_selector(|| OSK_HINTS.into())
            .max_w_full()
            .min_h(rems(size::HINTS_H * k))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap_x(space(5))
            .text(theme::CAPTION.scaled(k))
            .text_color(rgb(theme::MUTED));
        if self.state.glyph_style() == GlyphStyle::Keys {
            return strip.child(t(lang, Str::OskKeysHint));
        }
        strip.children(HINTS.iter().filter_map(|&(action, word)| {
            let control = controls::control_for(action)?;
            let word = match (action, kb.page()) {
                (Action::Page, Page::Symbols) => Str::OskLetters,
                _ => word,
            };
            let glyphs = div()
                .flex()
                .gap(theme::thin())
                .child(chrome::pad_glyph(control))
                .children(
                    (action == Action::CaretLeft)
                        .then(|| controls::control_for(Action::CaretRight))
                        .flatten()
                        .map(chrome::pad_glyph),
                );
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(space(2))
                    .child(glyphs)
                    .child(t(lang, word)),
            )
        }))
    }
}
