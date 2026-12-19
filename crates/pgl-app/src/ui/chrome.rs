//! The frame every screen sits in: the header (logo mark and title; on Home the logo mark and
//! the Playergency lettering, the product's own name), the screen's body, and the bottom bar
//! with the author's footer on the left and the pad hints on the right.
//!
//! Vertical budget on the 45-row grid: 2.25 safe + 3 header + 1.5 gap + body + 1 gap +
//! 2.25 bar + 2.25 safe, which leaves the body 32.75 × 72 rem.

use gpui::{
    Div, InteractiveElement as _, IntoElement, ParentElement as _, Rems, SharedString, Styled as _,
    div, rems, rgb,
};

use crate::i18n::{Lang, Str, t};
use crate::input::{self, GlyphStyle, NavInput};
use crate::theme::{self, TextStyleExt as _, space};
use crate::ui::brand;

/// Debug selectors of the frame's parts (GPUI records their bounds in tests).
pub const HEADER: &str = "chrome-header";
pub const TITLE: &str = "chrome-title";
pub const BODY: &str = "chrome-body";
pub const FOOTER: &str = "chrome-footer";
pub const HINTS: &str = "chrome-hints";
/// The words in the hints' place while no button does anything (`frame`'s `note`).
pub const NOTE: &str = "chrome-note";
pub const BADGE: &str = "chrome-badge";
/// The lettering and the word beside it, when the header is the brand ([`Heading::Brand`]).
pub const BRAND: &str = "chrome-brand";

/// What the header says beside the logo mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heading {
    /// A screen's title.
    Title(Str),
    /// A screen's title with what it is about after it (the instance Mody shows).
    Named(Str, String),
    /// The product's name as its logo: the PLAYERGENCY lettering and the word LAUNCHER, as
    /// on the Steam library pictures. For Home, where the title would only say the name
    /// again in plain letters.
    Brand,
    /// Only the mark (beside the header's first item): Home in a window too narrow for the
    /// lettering and its tabs side by side.
    Mark,
    /// A screen of steps (the first start's setup): its title (none where the window is too narrow for it beside the
    /// rest), then where the player is, „Krok 1 z 3” and a dot per step.
    Steps(Option<Str>, usize, usize),
}

impl From<Str> for Heading {
    fn from(title: Str) -> Self {
        Heading::Title(title)
    }
}

/// Height of the header and of its logo mark.
pub fn header_height() -> Rems {
    space(12)
}

/// Diameter of a hint glyph.
fn glyph_size() -> Rems {
    space(6)
}

/// The room between the bar's rule and its content.
const BAR_PAD_REM: f32 = 0.75;
/// What the frame takes of the window's height around the body, in rem (the budget at the
/// top of this file): the body of a window `h` rem high is `h - AROUND_BODY_REM` rem (less
/// the rule's hairline).
pub const AROUND_BODY_REM: f32 = 2.0 * theme::SAFE_Y + 3.0 + 1.5 + 1.0 + BAR_PAD_REM + 1.5;

/// What a click (or a tap) on a hint does: the shell's door for that input, as the mouse (audit item 3: the hints are
/// buttons, so a mouse or touch player can do what the bar names).
pub type HintClick = std::rc::Rc<dyn Fn(NavInput, &mut gpui::Window, &mut gpui::App)>;

/// What the hint bar shows: what each input does here, in the order given, how its glyphs are drawn (for the pad or
/// for the keyboard, by what the player touched last), and what a click on a hint does (none: the hints are only
/// words, as in a layout test).
#[derive(Clone, Copy)]
pub struct Hints<'a>(
    pub &'a [(NavInput, Str)],
    pub GlyphStyle,
    pub Option<&'a HintClick>,
);

/// A screen: header, `body`, hints and the footer, inside the TV-safe margins. `hints` say what
/// the pad buttons (or keys) do here, in the order given; `note` stands in their place while no button
/// of the launcher does anything (the game has the pad), so the row is never left empty
/// without a word. `badge` is a short line at the header's right (the demo mark, or the dev
/// build's banner), so nobody takes a canned run or a test build for the real thing.
pub fn frame(
    lang: Lang,
    heading: impl Into<Heading>,
    badge: Option<SharedString>,
    body: impl IntoElement,
    hints: Hints<'_>,
    note: Option<Str>,
    tabs: Option<gpui::AnyElement>,
) -> impl IntoElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(rgb(theme::BG))
        .text_color(rgb(theme::INK))
        .font_family(theme::FONT_FAMILY)
        .text(theme::BODY)
        .px(rems(theme::SAFE_X))
        .py(rems(theme::SAFE_Y))
        .child(header(lang, heading.into(), badge, tabs))
        .child(
            div()
                .debug_selector(|| BODY.into())
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .mt(space(6))
                .mb(space(4))
                .child(body),
        )
        .child(
            // Wraps to two lines only in a window too narrow for both (never on the grid).
            div()
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x(space(8))
                .gap_y(space(2))
                .pt(rems(BAR_PAD_REM))
                .border_t(theme::hairline())
                .border_color(rgb(theme::LINE))
                .child(footer(lang))
                .child(hint_row(lang, hints, note).debug_selector(|| HINTS.into())),
        )
}

/// The row of hints at the bar's right end: what the pad buttons (or keys) do, in the order
/// given, or `note` in their place. As tall as the footer's line whatever is in it.
pub fn hint_row(lang: Lang, Hints(hints, style, click): Hints<'_>, note: Option<Str>) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(space(6))
        .h(glyph_size())
        .children(
            hints
                .iter()
                .map(|&(input, label)| hint(lang, input, label, style, click)),
        )
        .children(note.map(|note| {
            div()
                .debug_selector(|| NOTE.into())
                .flex_none()
                .text(theme::CAPTION)
                .text_color(rgb(theme::MUTED))
                .child(t(lang, note))
        }))
}

/// The header: the mark, the title (Home's: the brand, and after it Home's `tabs`), the badge.
fn header(
    lang: Lang,
    heading: Heading,
    badge: Option<SharedString>,
    tabs: Option<gpui::AnyElement>,
) -> Div {
    let title = div().debug_selector(|| TITLE.into()).flex_1().min_w_0();
    let title = match heading.clone() {
        Heading::Mark => title.flex().items_center(),
        Heading::Title(name) => title.truncate().text(theme::TITLE).child(t(lang, name)),
        Heading::Named(name, about) => title
            .truncate()
            .text(theme::TITLE)
            .child(format!("{} – {about}", t(lang, name))),
        Heading::Steps(..) => title,
        Heading::Brand => title.flex().items_center().gap(space(8)).child(
            div()
                .debug_selector(|| BRAND.into())
                .flex_none()
                .flex()
                .items_center()
                .gap(space(3))
                .child(brand::logo_text(space(6)))
                .child(
                    div()
                        .text(theme::HEADING)
                        .text_color(rgb(theme::MUTED))
                        .child(brand::PRODUCT_WORD),
                ),
        ),
    };
    let title = match heading {
        Heading::Steps(name, at, of) => title
            .flex()
            .items_center()
            .justify_between()
            .gap(space(6))
            .children(name.map(|name| {
                div()
                    .debug_selector(|| STEPS_TITLE.into())
                    .min_w_0()
                    .truncate()
                    .text(theme::TITLE)
                    .child(t(lang, name))
            }))
            .child(steps(lang, at, of)),
        _ => title,
    };
    let title = title.children(tabs);
    div()
        .debug_selector(|| HEADER.into())
        .flex_none()
        .h(header_height())
        .flex()
        .items_center()
        .gap(space(4))
        .child(brand::logo_mark(header_height()))
        .child(title)
        .children(badge.map(|badge| {
            div()
                .debug_selector(|| BADGE.into())
                .flex_none()
                .px(space(3))
                .py(space(1))
                .rounded(theme::radius())
                .border(theme::thin())
                .border_color(rgb(theme::WARM))
                .text(theme::CAPTION)
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(theme::WARM))
                .child(badge)
        }))
}

/// The debug selector of a screen of steps' place in them (`Heading::Steps`).
pub const STEPS: &str = "chrome-steps";
/// The debug selector of a screen of steps' title, when it is shown.
pub const STEPS_TITLE: &str = "chrome-steps-title";

/// „Krok 2 z 3” and a dot per step: the steps done in the brand's colour, the one shown a longer bar of it, those to
/// come in the quiet line colour.
pub fn steps(lang: Lang, at: usize, of: usize) -> Div {
    let dots = (1..=of).map(|i| {
        let (wide, colour) = match i.cmp(&at) {
            std::cmp::Ordering::Less => (false, theme::BRAND),
            std::cmp::Ordering::Equal => (true, theme::BRAND_HI),
            std::cmp::Ordering::Greater => (false, theme::CONTROL_LINE),
        };
        div()
            .flex_none()
            .h(space(2))
            .w(if wide { space(6) } else { space(2) })
            .rounded_full()
            .bg(rgb(colour))
    });
    div()
        .debug_selector(|| STEPS.into())
        .flex_none()
        .flex()
        .items_center()
        .gap(space(3))
        .child(
            div()
                .text(theme::BODY)
                .text_color(rgb(theme::MUTED))
                .whitespace_nowrap()
                .child(crate::i18n::fill(
                    t(lang, Str::SetupStepOf),
                    &[&at.to_string(), &of.to_string()],
                )),
        )
        .child(div().flex().items_center().gap(space(2)).children(dots))
}

/// "Wykonane przez BWitek.dev" with the author's mark.
fn footer(lang: Lang) -> Div {
    div()
        .debug_selector(|| FOOTER.into())
        .flex_none()
        .flex()
        .items_center()
        .gap(space(2))
        .h(glyph_size())
        .text(theme::CAPTION)
        .text_color(rgb(theme::MUTED))
        .child(brand::bwitek_mark(space(5)))
        .child(t(lang, Str::Footer))
}

/// The debug selector of the hint for `input` (a clickable one).
pub fn hint_selector(input: NavInput) -> String {
    format!("hint-{input:?}")
}

/// One hint: the glyph and its word. With `click`, a button for the mouse and touch (any but a direction, which names
/// four inputs at once): a press does what the input does.
fn hint(
    lang: Lang,
    input: NavInput,
    label: Str,
    style: GlyphStyle,
    click: Option<&HintClick>,
) -> Div {
    let el = div()
        .flex_none()
        .flex()
        .items_center()
        .gap(space(2))
        .text(theme::CAPTION)
        .child(glyph(input, style))
        .child(t(lang, label));
    match click {
        Some(click) if !matches!(input, NavInput::Move(_)) => {
            let click = click.clone();
            el.debug_selector(move || hint_selector(input))
                .cursor_pointer()
                .rounded(theme::radius())
                .hover(|s| s.bg(rgb(theme::RAISE)))
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    click(input, window, cx);
                })
        }
        _ => el,
    }
}

/// A line of help that names an input: `text`'s `{}` drawn as `input`'s glyph in `style`, the one the hint bar
/// shows (A on a pad, Enter on a keyboard; audit item 7), so the words never name a button the player is not
/// using. Words wrap as text does, the glyph stays whole between them.
pub fn glyph_text(text: &str, input: NavInput, style: GlyphStyle) -> Div {
    let (before, after) = text.split_once("{}").unwrap_or((text, ""));
    let words = |part: &str| {
        part.split_whitespace()
            .map(|w| div().flex_none().child(SharedString::from(w.to_string())))
            .collect::<Vec<_>>()
    };
    let has_glyph = text.contains("{}");
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(space(1))
        .gap_y(space(1))
        .children(words(before))
        .children(has_glyph.then(|| glyph(input, style)))
        .children(words(after))
}

/// The glyph of one input: a pad button as it looks on the pad (a light disc with its letter;
/// LB/RB wider), or with `GlyphStyle::Keys` the key cap of the key that does the same (a light
/// rounded key with its name: Enter, Esc, Q, E, the arrows). Drawn, so it never depends on a
/// font having Ⓐ; one rule centres every label ([`labelled`]).
pub fn glyph(input: NavInput, style: GlyphStyle) -> Div {
    if let Some(label) = input::glyph_label(input, style) {
        return labelled(label, style);
    }
    match input {
        NavInput::Move(_) => {
            let arm = || div().absolute().bg(rgb(theme::INK)).rounded(theme::thin());
            let (long, short, offset) = (glyph_size(), space(2), space(2));
            div()
                .relative()
                .flex_none()
                .size(glyph_size())
                .child(arm().left_0().top(offset).w(long).h(short))
                .child(arm().top_0().left(offset).w(short).h(long))
        }
        // Menu (and anything else without a label): three lines on the disc.
        _ => glyph_disc()
            .flex_col()
            .gap(theme::thin())
            .children((0..3).map(|_| div().w(space(3)).h(theme::thin()).bg(rgb(theme::BG)))),
    }
}

/// The glyph of a pad control that only the on-screen keyboard's hint strip names (X, Y, LT,
/// RT, Start, Select; the others as [`glyph`] draws them).
pub fn pad_glyph(control: crate::osk::controls::Control) -> Div {
    use crate::osk::controls::Control;
    let label = match control {
        Control::A => "A",
        Control::B => "B",
        Control::X => "X",
        Control::Y => "Y",
        Control::Lb => "LB",
        Control::Rb => "RB",
        Control::Lt => "LT",
        Control::Rt => "RT",
        Control::Start => return glyph(NavInput::Menu, GlyphStyle::Pad),
        Control::DPad | Control::LeftStick => {
            return glyph(NavInput::Move(crate::input::Dir::Up), GlyphStyle::Pad);
        }
        // Select (View): two small windows on the disc.
        _ => {
            let pane = || {
                div()
                    .w(space(2))
                    .h(space(2))
                    .border(theme::thin())
                    .border_color(rgb(theme::BG))
            };
            return glyph_disc().gap(theme::thin()).child(pane()).child(pane());
        }
    };
    labelled(label, GlyphStyle::Pad)
}

fn glyph_disc() -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .h(glyph_size())
        .min_w(glyph_size())
        .rounded(space(3))
        .bg(rgb(theme::INK))
}

/// A disc (pad) or a key cap (keys) with `letters` on it, their ink in its middle.
fn labelled(letters: &'static str, style: GlyphStyle) -> Div {
    // The letters' ink in the glyph's middle. The glyph has an exact size (one letter: a circle
    // or a square key; more: as wide as their advance and the padding), and the letters fill
    // it: centred across by text alignment and down by a line as tall as the glyph, both
    // computed in fractions, so no rounding of a shrink-wrapped text box moves them (it did, by
    // up to a device pixel at the Deck's 7.68 px rem). What is left is the font's own offset of
    // the ink from its advance and line box, read off its tables (`theme::GlyphCentring`).
    let centring = theme::glyph_centring();
    let at = theme::GLYPH_LABELS.iter().position(|l| *l == letters);
    let (up, left) = at.map_or((0.0, 0.0), |i| (centring.up[i], centring.left[i]));
    let size = theme::GLYPH.size;
    let width = match at {
        Some(i) if letters.chars().count() > 1 => rems(centring.width[i] * size + 2.0 * space(2).0),
        _ => glyph_size(),
    };
    let shape = match style {
        GlyphStyle::Pad => glyph_disc(),
        // A key: the same light face with small corners, so a key never reads as a button.
        GlyphStyle::Keys => glyph_disc().rounded(space(1)),
    };
    shape
        .relative()
        .w(width)
        .text_color(rgb(theme::BG))
        .text(theme::GLYPH)
        .child(
            div()
                .debug_selector(move || format!("glyph-{letters}"))
                .absolute()
                .top(rems(-up * size))
                .left(rems(-left * size))
                .w(width)
                .h(glyph_size())
                .line_height(glyph_size())
                .text_center()
                .whitespace_nowrap()
                .child(letters),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_host;

    /// Every label a hint glyph can carry is measured (`theme::GLYPH_LABELS`): one that is not gets a disc's width, and
    /// „Del” on a keyboard was squeezed into it, its letters touching the cap's edges.
    #[test]
    fn every_glyph_label_is_measured_and_fits_its_cap() {
        use crate::input::Dir;
        let inputs = [
            NavInput::Accept,
            NavInput::Back,
            NavInput::PrevTab,
            NavInput::NextTab,
            NavInput::Options,
            NavInput::Menu,
            NavInput::Move(Dir::Left),
            NavInput::Move(Dir::Up),
        ];
        let centring = theme::glyph_centring();
        for style in [GlyphStyle::Pad, GlyphStyle::Keys] {
            for input in inputs {
                let Some(label) = input::glyph_label(input, style) else {
                    continue;
                };
                let at = theme::GLYPH_LABELS.iter().position(|l| *l == label);
                assert!(
                    at.is_some(),
                    "{label} ({input:?}, {style:?}) is not in theme::GLYPH_LABELS"
                );
                if label.chars().count() > 1 {
                    assert!(
                        centring.width[at.unwrap()] > 0.0,
                        "{label} has no measured width"
                    );
                }
            }
        }
    }

    /// The letters on the pad glyphs are centred by the font's metrics: measured on the
    /// embedded Bold's own tables, small, and the same rule for every label.
    #[test]
    fn glyph_letters_are_centred_by_the_font_metrics() {
        // The rule itself: ink from the baseline to the cap height, in a box that centres
        // ascent + descent.
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(near(theme::ink_up(0.9, 0.3, 0.0, 0.7), -0.05));
        assert!(near(theme::ink_up(0.95, 0.25, 0.0, 0.7), 0.0));
        // Ink off the baseline (an arrow): only its middle counts.
        assert!(near(theme::ink_up(0.95, 0.25, 0.2, 0.5), 0.0));
        // Side bearings 10 and 30 on an advance of 100: the ink's middle is 10 left.
        assert_eq!(theme::ink_left(10.0, 70.0, 100.0), -10.0);
        let measured = theme::measure_glyphs(theme::FONTS[2]).expect("measured");
        assert_eq!(theme::glyph_centring(), measured);
        assert!(measured.up.iter().all(|u| u.abs() < 0.2), "{measured:?}");
        assert!(measured.left.iter().all(|l| l.abs() < 0.1), "{measured:?}");
        assert_ne!(measured, theme::GlyphCentring::default(), "real numbers");
    }

    use gpui::{Bounds, Pixels, px, size};

    const HINT_SET: [(NavInput, Str); 2] =
        [(NavInput::Accept, Str::Select), (NavInput::Back, Str::Back)];

    /// Logical size and scale of the screens the frame must fit: the Deck in gaming mode, a
    /// 1080p TV at scale 2, 4K at scale 2 (or 1080p at scale 1), and the Deck's panel at scale 1.
    const SCREENS: [(f32, f32, f32); 5] = [
        (614.4, 384.0, 200.0 / 96.0),
        (960.0, 540.0, 2.0),
        (1920.0, 1080.0, 2.0),
        (1920.0, 1080.0, 1.0),
        (1280.0, 800.0, 1.0),
    ];

    fn inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
        // GPUI snaps layout to device pixels.
        let eps = px(1.0);
        inner.left() >= outer.left() - eps
            && inner.right() <= outer.right() + eps
            && inner.top() >= outer.top() - eps
            && inner.bottom() <= outer.bottom() + eps
    }

    #[test]
    fn frame_fits_every_screen_in_both_languages() {
        test_host::run(|cx| {
            let cases = SCREENS.into_iter().flat_map(|screen| {
                [Lang::Pl, Lang::En].into_iter().flat_map(move |lang| {
                    crate::i18n::SCREEN_TITLES
                        .iter()
                        .map(move |&title| (screen, lang, title))
                })
            });
            for ((w, h, scale), lang, title) in cases {
                {
                    let viewport = size(px(w), px(h));
                    let rem = theme::rem_for_window(viewport, scale);
                    let cx = test_host::open(cx, viewport, scale, move || {
                        // The body holds the same title laid out freely, to measure it.
                        let free = div()
                            .debug_selector(|| "free-title".into())
                            .flex_none()
                            .whitespace_nowrap()
                            .text(theme::TITLE)
                            .child(t(lang, title));
                        let body = div().size_full().flex().items_start().child(free);
                        frame(
                            lang,
                            title,
                            Some(t(lang, Str::DemoBadge).into()),
                            body,
                            Hints(&HINT_SET, GlyphStyle::Pad, None),
                            None,
                            None,
                        )
                        .into_any_element()
                    });
                    let what = format!("{w}×{h}@{scale} {lang:?} {title:?}");

                    // Everything stays inside the TV-safe area.
                    let safe = Bounds::from_corners(
                        gpui::point(px(theme::SAFE_X * rem), px(theme::SAFE_Y * rem)),
                        gpui::point(px(w - theme::SAFE_X * rem), px(h - theme::SAFE_Y * rem)),
                    );
                    let header = test_host::bounds(cx, HEADER);
                    let title = test_host::bounds(cx, TITLE);
                    let body = test_host::bounds(cx, BODY);
                    let footer = test_host::bounds(cx, FOOTER);
                    let hints = test_host::bounds(cx, HINTS);
                    let badge = test_host::bounds(cx, BADGE);
                    assert!(
                        title.right() <= badge.left(),
                        "{what}: title under the badge"
                    );
                    for (name, b) in [
                        ("badge", badge),
                        ("header", header),
                        ("title", title),
                        ("body", body),
                        ("footer", footer),
                        ("hints", hints),
                    ] {
                        assert!(inside(b, safe), "{what}: {name} {b:?} outside {safe:?}");
                    }

                    // The title is whole: its box is at least as wide as the text wants.
                    let wanted = test_host::bounds(cx, "free-title").size.width;
                    assert!(wanted > px(4. * rem), "{what}: {wanted:?}");
                    assert!(
                        title.size.width >= wanted,
                        "{what}: title is truncated ({:?} of {wanted:?})",
                        title.size.width
                    );

                    // Top to bottom without overlap; footer and hints share one line.
                    assert!(header.bottom() <= body.top(), "{what}");
                    assert!(body.bottom() <= footer.top(), "{what}");
                    assert!(body.bottom() <= hints.top(), "{what}");
                    assert!(
                        footer.right() < hints.left(),
                        "{what}: footer runs into the hints"
                    );
                    assert!(
                        (footer.center().y - hints.center().y).abs() < px(0.5),
                        "{what}: footer and hints are not on one line"
                    );
                    assert!((header.size.height.as_f32() - header_height().0 * rem).abs() <= 1.0);

                    // The body gets the room the budget promises, across the whole safe width.
                    let body_rem = size(
                        body.size.width.as_f32() / rem,
                        body.size.height.as_f32() / rem,
                    );
                    assert!(body_rem.width >= 71.8, "{what}: body {body_rem:?}");
                    assert!(body_rem.height >= 32.5, "{what}: body {body_rem:?}");
                    println!(
                        "{what}: rem {rem:.2}, body {:.1}×{:.1} rem",
                        body_rem.width, body_rem.height
                    );
                }
            }
        });
    }

    /// Home's header is the brand: the lettering and the word LAUNCHER, whole, on one line
    /// with the mark, clear of the badge, at every size.
    #[test]
    fn the_brand_heading_fits_every_screen() {
        test_host::run(|cx| {
            for (w, h, scale) in SCREENS {
                let viewport = size(px(w), px(h));
                let rem = theme::rem_for_window(viewport, scale);
                let cx = test_host::open(cx, viewport, scale, || {
                    let body = div().size_full();
                    frame(
                        Lang::Pl,
                        Heading::Brand,
                        Some(t(Lang::Pl, Str::DemoBadge).into()),
                        body,
                        Hints(&HINT_SET, GlyphStyle::Pad, None),
                        None,
                        None,
                    )
                    .into_any_element()
                });
                let what = format!("{w}×{h}@{scale}");
                let header = test_host::bounds(cx, HEADER);
                let title = test_host::bounds(cx, TITLE);
                let lockup = test_host::bounds(cx, BRAND);
                let badge = test_host::bounds(cx, BADGE);
                assert!(inside(lockup, header), "{what}: {lockup:?} in {header:?}");
                assert!(inside(lockup, title), "{what}: the lockup is cut");
                assert!(lockup.right() < badge.left(), "{what}");
                // The lettering (1.5 rem tall, 912:81) and the word after it.
                assert!(
                    lockup.size.width.as_f32() > 22.0 * rem,
                    "{what}: {lockup:?}"
                );
                assert!(
                    lockup.size.width.as_f32() < 30.0 * rem,
                    "{what}: {lockup:?}"
                );
            }
        });
    }

    /// The layout tests mean something only if the test window shapes text with the embedded
    /// font, not a stand-in with one width for every letter.
    #[test]
    fn tests_measure_real_text() {
        test_host::run(|cx| {
            let cx = test_host::open(cx, size(px(1280.), px(800.)), 1.0, || {
                let word = |text: &'static str| {
                    div()
                        .flex_none()
                        .debug_selector(move || text.into())
                        .child(text)
                };
                div()
                    .flex()
                    .font_family(theme::FONT_FAMILY)
                    .child(word("iiii"))
                    .child(word("WWWW"))
                    .into_any_element()
            });
            assert!(cx.update(|_, cx| {
                cx.text_system()
                    .all_font_names()
                    .iter()
                    .any(|name| name == theme::FONT_FAMILY)
            }));
            let (narrow, wide) = (test_host::bounds(cx, "iiii"), test_host::bounds(cx, "WWWW"));
            assert!(narrow.size.width > px(4.), "{narrow:?}");
            assert!(
                wide.size.width > narrow.size.width * 2.5,
                "{narrow:?} {wide:?}"
            );
        });
    }

    /// A body with more in it than fits (what ran off the Deck's screen) is cut at the body's
    /// edge: it pushes neither the bar nor the footer.
    #[test]
    fn an_overfull_body_moves_nothing() {
        test_host::run(|cx| {
            for (w, h, scale) in SCREENS {
                let viewport = size(px(w), px(h));
                let parts = [HEADER, BODY, FOOTER, HINTS];
                let empty: Vec<_> = {
                    let cx = test_host::open(cx, viewport, scale, || {
                        frame(
                            Lang::Pl,
                            Str::Advanced,
                            None,
                            div().size_full(),
                            Hints(&HINT_SET, GlyphStyle::Pad, None),
                            None,
                            None,
                        )
                        .into_any_element()
                    });
                    parts.iter().map(|p| test_host::bounds(cx, p)).collect()
                };
                let cx = test_host::open(cx, viewport, scale, || {
                    let huge = div()
                        .debug_selector(|| "huge".into())
                        .flex_none()
                        .w(rems(200.))
                        .h(rems(100.));
                    frame(
                        Lang::Pl,
                        Str::Advanced,
                        None,
                        huge,
                        Hints(&HINT_SET, GlyphStyle::Pad, None),
                        None,
                        None,
                    )
                    .into_any_element()
                });
                let full: Vec<_> = parts.iter().map(|p| test_host::bounds(cx, p)).collect();
                assert_eq!(full, empty, "{w}×{h}@{scale}");
                assert!(test_host::bounds(cx, "huge").size.height > empty[1].size.height);
            }
        });
    }

    /// In a window below the grid (a tiled half of a small screen) nothing falls off: the bar
    /// wraps and the body keeps what is left.
    #[test]
    fn frame_survives_a_window_below_the_grid() {
        test_host::run(|cx| {
            let viewport = size(px(480.), px(540.));
            let cx = test_host::open(cx, viewport, 1.0, || {
                frame(
                    Lang::Pl,
                    Str::LoginTitle,
                    None,
                    div().size_full(),
                    Hints(&HINT_SET, GlyphStyle::Pad, None),
                    None,
                    None,
                )
                .into_any_element()
            });
            let window =
                Bounds::from_corners(gpui::point(px(0.), px(0.)), gpui::point(px(480.), px(540.)));
            for selector in [HEADER, TITLE, BODY, FOOTER, HINTS] {
                let b = test_host::bounds(cx, selector);
                assert!(inside(b, window), "{selector} {b:?}");
            }
            let (footer, hints) = (test_host::bounds(cx, FOOTER), test_host::bounds(cx, HINTS));
            assert!(footer.bottom() <= hints.top() || footer.right() <= hints.left());
            assert!(test_host::bounds(cx, BODY).size.height > px(100.));
        });
    }

    /// The widest bar there is, a tabbed shell page's (Zmień, Karty, Wybierz, Wstecz), with key
    /// caps (Enter and Esc are wider than A and B) stays on the footer's line inside the safe
    /// area on every screen, in both languages.
    #[test]
    fn the_widest_hint_bar_fits_with_key_caps() {
        use crate::input::Dir;
        const WIDEST: [(NavInput, Str); 4] = [
            (NavInput::Move(Dir::Left), Str::Change),
            (NavInput::NextTab, Str::LibTabs),
            (NavInput::Accept, Str::Select),
            (NavInput::Back, Str::Back),
        ];
        test_host::run(|cx| {
            for ((w, h, scale), lang) in SCREENS
                .into_iter()
                .flat_map(|s| [Lang::Pl, Lang::En].map(|l| (s, l)))
            {
                let viewport = size(px(w), px(h));
                let rem = theme::rem_for_window(viewport, scale);
                let cx = test_host::open(cx, viewport, scale, move || {
                    frame(
                        lang,
                        Str::Advanced,
                        None,
                        div().size_full(),
                        Hints(&WIDEST, GlyphStyle::Keys, None),
                        None,
                        None,
                    )
                    .into_any_element()
                });
                let what = format!("{w}×{h}@{scale} {lang:?}");
                let footer = test_host::bounds(cx, FOOTER);
                let hints = test_host::bounds(cx, HINTS);
                assert!(
                    footer.right() < hints.left(),
                    "{what}: footer runs into the hints"
                );
                assert!(
                    (footer.center().y - hints.center().y).abs() < px(0.5),
                    "{what}: the bar wrapped"
                );
                assert!(hints.right() <= px(w - theme::SAFE_X * rem + 1.0), "{what}");
            }
        });
    }

    #[test]
    fn every_input_has_a_glyph_in_both_styles() {
        test_host::run(|cx| {
            use crate::input::Dir;
            let inputs = [
                NavInput::Accept,
                NavInput::Back,
                NavInput::Menu,
                NavInput::PrevTab,
                NavInput::NextTab,
                NavInput::Move(Dir::Up),
                NavInput::Move(Dir::Left),
            ];
            for style in [GlyphStyle::Pad, GlyphStyle::Keys] {
                let viewport = size(px(1280.), px(800.));
                let cx = test_host::open(cx, viewport, 1.0, move || {
                    div()
                        .flex()
                        .children(inputs.iter().enumerate().map(|(i, &input)| {
                            glyph(input, style).debug_selector(move || format!("glyph-{i}"))
                        }))
                        .into_any_element()
                });
                let names = [
                    "glyph-0", "glyph-1", "glyph-2", "glyph-3", "glyph-4", "glyph-5", "glyph-6",
                ];
                for name in names {
                    let b = test_host::bounds(cx, name);
                    // One and a half rem tall at rem 16; the bumpers and named keys are wider.
                    assert_eq!(b.size.height, px(24.), "{style:?} {name}");
                    assert!(b.size.width >= px(24.), "{style:?} {name}");
                }
                // LB, and the Enter key, are wider than tall; Q is a square key.
                let lb_wide = test_host::bounds(cx, "glyph-3").size.width > px(24.);
                assert_eq!(lb_wide, style == GlyphStyle::Pad);
                let enter_wide = test_host::bounds(cx, "glyph-0").size.width > px(24.);
                assert_eq!(enter_wide, style == GlyphStyle::Keys);
                // Every label that is drawn as letters is one of the measured ones.
                for &input in &inputs {
                    if let Some(label) = input::glyph_label(input, style) {
                        assert!(theme::GLYPH_LABELS.contains(&label), "{label}");
                    }
                }
            }
        });
    }
}
