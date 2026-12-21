//! The design system's tokens: colours, the base size, the type scale, the spacing grid and
//! the embedded font. Screens are built only from these.
//!
//! Everything is sized in rem, and one rem is 1/80 of the screen's width or 1/45 of its height,
//! whichever is smaller ([`rem_for_window`]). So every screen is laid out on the same grid of
//! at least 80×45 rem, whether it is the Deck's 1280×800 panel, a 1080p TV or a 4K one.

use std::borrow::Cow;
use std::time::Duration;

use gpui::{FontWeight, Pixels, Rems, Size, Styled, px, relative, rems, size};

/// Page background.
pub const BG: u32 = 0x0d0f19;
/// Panels.
pub const SURFACE: u32 = 0x151826;
/// Raised items (tiles, buttons).
pub const RAISE: u32 = 0x1c2033;
/// Borders and separators.
pub const LINE: u32 = 0x2c3149;
/// Main text.
pub const INK: u32 = 0xf1f1f4;
/// Secondary text: a light grey, so a caption (24 px on a 1080p TV, the smallest text there is) reads from a sofa
/// (UI polish item 9; was 0xa9acbd).
pub const MUTED: u32 = 0xb9bccb;
/// Brand red: the logo and the Steam cover's stripe. Never a fill under small text (white on
/// it is 3.34:1), never the focus colour (that is `BRAND_HI` with the `FOCUS` fill) and never
/// a progress bar (that is `PROGRESS`).
pub const BRAND: u32 = 0xef4444;
/// The test build's logo mark (the ONLY visual difference between the two builds is the colour of
/// the Playergency mark): a violet of the brand red's lightness (CIE L* 54.9 against the red's 55.0, hue 258°; 5.0:1
/// on `BG` against the red's 5.1:1), so the mark keeps its weight and contrast. `scripts/make-test-art.sh` paints the
/// test build's icons and Steam pictures in it.
pub const TEST_MARK: u32 = 0x9368f8;
/// The logo mark's colour in this build: `BRAND`, the test build's `TEST_MARK`.
pub const LOGO_MARK: u32 = if crate::IDENTITY.is_test() {
    TEST_MARK
} else {
    BRAND
};
/// Lighter brand red: the focus ring, and nothing that is not the focus.
pub const BRAND_HI: u32 = 0xf36a6a;
/// Something failed: the error mark. A hot vermilion, plainly not the pink coral of the
/// focus ring beside it in a message (CIE76 ΔE 38 apart; the old `#ff453a` was 27 and still
/// read as the same red), nor the amber of a warning, and readable on the page, on a panel
/// and on a resting item (4.5:1 or better); it never stands on the focus fill.
pub const ERROR: u32 = 0xff3a1f;
/// The fill of a progress bar, focused or not: near-white, so "this much is done" is neither
/// the focus coral nor the error red, and it stays the same colour when the focus leaves
/// the item the bar is in.
pub const PROGRESS: u32 = 0xf1f1f4;
/// The empty part of a progress bar: 3:1 or better on every fill a bar stands on (the page,
/// a panel, a resting item, Home's tile at rest and focused), so the part still to come is
/// seen from the sofa; `PROGRESS` on it is 3.5:1.
pub const PROGRESS_TRACK: u32 = 0x737a9e;
/// Warnings.
pub const WARM: u32 = 0xf5a33b;
/// Live, OK.
pub const LIVE: u32 = 0x3ddc84;

/// Status text: how something stands, said by a short word or phrase that keeps its meaning without the colour
/// („Zainstalowane”, „Już tu jest”, „włączone”). One colour per meaning, each 4.5:1 or better on every fill a text
/// stands on, the focused row's included (`status_and_meta_text_reads_everywhere`). Longer sentences stay `INK`
/// beside a coloured icon ([`crate::ui::widgets::Notice`]).
///
/// Done, there, on, fine.
pub const TEXT_OK: u32 = LIVE;
/// Needs attention, but nothing is broken: an older or newer version, a beta, something left out.
pub const TEXT_WARN: u32 = WARM;
/// Failed, refused, cannot be used. The error mark's vermilion made light enough for the focus fill
/// (`ERROR` itself is 3.9:1 there), still plainly not the focus coral nor the warning amber.
pub const TEXT_DANGER: u32 = 0xff602b;

/// Meta text: what a row or a card says about a thing beside its name (its loader, its mod count). Quieter than the
/// status colours (less saturated, never green, amber or red), so a status still stands out on the same line; the
/// version stays `INK` and a date `MUTED`.
///
/// A count (mods, worlds, servers): a quiet teal.
pub const META_COUNT: u32 = 0x7cc6c8;

/// A loader's name in its own colour, sampled from the project's own logo (Forge: its site's theme colour; Babric: its
/// GitHub organisation's picture), its lightness raised until it reads on the focus fill, the hue kept. Vanilla has no
/// brand of its own: `MUTED`.
pub const LOADER_FABRIC: u32 = 0xe3d0a0;
pub const LOADER_QUILT: u32 = 0xbd92e4;
pub const LOADER_NEOFORGE: u32 = 0xd4966a;
pub const LOADER_FORGE: u32 = 0x80a8d2;
pub const LOADER_LEGACY_FABRIC: u32 = 0x50b1ec;
pub const LOADER_BABRIC: u32 = 0xe1b68d;
pub const LOADER_VANILLA: u32 = MUTED;

/// What a piece of text means, and so its colour (`colour`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    /// Its place's usual colour.
    #[default]
    Plain,
    Ok,
    Warn,
    Danger,
    /// Meta text in a colour of its own (a loader, a count).
    Meta(u32),
}

impl Tone {
    /// The colour of text of this tone, `plain` for [`Tone::Plain`].
    pub const fn colour(self, plain: u32) -> u32 {
        match self {
            Tone::Plain => plain,
            Tone::Ok => TEXT_OK,
            Tone::Warn => TEXT_WARN,
            Tone::Danger => TEXT_DANGER,
            Tone::Meta(c) => c,
        }
    }
}

/// A focused item's fill: `RAISE` with 15 % of `BRAND` over it. With the `BRAND_HI` border it
/// makes the focus a change of fill and of outline, not of outline alone.
pub const FOCUS: u32 = 0x3c2536;
/// The primary action at rest (Home's tile while something else has the focus): `RAISE` with
/// 8 % of `BRAND` over it, inside the neutral `CONTROL_LINE` outline every resting control
/// has. Its size, title and tint make it the main thing on the screen; no red outline, so the
/// focus ring is the only red box there is.
pub const PRIMARY: u32 = 0x2d2334;
/// The outline of a control at rest (buttons, rows, Home's tile): a neutral grey-blue that
/// marks the control's edge at 3:1 or better against the page and inside a message (the
/// boundary WCAG asks of a control). The focus ring is told from it by its hue, its
/// brightness (1.9:1) and the fill that changes with it.
pub const CONTROL_LINE: u32 = 0x5f668c;
/// The outline of a focused item that takes no A now (Home's tile at work, or while the game
/// runs): the focus is there, and it is plainly not the colour that invites a press.
pub const FOCUS_INERT: u32 = MUTED;
/// How much of its colour an unavailable drawn part keeps (the switch of a setting that
/// cannot be changed here, an arrow that leads nowhere). Text is never dimmed this way: see
/// [`DIMMED`].
pub const DISABLED_OPACITY: f32 = 0.4;
/// Text one step under [`MUTED`], for what cannot be used now: the explanation and the word
/// "niedostępne" of a setting that cannot be changed here, the label of a button that does
/// nothing while the game runs. Still 4.5:1 or better on a resting item and on the focus
/// fill. The name of such a setting is `MUTED`, so each line of the row is one step under
/// its usual colour (`INK` over `MUTED`) and the name is never the fainter of the two.
pub const DIMMED: u32 = 0x9094aa;

/// A colour a game's icon can wear: a rounded tile of it with the Playergency mark drawn white on it (`ui::brand::icon_tile`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconColour {
    /// What `instances/<id>/pgl-icon` keeps (`colour:<id>`): never changed once released.
    pub id: &'static str,
    pub rgb: u32,
    /// Its name, read out for the picker's tile (the tile shows only the colour).
    pub name: crate::i18n::Str,
}

/// The icon colours, in the order the picker shows them. Each carries the white mark at 4.5:1 or better (3:1 is
/// what a graphic needs), none reads as the brand red or the focus coral, and they stay apart from each other (the
/// palette's test holds all three).
pub const ICON_COLOURS: [IconColour; 10] = {
    use crate::i18n::Str;
    const fn c(id: &'static str, rgb: u32, name: Str) -> IconColour {
        IconColour { id, rgb, name }
    }
    [
        c("red", 0x8b1a1a, Str::LibColourRed),
        c("orange", 0xc2570c, Str::LibColourOrange),
        c("amber", 0x8a6a00, Str::LibColourAmber),
        c("green", 0x15803d, Str::LibColourGreen),
        c("teal", 0x0f766e, Str::LibColourTeal),
        c("blue", 0x0369a1, Str::LibColourBlue),
        c("indigo", 0x3730a3, Str::LibColourIndigo),
        c("violet", 0x9333ea, Str::LibColourViolet),
        c("pink", 0xbe185d, Str::LibColourPink),
        c("slate", 0x57534e, Str::LibColourSlate),
    ]
};

/// Icon colour `id`, `None` for an id that is not one.
pub fn icon_colour(id: &str) -> Option<&'static IconColour> {
    ICON_COLOURS.iter().find(|c| c.id == id)
}

/// Motion is quick and has a reason. The focus moving from one item to the next.
pub const MOTION_FOCUS: Duration = Duration::from_millis(120);
/// A screen or dialog arriving or leaving.
pub const MOTION_SCREEN: Duration = Duration::from_millis(200);

/// The one easing curve: fast out, gentle landing. Takes and returns 0 to 1.
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(5)
}

/// Typographic family name of the embedded font (name ID 16, else ID 1).
pub const FONT_FAMILY: &str = "Bricolage Grotesque";

/// Regular (400), SemiBold (600) and Bold (700), in that order.
pub const FONTS: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/BricolageGrotesque-Regular.ttf"),
    include_bytes!("../assets/fonts/BricolageGrotesque-SemiBold.ttf"),
    include_bytes!("../assets/fonts/BricolageGrotesque-Bold.ttf"),
];

const REM_MIN: f32 = 14.0;
const REM_MAX: f32 = 72.0;

/// Base size in logical pixels: `clamp(min(h / 45, w / 80), 14, 72)`, so text stays readable
/// from the Deck (1280×800 → 16) to a 4K TV (3840×2160 → 48).
pub fn rem_for(viewport: Size<Pixels>) -> f32 {
    let w = viewport.width.as_f32();
    let h = viewport.height.as_f32();
    (h / 45.0).min(w / 80.0).clamp(REM_MIN, REM_MAX)
}

/// The design grid: at 16:9 the screen is exactly this many rem.
pub const GRID_COLS: f32 = 80.0;
pub const GRID_ROWS: f32 = 45.0;

/// TV-safe margins in rem: 5 % of a 16:9 screen on each side, where an overscanning TV cuts.
pub const SAFE_X: f32 = 4.0;
/// The width of a message over the screen (a failure, a question), in rem: half the grid.
/// Its text then runs about sixty characters to the line.
pub const DIALOG_REM: f32 = GRID_COLS / 2.0;
/// The width of a message with three answers („Usuń z zależnościami”, „Zainstaluj z Iris”, a
/// failure's „Kopiuj diagnostykę”): wide enough for the three on one line in both languages.
pub const DIALOG_WIDE_REM: f32 = 52.0;
pub const SAFE_Y: f32 = 2.25;

/// The smallest window (physical px) that still holds the whole grid, at the smallest rem.
pub const MIN_WINDOW: (f32, f32) = (GRID_COLS * REM_MIN, GRID_ROWS * REM_MIN);
/// The smallest window in logical px whatever the scale: below it a mouse cannot hit things.
pub const MIN_WINDOW_LOGICAL: (f32, f32) = (640.0, 360.0);

/// The minimum size to give a desktop window at `scale_factor`, in logical px: large enough for
/// the whole grid ([`MIN_WINDOW`] physical) and never under [`MIN_WINDOW_LOGICAL`].
pub fn min_window(scale_factor: f32) -> Size<Pixels> {
    let scale = usable_scale(scale_factor);
    size(
        px((MIN_WINDOW.0 / scale).max(MIN_WINDOW_LOGICAL.0)),
        px((MIN_WINDOW.1 / scale).max(MIN_WINDOW_LOGICAL.1)),
    )
}

/// A scale GPUI could not tell us counts as 1.
fn usable_scale(scale_factor: f32) -> f32 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    }
}

/// Base size in logical pixels for a window GPUI reports as `viewport` at `scale_factor`:
/// [`rem_for`] of the physical size, back in logical pixels. The Deck in gaming mode reports
/// 614.4×384 at scale 2 for its 1280×800 panel; clamping logical pixels at 14 there left room
/// for only 44×27 rem, and the 80×45 layout ran off the screen.
pub fn rem_for_window(viewport: Size<Pixels>, scale_factor: f32) -> f32 {
    let scale = usable_scale(scale_factor);
    rem_for(size(viewport.width * scale, viewport.height * scale)) / scale
}

/// The window's size in rem. At least 80×45 unless the window is smaller than [`MIN_WINDOW`].
pub fn grid_for_window(viewport: Size<Pixels>, scale_factor: f32) -> Size<f32> {
    let rem = rem_for_window(viewport, scale_factor);
    size(
        viewport.width.as_f32() / rem,
        viewport.height.as_f32() / rem,
    )
}

/// One step of the type scale: size in rem, line height as a multiple of the size, weight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub line: f32,
    pub weight: FontWeight,
}

impl TextStyle {
    /// The same step drawn `k` times its size (a picture or a keyboard shrunk to a window narrower than it is
    /// drawn for: its words shrink with it, so nothing in it moves against anything else).
    pub fn scaled(self, k: f32) -> TextStyle {
        TextStyle {
            size: self.size * k,
            ..self
        }
    }
}

/// Hints, the footer, explanations under a setting. The smallest text there is.
pub const CAPTION: TextStyle = TextStyle {
    size: 1.0,
    line: 1.4,
    weight: FontWeight::NORMAL,
};
/// Running text, messages, values.
pub const BODY: TextStyle = TextStyle {
    size: 1.25,
    line: 1.4,
    weight: FontWeight::NORMAL,
};
/// Labels of things that act: buttons, setting rows.
pub const LABEL: TextStyle = TextStyle {
    size: 1.25,
    line: 1.4,
    weight: FontWeight::SEMIBOLD,
};
/// Tile and dialog titles.
pub const HEADING: TextStyle = TextStyle {
    size: 1.5,
    line: 1.25,
    weight: FontWeight::SEMIBOLD,
};
/// The screen title in the header.
pub const TITLE: TextStyle = TextStyle {
    size: 2.0,
    line: 1.2,
    weight: FontWeight::SEMIBOLD,
};
/// The one big thing on a screen: the sign-in code, the splash.
pub const DISPLAY: TextStyle = TextStyle {
    size: 3.0,
    line: 1.1,
    weight: FontWeight::BOLD,
};

/// The letter on a pad-button glyph: one line exactly as tall as the letter.
pub const GLYPH: TextStyle = TextStyle {
    size: 1.0,
    line: 1.0,
    weight: FontWeight::BOLD,
};

/// Applies a [`TextStyle`].
pub trait TextStyleExt: Styled + Sized {
    fn text(self, t: TextStyle) -> Self {
        self.text_size(rems(t.size))
            .line_height(relative(t.line))
            .font_weight(t.weight)
    }
}

impl<T: Styled> TextStyleExt for T {}

/// The spacing grid: `steps` quarter-rems. Gaps, paddings and sizes all come from it.
pub fn space(steps: u8) -> Rems {
    rems(f32::from(steps) * 0.25)
}

/// Corner radius of tiles, buttons and rows.
pub fn radius() -> Rems {
    space(2)
}

/// Width of the focus border. Always reserved, so focusing never moves anything: a control
/// at rest draws its outline in it, a focused one its ring.
pub fn focus_border() -> Rems {
    space(1)
}

/// How much the focus ring adds inside the reserved border (`widgets::focus_ring`), so a ring
/// is plainly thicker than a resting outline without moving anything: half the border again.
pub fn focus_ring_inner() -> Rems {
    thin()
}

/// The whole width of a focus ring: the reserved border and the part drawn inside it.
pub fn focus_ring() -> Rems {
    rems(focus_border().0 + focus_ring_inner().0)
}

/// A thin stroke: outlines of small drawn parts (the switch, glyph details). Half a grid step.
pub fn thin() -> Rems {
    rems(0.125)
}

/// A hairline (separators): one logical pixel, whatever the rem.
pub fn hairline() -> Pixels {
    px(1.0)
}

/// Registers the embedded font with GPUI's text system.
pub fn load_fonts(cx: &gpui::App) -> anyhow::Result<()> {
    cx.text_system()
        .add_fonts(FONTS.iter().map(|b| Cow::Borrowed(*b)).collect())
}

/// The labels drawn on hint glyphs (`chrome::glyph`): the pad's buttons, then the keyboard's key
/// caps (`input::key_label`), then the buttons only the on-screen keyboard names (`chrome::pad_glyph`).
pub const GLYPH_LABELS: [&str; 15] = [
    "A", "B", "LB", "RB", "Enter", "Esc", "Q", "E", "←→", "↑↓", "X", "Y", "LT", "RT", "Del",
];

/// How far a glyph's letters are moved so that their ink, not their line box, sits in the middle
/// of the disc, in em of [`GLYPH`]: up by `up[i]` and left by `left[i]` for `GLYPH_LABELS[i]`.
///
/// GPUI centres the font's ascent + descent in the line box and puts the baseline below the
/// ascent; a label's ink runs from its lowest to its highest point (a capital's from the
/// baseline to the cap height, an arrow's around the middle of the x-height). So the ink's
/// middle lies `(ascent − descent − (low + high)) / 2` below the box's middle. Across, a letter's
/// advance carries its side bearings, which differ (A's are not B's): the ink's middle is off the
/// advance's middle by half their difference. Both are read off the embedded Bold's own tables
/// (`hhea`, `glyf`): GPUI's Linux text system reports a synthetic cap height and the advance box
/// as a glyph's bounds, which would put every offset at zero.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GlyphCentring {
    pub up: [f32; GLYPH_LABELS.len()],
    pub left: [f32; GLYPH_LABELS.len()],
    /// The advance of each label, in em: the width its letters take.
    pub width: [f32; GLYPH_LABELS.len()],
}

static GLYPH_CENTRING: std::sync::LazyLock<GlyphCentring> =
    std::sync::LazyLock::new(|| measure_glyphs(FONTS[2]).unwrap_or_default());

/// The centring of [`GlyphCentring`] for the embedded Bold (zero if its tables could not be read).
pub fn glyph_centring() -> GlyphCentring {
    *GLYPH_CENTRING
}

/// The vertical part of [`GlyphCentring`] from the font's metrics (any unit, descent positive)
/// and the ink's lowest and highest point above the baseline.
pub fn ink_up(ascent: f32, descent: f32, low: f32, high: f32) -> f32 {
    (ascent - descent - (low + high)) / 2.0
}

/// The horizontal part: how far the ink's middle (`ink_left`..`ink_right`) lies right of the
/// middle of the advance `0..advance`.
pub fn ink_left(ink_left: f32, ink_right: f32, advance: f32) -> f32 {
    (ink_left + ink_right) / 2.0 - advance / 2.0
}

/// Measures [`GlyphCentring`] on a font file. `None` when a table or a letter is missing: the
/// letters then stay where the line box puts them.
pub fn measure_glyphs(font: &[u8]) -> Option<GlyphCentring> {
    let face = ttf_parser::Face::parse(font, 0).ok()?;
    let em = f32::from(face.units_per_em());
    let (ascent, descent) = (
        f32::from(face.ascender()) / em,
        f32::from(face.descender()).abs() / em,
    );
    let mut out = GlyphCentring::default();
    for (i, label) in GLYPH_LABELS.iter().enumerate() {
        let mut advance = 0.0;
        // The ink's box: left, right, low, high.
        let mut ink: Option<(f32, f32, f32, f32)> = None;
        for c in label.chars() {
            let id = face.glyph_index(c)?;
            let b = face.glyph_bounding_box(id)?;
            let (l, r) = (advance + f32::from(b.x_min), advance + f32::from(b.x_max));
            let (lo, hi) = (f32::from(b.y_min), f32::from(b.y_max));
            ink = Some(ink.map_or((l, r, lo, hi), |(il, ir, ilo, ihi)| {
                (il.min(l), ir.max(r), ilo.min(lo), ihi.max(hi))
            }));
            advance += f32::from(face.glyph_hor_advance(id)?);
        }
        let (l, r, lo, hi) = ink?;
        out.up[i] = ink_up(ascent, descent, lo / em, hi / em);
        out.left[i] = ink_left(l / em, r / em, advance / em);
        out.width[i] = advance / em;
    }
    Some(out)
}

/// Whether the embedded font is really in use. GPUI falls back to a system font silently, so
/// the screen and the report say it out loud.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontStatus {
    pub family: &'static str,
    pub loaded: bool,
}

impl FontStatus {
    /// Loaded means `load_fonts` succeeded and the text system lists `FONT_FAMILY`.
    pub fn from_parts(load: &anyhow::Result<()>, font_names: &[String]) -> FontStatus {
        FontStatus {
            family: FONT_FAMILY,
            loaded: load.is_ok() && font_names.iter().any(|n| n == FONT_FAMILY),
        }
    }

    /// `Bricolage Grotesque – załadowana: tak` (or `nie`).
    pub fn text(&self) -> String {
        let yes_no = if self.loaded { "tak" } else { "nie" };
        format!("{} – załadowana: {yes_no}", self.family)
    }
}

/// Loads the embedded font and checks that the text system now lists it.
pub fn load_and_check(cx: &gpui::App) -> FontStatus {
    let load = load_fonts(cx);
    if let Err(e) = &load {
        eprintln!("fonts: {e}");
    }
    FontStatus::from_parts(&load, &cx.text_system().all_font_names())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rem_scales_with_viewport() {
        assert_eq!(rem_for(size(px(1280.), px(800.))), 16.0);
        assert_eq!(rem_for(size(px(1920.), px(1080.))), 24.0);
        assert_eq!(rem_for(size(px(3840.), px(2160.))), 48.0);
        assert_eq!(rem_for(size(px(640.), px(400.))), 14.0); // clamp low
        assert_eq!(rem_for(size(px(7680.), px(4320.))), 72.0); // clamp high
    }

    /// The sizes the brief names: the Deck in gaming mode (GPUI reports 614.4×384 at scale 2;
    /// the panel's 1280×800 over the X11 scale 200/96), a 1080p TV at scale 2, and 4K at scale 2
    /// or 1080p at scale 1. Each must land on the 80×45 design grid, never below it.
    #[test]
    fn rem_follows_physical_pixels() {
        let close = |a: f32, b: f32| (a - b).abs() < 0.01;
        let cases = [
            (614.4, 384.0, 200.0 / 96.0, 7.68),
            (614.4, 384.0, 2.0, 7.68),
            (960.0, 540.0, 2.0, 12.0),
            (1920.0, 1080.0, 2.0, 24.0),
            (1920.0, 1080.0, 1.0, 24.0),
            (1280.0, 800.0, 1.0, 16.0),
            (3840.0, 2160.0, 1.0, 48.0),
        ];
        for (w, h, scale, rem) in cases {
            let viewport = size(px(w), px(h));
            let got = rem_for_window(viewport, scale);
            assert!(close(got, rem), "{w}×{h}@{scale}: {got}");
            let grid = grid_for_window(viewport, scale);
            assert!(
                grid.width >= GRID_COLS - 0.01 && grid.height >= GRID_ROWS - 0.01,
                "{w}×{h}@{scale}: {grid:?}"
            );
            // Text never smaller than 14 physical px per rem.
            assert!(got * scale >= 14.0 - 0.01);
        }
        // A scale GPUI could not tell us is treated as 1.
        assert_eq!(rem_for_window(size(px(1280.), px(800.)), 0.0), 16.0);
        assert_eq!(rem_for_window(size(px(1280.), px(800.)), f32::NAN), 16.0);
        // The smallest window that still holds the grid.
        let min = size(px(MIN_WINDOW.0), px(MIN_WINDOW.1));
        assert_eq!(rem_for_window(min, 1.0), 14.0);
        assert_eq!(grid_for_window(min, 1.0), size(GRID_COLS, GRID_ROWS));
        // Smaller than that (a tiled half screen), the grid shrinks: screens stay fluid.
        assert!(grid_for_window(size(px(614.4), px(384.)), 1.0).width < 44.0);
    }

    #[test]
    fn min_window_has_a_physical_and_a_logical_floor() {
        // Scale 1: the grid decides. Scale 2 and up: the logical floor does.
        assert_eq!(min_window(1.0), size(px(1120.), px(630.)));
        assert_eq!(min_window(1.5), size(px(1120. / 1.5), px(420.)));
        assert_eq!(min_window(2.0), size(px(640.), px(360.)));
        assert_eq!(min_window(3.0), size(px(640.), px(360.)));
        assert_eq!(min_window(f32::NAN), min_window(1.0));
        // Whatever the scale, the minimum window holds the whole grid.
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let grid = grid_for_window(min_window(scale), scale);
            assert!(grid.width >= GRID_COLS - 0.01 && grid.height >= GRID_ROWS - 0.01);
        }
    }

    #[test]
    fn motion_is_quick_and_eases_out() {
        assert!(MOTION_FOCUS < MOTION_SCREEN && MOTION_SCREEN <= Duration::from_millis(250));
        assert_eq!(
            (ease(0.0), ease(1.0), ease(7.0), ease(-1.0)),
            (0.0, 1.0, 1.0, 0.0)
        );
        // Fast out: half the time covers almost all of the way.
        assert!(ease(0.5) > 0.9);
    }

    #[test]
    fn safe_area_is_five_percent_of_a_tv() {
        assert_eq!(SAFE_X / GRID_COLS, 0.05);
        assert_eq!(SAFE_Y / GRID_ROWS, 0.05);
    }

    #[test]
    fn type_scale_is_readable_everywhere() {
        let scale = [CAPTION, BODY, HEADING, TITLE, DISPLAY];
        for pair in scale.windows(2) {
            assert!(pair[0].size < pair[1].size);
        }
        // The smallest text on the real screens, in physical px: at least 16 on the Deck's
        // panel and 24 on a 1080p TV (the usual floor for a screen across the room).
        let physical = |w: f32, h: f32, scale: f32| {
            rem_for_window(size(px(w), px(h)), scale) * scale * CAPTION.size
        };
        assert!(physical(614.4, 384.0, 200.0 / 96.0) >= 15.99);
        assert!(physical(960.0, 540.0, 2.0) >= 23.99);
        assert!(physical(1920.0, 1080.0, 1.0) >= 23.99);
        // Valve's floor for the Deck is capital letters 9 px tall; ours, from the font itself.
        for face in FONTS {
            let face = ttf_parser::Face::parse(face, 0).unwrap();
            let cap = f32::from(face.capital_height().unwrap()) / f32::from(face.units_per_em());
            assert!(cap * physical(614.4, 384.0, 200.0 / 96.0) >= 9.0, "{cap}");
        }
        for t in scale.into_iter().chain([LABEL, GLYPH]) {
            assert!(t.size >= CAPTION.size, "{t:?}");
            assert!((1.0..=1.5).contains(&t.line), "{t:?}");
            // Sizes sit on the quarter-rem grid.
            assert_eq!((t.size * 4.0).fract(), 0.0, "{t:?}");
        }
        assert_eq!(space(4), gpui::rems(1.0));
    }

    fn luminance(rgb: u32) -> f32 {
        let channel = |shift: u32| {
            let c = ((rgb >> shift) & 0xff) as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    /// WCAG 2 contrast ratio.
    fn contrast(a: u32, b: u32) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn colours_have_tested_contrast() {
        assert!((contrast(0xffffff, 0x000000) - 21.0).abs() < 0.01);
        let fills = [BG, SURFACE, RAISE, FOCUS, PRIMARY];
        for fill in fills {
            // Main text: AAA. Secondary text and status colours: AA.
            assert!(contrast(INK, fill) >= 7.0, "ink on {fill:06x}");
            assert!(contrast(MUTED, fill) >= 4.5, "muted on {fill:06x}");
            assert!(contrast(WARM, fill) >= 4.5, "warm on {fill:06x}");
            assert!(contrast(LIVE, fill) >= 4.5, "live on {fill:06x}");
            // The focus border against whatever it sits on or encloses: at least 3:1.
            assert!(contrast(BRAND_HI, fill) >= 3.0, "focus on {fill:06x}");
        }
        // The focused fill is told apart from the resting one by more than its border.
        assert!(contrast(FOCUS, RAISE) > 1.05);
        // A control at rest is seen against the page and inside a message, and its outline
        // is plainly not the focus ring; a focused item that takes no A (a neutral ring) is
        // neither of the two.
        assert!(contrast(CONTROL_LINE, BG) >= 3.0);
        assert!(contrast(CONTROL_LINE, SURFACE) >= 3.0);
        assert!(contrast(BRAND_HI, CONTROL_LINE) >= 1.8);
        assert!(contrast(FOCUS_INERT, BG) >= 3.0);
        assert!(contrast(FOCUS_INERT, CONTROL_LINE) >= 2.0);
        assert!(contrast(FOCUS, PRIMARY) > 1.05 && contrast(PRIMARY, RAISE) > 1.05);
        // Well above the separators' hairline.
        assert!(contrast(CONTROL_LINE, BG) > 1.5 * contrast(LINE, BG));
        // The error mark reads where it stands (the page, a panel, a resting item) and is
        // not the focus colour: further from it than the two brand reds are from each other.
        for fill in [BG, SURFACE, RAISE] {
            assert!(contrast(ERROR, fill) >= 4.5, "error on {fill:06x}");
        }
        assert!(
            delta_e(ERROR, BRAND_HI) >= 25.0,
            "{}",
            delta_e(ERROR, BRAND_HI)
        );
        assert!(delta_e(ERROR, BRAND_HI) > delta_e(BRAND, BRAND_HI));
        assert!(delta_e(ERROR, WARM) >= 25.0);
        // Brand red carries no small text: white on it is below AA (large bold text only).
        assert!(contrast(INK, BRAND) < 4.5 && contrast(INK, BRAND) >= 3.0);
        // One red per meaning: the focus coral, the error vermilion and the progress fill are
        // three tokens, plainly apart (the fill is not red at all).
        assert!(
            delta_e(ERROR, BRAND_HI) >= 35.0,
            "{}",
            delta_e(ERROR, BRAND_HI)
        );
        for red in [BRAND_HI, ERROR, BRAND] {
            assert!(delta_e(PROGRESS, red) >= 50.0, "progress vs {red:06x}");
        }
        // The bar is the same focused or not, its fill reads on its track, and its track
        // (the part still to come) at 3:1 on every fill a bar stands on.
        let (track, fill) = crate::ui::widgets::progress_colours();
        assert_eq!((track, fill), (PROGRESS_TRACK, PROGRESS));
        assert!(
            contrast(fill, track) >= 3.0,
            "fill on track: {}",
            contrast(fill, track)
        );
        for card in [BG, SURFACE, RAISE, PRIMARY, FOCUS] {
            assert!(
                contrast(track, card) >= 3.0,
                "track on {card:06x}: {}",
                contrast(track, card)
            );
        }
        assert!(contrast(BRAND_HI, FOCUS) >= 3.0);
        assert!(contrast(BRAND, RAISE) >= 3.0);
        assert!(contrast(LINE, FOCUS) < 1.2);
        // The resting outline of tiles, buttons and rows is seen against the page.
        assert!(contrast(LINE, BG) >= 1.4);
        // The hint glyphs.
        assert!(contrast(BG, INK) >= 7.0);
        for (name, a, b) in [
            ("ink/bg", INK, BG),
            ("ink/surface", INK, SURFACE),
            ("ink/raise", INK, RAISE),
            ("ink/focus", INK, FOCUS),
            ("muted/bg", MUTED, BG),
            ("muted/surface", MUTED, SURFACE),
            ("muted/raise", MUTED, RAISE),
            ("muted/focus", MUTED, FOCUS),
            ("brand-hi/bg", BRAND_HI, BG),
            ("brand-hi/raise", BRAND_HI, RAISE),
            ("brand-hi/focus", BRAND_HI, FOCUS),
            ("progress/track", PROGRESS, PROGRESS_TRACK),
            ("track/focus", PROGRESS_TRACK, FOCUS),
            ("track/primary", PROGRESS_TRACK, PRIMARY),
            ("warm/bg", WARM, BG),
            ("live/bg", LIVE, BG),
            ("live/raise", LIVE, RAISE),
            ("ink/brand", INK, BRAND),
            ("line/bg", LINE, BG),
            ("line/raise", LINE, RAISE),
            ("brand-hi/bg", BRAND_HI, BG),
            ("brand/raise", BRAND, RAISE),
            ("bg/focus", BG, FOCUS),
        ] {
            println!("{name}: {:.2}", contrast(a, b));
        }
    }

    /// The fills a text stands on: the page, a panel, a resting item, the primary action at rest, a focused item.
    const TEXT_FILLS: [(&str, u32); 5] = [
        ("BG", BG),
        ("SURFACE", SURFACE),
        ("RAISE", RAISE),
        ("PRIMARY", PRIMARY),
        ("FOCUS", FOCUS),
    ];
    const STATUS_TEXT: [(&str, u32); 3] = [
        ("TEXT_OK", TEXT_OK),
        ("TEXT_WARN", TEXT_WARN),
        ("TEXT_DANGER", TEXT_DANGER),
    ];
    const META_TEXT: [(&str, u32); 7] = [
        ("META_COUNT", META_COUNT),
        ("LOADER_FABRIC", LOADER_FABRIC),
        ("LOADER_QUILT", LOADER_QUILT),
        ("LOADER_NEOFORGE", LOADER_NEOFORGE),
        ("LOADER_FORGE", LOADER_FORGE),
        ("LOADER_LEGACY_FABRIC", LOADER_LEGACY_FABRIC),
        ("LOADER_BABRIC", LOADER_BABRIC),
    ];

    /// Status and meta text read at AA (4.5:1, normal-size text) on every fill, the focused row's included; the
    /// status colours are plainly apart from each other, from the focus coral and from the error mark's own
    /// meaning; a meta colour is never one of them (ΔE 20 or more from each), so a status still stands out on
    /// its line. Prints the table the notes carry (`--nocapture`).
    #[test]
    fn status_and_meta_text_reads_everywhere() {
        print!("{:<22}", "");
        for (f, _) in TEXT_FILLS {
            print!("{f:>9}");
        }
        println!();
        for (name, c) in STATUS_TEXT.into_iter().chain(META_TEXT) {
            print!("{name:<22}");
            for (fill_name, fill) in TEXT_FILLS {
                let r = contrast(c, fill);
                print!("{r:>9.2}");
                assert!(r >= 4.5, "{name} on {fill_name}: {r:.2}");
            }
            println!();
        }
        for (i, (a, ca)) in STATUS_TEXT.iter().enumerate() {
            for (b, cb) in &STATUS_TEXT[i + 1..] {
                let d = delta_e(*ca, *cb);
                assert!(d >= 30.0, "{a} vs {b}: ΔE {d}");
            }
            // A status word on a focused row is not the ring around it.
            let d = delta_e(*ca, BRAND_HI);
            assert!(d >= 30.0, "{a} vs the focus coral: ΔE {d}");
        }
        // The danger text is the error mark's family (vermilion), lighter.
        assert!(delta_e(TEXT_DANGER, ERROR) < 20.0);
        for (m, cm) in META_TEXT {
            for (s, cs) in STATUS_TEXT.into_iter().chain([("BRAND_HI", BRAND_HI)]) {
                let d = delta_e(cm, cs);
                assert!(d >= 20.0, "{m} vs {s}: ΔE {d}");
            }
            // Quieter than a status: less chroma than every status colour.
            for (s, cs) in STATUS_TEXT {
                assert!(chroma(cm) < chroma(cs), "{m} louder than {s}");
            }
        }
        assert_eq!(Tone::Plain.colour(INK), INK);
        assert_eq!(Tone::Ok.colour(INK), TEXT_OK);
        assert_eq!(Tone::Warn.colour(INK), TEXT_WARN);
        assert_eq!(Tone::Danger.colour(INK), TEXT_DANGER);
        assert_eq!(Tone::Meta(META_COUNT).colour(INK), META_COUNT);
    }

    /// CIE Lab chroma (√(a² + b²)): how colourful a colour is.
    fn chroma(c: u32) -> f32 {
        let [_, a, b] = lab(c);
        (a * a + b * b).sqrt()
    }

    /// The icon colours: the white mark reads on each (3:1 asked, 4.5:1 held), none is the brand
    /// red or the focus coral (further from both than `ERROR`'s first try, ΔE 27, which still read as the same red),
    /// they are told apart from each other, and their ids and names are each one of a kind.
    #[test]
    fn icon_colours_carry_the_white_mark_and_stay_apart() {
        for c in ICON_COLOURS {
            let white = contrast(0xffffff, c.rgb);
            assert!(white >= 3.0, "{}: {white}", c.id);
            assert!(white >= 4.5, "{}: {white}", c.id);
            for red in [BRAND, BRAND_HI] {
                let d = delta_e(c.rgb, red);
                assert!(d >= 30.0, "{} vs {red:06x}: ΔE {d}", c.id);
            }
            assert_eq!(icon_colour(c.id), Some(&c));
        }
        for (i, a) in ICON_COLOURS.iter().enumerate() {
            for b in &ICON_COLOURS[i + 1..] {
                let d = delta_e(a.rgb, b.rgb);
                assert!(d >= 30.0, "{} vs {}: ΔE {d}", a.id, b.id);
                assert_ne!(a.id, b.id);
                assert_ne!(a.name, b.name);
            }
        }
        assert_eq!(icon_colour("grass"), None);
    }

    /// CIE Lab (D65) of a colour.
    fn lab(rgb: u32) -> [f32; 3] {
        let channel = |shift: u32| {
            let c = ((rgb >> shift) & 0xff) as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (channel(16), channel(8), channel(0));
        let f = |t: f32| {
            if t > 0.008856 {
                t.cbrt()
            } else {
                7.787 * t + 16.0 / 116.0
            }
        };
        let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
        let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
        let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
        [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
    }

    /// CIE76 ΔE between two colours (D65), as the rig's focus-ring check measures it.
    fn delta_e(a: u32, b: u32) -> f32 {
        let (a, b) = (lab(a), lab(b));
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    /// A colour drawn at `opacity` over `under`.
    fn blend(over: u32, under: u32, opacity: f32) -> u32 {
        let channel = |shift: u32| {
            let (o, u) = ((over >> shift) & 0xff, (under >> shift) & 0xff);
            (o as f32 * opacity + u as f32 * (1.0 - opacity)).round() as u32
        };
        (channel(16) << 16) | (channel(8) << 8) | channel(0)
    }

    /// A notice is told from a control by its outline: at most half as thick (and, in
    /// `widgets`, never in the focus colour).
    #[test]
    fn a_notice_outline_is_thinner_than_a_control() {
        assert!(thin().0 * 2.0 <= focus_border().0);
        // The focus ring is plainly thicker than a resting control's outline (both drawn in
        // the reserved border; the ring adds half of it again inside).
        assert!(focus_ring().0 >= 1.5 * focus_border().0);
    }

    /// A setting that cannot be changed here is dimmed, not hidden. On a row at rest and on
    /// the focused row: its name and its explanation are each plainly under what an
    /// available row shows, the explanation still reads at 4.5:1 (it says why), and the name
    /// is never the fainter of the two.
    #[test]
    fn unavailable_rows_are_dimmed_and_readable() {
        assert_eq!(blend(0xffffff, 0x000000, 0.5), 0x808080);
        for fill in [RAISE, FOCUS] {
            let (name, help) = (contrast(MUTED, fill), contrast(DIMMED, fill));
            assert!(help >= 4.5, "the explanation on {fill:06x}: {help}");
            assert!(
                name > help,
                "the name ({name}) under its explanation ({help})"
            );
            // Dimmed: each a clear step under the same line of a row that can be changed.
            assert!(name < contrast(INK, fill) / 1.5, "{name}: no longer dimmed");
            assert!(
                help < contrast(MUTED, fill) / 1.2,
                "{help}: no longer dimmed"
            );
            // An arrow that leads nowhere, and an unavailable switch, keep 3:1.
            assert!(contrast(blend(INK, fill, DISABLED_OPACITY), fill) >= 3.0);
        }
    }

    #[test]
    fn fonts_cover_polish_and_have_three_weights() {
        let weights: Vec<u16> = FONTS
            .iter()
            .map(|b| ttf_parser::Face::parse(b, 0).unwrap().weight().to_number())
            .collect();
        assert_eq!(weights, [400, 600, 700]);
        for b in FONTS {
            let f = ttf_parser::Face::parse(b, 0).unwrap();
            for c in "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ".chars() {
                assert!(f.glyph_index(c).is_some(), "{c}");
            }
        }
    }

    /// GPUI (fontdb) groups faces by the typographic family (name ID 16), falling back to the
    /// family (ID 1). The static SemiBold carries "… SemiBold" in ID 1, so check what fontdb sees.
    #[test]
    fn every_face_is_in_the_family_gpui_asks_for() {
        for b in FONTS {
            let f = ttf_parser::Face::parse(b, 0).unwrap();
            let name = |id| {
                f.names()
                    .into_iter()
                    .find(|n| n.name_id == id && n.is_unicode())
                    .and_then(|n| n.to_string())
            };
            let family = name(ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
                .or_else(|| name(ttf_parser::name_id::FAMILY));
            assert_eq!(family.as_deref(), Some(FONT_FAMILY));
        }
    }

    #[test]
    fn font_status_needs_both_load_and_family() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ok = || -> anyhow::Result<()> { Ok(()) };
        let failed = || -> anyhow::Result<()> { Err(anyhow::anyhow!("bad font")) };

        let yes = FontStatus::from_parts(&ok(), &names(&["DejaVu Sans", FONT_FAMILY]));
        assert!(yes.loaded);
        assert_eq!(yes.text(), "Bricolage Grotesque – załadowana: tak");

        let missing = FontStatus::from_parts(&ok(), &names(&["DejaVu Sans"]));
        assert!(!missing.loaded);
        assert_eq!(missing.text(), "Bricolage Grotesque – załadowana: nie");

        assert!(!FontStatus::from_parts(&failed(), &names(&[FONT_FAMILY])).loaded);
        // A family that only starts with ours (a system "Bricolage Grotesque 96pt") is not ours.
        assert!(!FontStatus::from_parts(&ok(), &names(&["Bricolage Grotesque 96pt"])).loaded);
    }
}
