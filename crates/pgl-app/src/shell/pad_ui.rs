//! „Sterowanie padem” (`Page::PadControls`): the pad mod's picture of the chosen view with its
//! labels set in the launcher's font (`crate::padpic`), the four views as tabs above it, the layout's name, the
//! view's how-to line and the way back.

use gpui::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, div, img, rems, rgb,
};

use super::Shell;
use crate::input::NavInput;
use crate::library::{Page, ids as lid};
use crate::padpic::{self, Align, LABEL_LINE, PX_PER_REM};
use crate::state::ids;
use crate::theme::{self, TextStyleExt as _, space};
use crate::ui::{chrome, widgets};

/// Debug selectors: the page, the picture, the how-to line, the layout's name.
pub const PAD_PAGE: &str = "pad-page";
pub const PAD_PICTURE: &str = "pad-picture";
pub const PAD_HOWTO: &str = "pad-howto";
pub const PAD_LAYOUT: &str = "pad-layout";

/// The selector of label `i` of the picture shown.
pub fn pad_label(i: usize) -> String {
    format!("pad-label-{i}")
}

/// The selector of line `j` of label `i`.
pub fn pad_label_line(i: usize, j: usize) -> String {
    format!("pad-label-{i}-{j}")
}

impl Shell {
    /// The page's body.
    pub(super) fn pad_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.state.lang;
        let lib = self.lib();
        let Some(pad) = padpic::pad() else {
            return div()
                .child(self.button(ids::BACK, crate::i18n::Str::Back, cx))
                .into_any_element();
        };
        let view_at = lib.pad_view.min(pad.views.len().saturating_sub(1));
        let family = padpic::family(&self.state.pads, self.init.host.is_steam_deck);
        let voice_chat = lib.instance_of(&lib.instance).is_some_and(|i| i.voice_chat);
        let picture = pad.picture(view_at, padpic::LAYOUT);
        let (w, h) = (
            pad.width as f32 / PX_PER_REM,
            pad.height as f32 / PX_PER_REM,
        );
        let image = picture
            .and_then(|p| p.files.get(family.key()))
            .and_then(|f| padpic::image(f));
        let labels = picture.map(|p| p.labels.as_slice()).unwrap_or_default();
        let picture_el = div()
            .debug_selector(|| PAD_PICTURE.into())
            .flex_none()
            .relative()
            .w(rems(w))
            .h(rems(h))
            .children(image.map(|i| img(i).absolute().top_0().left_0().w(rems(w)).h(rems(h))))
            .children(labels.iter().enumerate().map(|(i, label)| {
                let lines = padpic::label_lines(label, lang, voice_chat);
                // The lines' block centred on the box's middle (where the leader line ends).
                let block = lines.len() as f32 * LABEL_LINE;
                let middle = (label.y as f32 + label.h as f32 / 2.0) / PX_PER_REM;
                let el = div()
                    .debug_selector(move || pad_label(i))
                    .absolute()
                    .left(rems(label.x as f32 / PX_PER_REM))
                    .top(rems(middle - block / 2.0))
                    .w(rems(label.w as f32 / PX_PER_REM))
                    .flex()
                    .flex_col()
                    .text(theme::CAPTION)
                    .line_height(rems(LABEL_LINE))
                    .text_color(rgb(theme::INK));
                let el = match label.align {
                    Align::Right => el.items_end(),
                    Align::Left => el.items_start(),
                };
                el.children(lines.into_iter().enumerate().map(move |(j, line)| {
                    div()
                        .debug_selector(move || pad_label_line(i, j))
                        .flex_none()
                        .whitespace_nowrap()
                        .child(line)
                }))
            }));
        let view = &pad.views[view_at];
        div()
            .debug_selector(|| PAD_PAGE.into())
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(space(3))
            .child(
                div()
                    .w(rems(w))
                    .max_w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space(4))
                    .child(self.pad_tabs(view_at, cx))
                    .child(
                        div()
                            .debug_selector(|| PAD_LAYOUT.into())
                            .flex_none()
                            .text(theme::CAPTION)
                            .text_color(rgb(theme::MUTED))
                            .child(pad.layout_line(padpic::LAYOUT, lang)),
                    ),
            )
            .child(picture_el)
            // The how-to line, and under it „Wstecz” at the left, where every screen has it (review item 18).
            .child(
                div()
                    .w(rems(w))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(space(3))
                    .child(
                        div()
                            .debug_selector(|| PAD_HOWTO.into())
                            .w_full()
                            .text(theme::CAPTION)
                            .text_color(rgb(theme::INK))
                            .child(view.howto.get(lang).to_string()),
                    )
                    .child(
                        self.button(ids::BACK, crate::i18n::Str::Back, cx)
                            .flex_none(),
                    ),
            )
            .into_any_element()
    }

    /// The four views as tabs, LB and RB beside them (dimmed at an end).
    fn pad_tabs(&self, shown: usize, cx: &mut Context<Self>) -> Div {
        let lang = self.state.lang;
        let views = padpic::pad()
            .map(|p| p.views.as_slice())
            .unwrap_or_default();
        let tabs = views.iter().enumerate().map(|(i, view)| {
            let id = lid::tab(i);
            let focused = self.focused(id);
            let mut tab = widgets::button(id, focused, view.name.get(lang).to_string())
                .py(rems(0.125))
                .min_w(rems(0.))
                .px(space(3));
            if i == shown {
                tab = tab.child(
                    div()
                        .absolute()
                        .left(space(3))
                        .right(space(3))
                        .bottom(theme::thin())
                        .h(theme::focus_border())
                        .rounded(theme::thin())
                        .bg(rgb(theme::BRAND)),
                );
            } else if !focused {
                tab = tab.text_color(rgb(theme::MUTED));
            }
            self.wired(tab, id, cx)
        });
        let style = self.state.glyph_style();
        let dim = |on: bool, glyph: Div| if on { glyph } else { glyph.opacity(0.4) };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(space(2))
            .child(dim(shown > 0, chrome::glyph(NavInput::PrevTab, style)))
            .children(tabs)
            .child(dim(
                shown + 1 < views.len(),
                chrome::glyph(NavInput::NextTab, style),
            ))
    }
}

/// Whether `page` is drawn here rather than as a list.
pub fn draws(page: Page) -> bool {
    page == Page::PadControls
}
