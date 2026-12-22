//! The brand marks: the Playergency logo and the author's BWitek.dev mark, from the SVG files
//! in `assets/brand/` (see its README for where they come from).
//!
//! GPUI's `svg` element paints a one-colour mask at the element's exact size. A mark with two
//! colours is two such layers on top of each other, each cut from the unedited file.
//!
//! The castle picture is pixel art. GPUI samples images with a linear filter, which smears
//! pixel art at any size but its own, so the picture is enlarged here, by a whole number and
//! without smoothing, to exactly the device pixels it will cover ([`castle`]).

use std::sync::{Arc, LazyLock, Mutex};

use gpui::{Div, ParentElement as _, Rems, RenderImage, Styled as _, Svg, div, rgb, svg};
use image::{Frame, RgbaImage, imageops};

use crate::theme;

const LOGO_MARK: &str = include_str!("../../assets/brand/logo-mark.svg");
const LOGO_TEXT: &str = include_str!("../../assets/brand/logo-text.svg");
const BWITEK_MARK: &str = include_str!("../../assets/brand/bwitek-mark.svg");
/// The pad icon: the pad drawing simplified to one colour (written by `mod/build.sh art`).
const PAD_ICON: &str = include_str!("../../assets/brand/pad-icon.svg");
/// The three support icons (pad, split screen, LAN – on the Library's switches and beside every
/// version that has each): drawn for the launcher on one 20-unit grid with 2-unit strokes and square corners, so at
/// 20 px (1.25 rem on the Deck) every edge is a whole pixel.
const PAD_SUPPORT_ICON: &str = include_str!("../../assets/brand/pad-support-icon.svg");
const SPLIT_ICON: &str = include_str!("../../assets/brand/split-icon.svg");
const LAN_ICON: &str = include_str!("../../assets/brand/lan-icon.svg");
const VR_ICON: &str = include_str!("../../assets/brand/vr-icon.svg");
const STATUS_ICON: &str = include_str!("../../assets/brand/status-icon.svg");

/// The night scene of playergency.com's home page (see `assets/brand/README.md`).
const HERO_WIDE: &[u8] = include_bytes!("../../assets/brand/hero-wide.png");

/// The part of the scene Home shows, in the picture's own pixels: its right end, with the
/// castle and the night sky beside it.
pub const CASTLE_SIZE: (u32, u32) = (640, 256);
/// The largest whole-number enlargement (a 7680-pixel-wide texture).
pub const CASTLE_MAX_SCALE: u32 = 12;
/// How much of the frame's body the castle may be taller than, cut from its top (plain sky),
/// before the next smaller size is used.
const CASTLE_OVERHANG: f32 = 0.12;
/// The height of the frame's body on the 45-row grid, in rem (`ui::chrome`).
const BODY_ROWS: f32 = 32.75;

static CASTLE: LazyLock<Option<RgbaImage>> = LazyLock::new(|| {
    let scene = image::load_from_memory_with_format(HERO_WIDE, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let (w, h) = CASTLE_SIZE;
    let left = scene.width().checked_sub(w)?;
    (scene.height() == h).then(|| imageops::crop_imm(&scene, left, 0, w, h).to_image())
});

/// By how much the castle is enlarged when one rem is `rem_device_px` device pixels: the
/// largest whole number at which it is as tall as the frame's body, give or take a strip of
/// sky (12 %, so that the smallest desktop window, one rem of 14 pixels, still gets 2). 2 on
/// the Deck's panel, 3 at 1080p, 6 at 4K.
pub fn castle_scale(rem_device_px: f32) -> u32 {
    let room = rem_device_px * BODY_ROWS * (1.0 + CASTLE_OVERHANG);
    if !room.is_finite() {
        return 1;
    }
    ((room / CASTLE_SIZE.1 as f32) as u32).clamp(1, CASTLE_MAX_SCALE)
}

/// How many sizes of the castle are kept: every screen of one launcher wants the same one. The layout tests open
/// hundreds of windows at two sizes in turn; there every size is kept, or most of their time goes into enlarging.
const CASTLES_KEPT: usize = if cfg!(test) {
    CASTLE_MAX_SCALE as usize
} else {
    1
};

/// The castle as it was last asked for, the newest last.
static CASTLES_MADE: Mutex<Vec<(u32, Arc<RenderImage>)>> = Mutex::new(Vec::new());

/// The castle enlarged `scale` times, every pixel of the picture a `scale`×`scale` square: to
/// be drawn at exactly its own size in device pixels. `None` when the picture cannot be read
/// (the tests make sure it can).
pub fn castle(scale: u32) -> Option<Arc<RenderImage>> {
    let scale = scale.clamp(1, CASTLE_MAX_SCALE);
    let mut made = CASTLES_MADE.lock().ok()?;
    if let Some((_, image)) = made.iter().find(|(was, _)| *was == scale) {
        return Some(image.clone());
    }
    let image = Arc::new(enlarged(CASTLE.as_ref()?, scale)?);
    if made.len() >= CASTLES_KEPT {
        made.remove(0);
    }
    made.push((scale, image.clone()));
    Some(image)
}

/// The Steam library's portrait cover (`steam_art::ARTWORK.portrait`, 600×900), for the Steam
/// screen's preview of what is added; `None` when it cannot be read (the tests make sure it
/// can). GPUI scales it to the size it is drawn at.
pub fn steam_cover() -> Option<Arc<RenderImage>> {
    static COVER: LazyLock<Option<Arc<RenderImage>>> = LazyLock::new(|| {
        let cover = image::load_from_memory_with_format(
            crate::steam_art::ARTWORK.portrait,
            image::ImageFormat::Png,
        )
        .ok()?
        .to_rgba8();
        enlarged(&cover, 1).map(Arc::new)
    });
    COVER.clone()
}

/// Real in-game shots of the ready packs' cards, by pack id (`assets/packs/<id>.png`, 640×360,
/// optional; packs v2: the generated pictures went). Empty until the shots are made:
/// a card without one is the text card. Add a line `("<id>", include_bytes!(…))` per shot.
pub const PACK_SHOTS: [(&str, &[u8]); 0] = [];

/// The picture of pack `id`'s tile, decoded once; `None` for a pack without one.
pub fn pack_picture(id: &str) -> Option<Arc<RenderImage>> {
    type Made = Vec<(&'static str, Option<Arc<RenderImage>>)>;
    static MADE: LazyLock<Made> = LazyLock::new(|| {
        PACK_SHOTS
            .iter()
            .map(|(id, bytes)| {
                let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                    .ok()
                    .map(|i| i.to_rgba8())
                    .and_then(|i| enlarged(&i, 1))
                    .map(Arc::new);
                (*id, image)
            })
            .collect()
    });
    MADE.iter()
        .find(|(p, _)| *p == id)
        .and_then(|(_, i)| i.clone())
}

/// A picture an icon wears (uploaded or the Modrinth modpack's) and the image made from it.
type OwnLogo = (Arc<Vec<u8>>, Arc<RenderImage>);

/// The image of a game's picture icon (the player's upload or its Modrinth modpack's), made once per picture (kept
/// while the picture is the same shared pixels). A colour icon is drawn live instead ([`icon_tile`]).
pub fn picture_icon(px: &crate::library::IconPixels) -> Option<Arc<RenderImage>> {
    thread_local! {
        static OWN: std::cell::RefCell<Vec<OwnLogo>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    OWN.with(|own| {
        let mut own = own.borrow_mut();
        if let Some((_, img)) = own.iter().find(|(p, _)| Arc::ptr_eq(p, &px.0)) {
            return Some(img.clone());
        }
        let side = crate::library::ICON_SIDE;
        let rgba = RgbaImage::from_raw(side, side, px.0.as_ref().clone())?;
        let img = Arc::new(enlarged(&rgba, 1)?);
        // A handful of games: the oldest pictures go first.
        if own.len() >= 32 {
            own.remove(0);
        }
        own.push((px.0.clone(), img.clone()));
        Some(img)
    })
}

/// How much of a colour icon's side the mark's square takes (the mark's own margin inside its square keeps the links
/// clear of the tile's rounded corners).
pub const ICON_MARK_SHARE: f32 = 0.8;

/// A colour icon: a tile `size` square filled with `colour`, its corners rounded as
/// every icon's are, and the Playergency mark's four links drawn white on it. Only the mark's red paths are the mask:
/// its white outline is not drawn, so the tile's colour shows through the links' inner details. Drawn live, sharp
/// at every size.
pub fn icon_tile(colour: u32, size: Rems) -> Div {
    let mark = Rems(size.0 * ICON_MARK_SHARE);
    div()
        .flex_none()
        .size(size)
        .rounded(theme::radius())
        .bg(rgb(colour))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .relative()
                .flex_none()
                .size(mark)
                .child(layer(&LOGO_MARK_RED, LOGO_WHITE)),
        )
}

/// `small` with every pixel repeated `by` times each way, in the BGRA order GPUI wants.
pub(crate) fn enlarged(small: &RgbaImage, by: u32) -> Option<RenderImage> {
    let (by_px, width) = (by as usize, small.width() as usize);
    let mut bytes = Vec::with_capacity(small.as_raw().len() * by_px * by_px);
    let mut wide = Vec::with_capacity(width * by_px * 4);
    for row in small.as_raw().chunks_exact(width * 4) {
        wide.clear();
        for pixel in row.as_chunks::<4>().0 {
            let [r, g, b, a] = *pixel;
            for _ in 0..by {
                wide.extend_from_slice(&[b, g, r, a]);
            }
        }
        for _ in 0..by {
            bytes.extend_from_slice(&wide);
        }
    }
    let large = RgbaImage::from_raw(small.width() * by, small.height() * by, bytes)?;
    Some(RenderImage::new(smallvec::smallvec![Frame::new(large)]))
}

/// The second word of the product's name, set beside the lettering (the logo is the
/// community's; the product is "Playergency Launcher"). The same in every language.
pub const PRODUCT_WORD: &str = "LAUNCHER";

/// The white of the Playergency logo's outline and lettering.
pub const LOGO_WHITE: u32 = 0xffffff;
/// The BWitek.dev mark's square and letter.
pub const BWITEK_ORANGE: u32 = 0xc2410c;
pub const BWITEK_CREAM: u32 = 0xf2efe8;

/// Width over height of the lettering (its viewBox).
const LOGO_TEXT_ASPECT: f32 = 912.0 / 81.0;

static LOGO_MARK_RED: LazyLock<String> =
    LazyLock::new(|| paths_filled(LOGO_MARK, &fill_attr(theme::BRAND)));
static LOGO_MARK_WHITE: LazyLock<String> =
    LazyLock::new(|| paths_filled(LOGO_MARK, &fill_attr(LOGO_WHITE)));
static BWITEK_SQUARE: LazyLock<String> = LazyLock::new(|| without_nested_svg(BWITEK_MARK));
static BWITEK_LETTER: LazyLock<String> = LazyLock::new(|| without_element(BWITEK_MARK, "<rect"));

/// `fill="#EF4444"`, as the logo files write it.
fn fill_attr(colour: u32) -> String {
    format!("fill=\"#{colour:06X}\"")
}

/// The SVG with only the `<path …/>` elements that carry `fill_attr`.
fn paths_filled(source: &str, fill_attr: &str) -> String {
    let open_end = source.find('>').map_or(0, |i| i + 1);
    let (open, rest) = source.split_at(open_end);
    let mut out = open.to_string();
    for piece in rest.split_inclusive("/>") {
        if let Some(path) = piece.find("<path").and_then(|at| piece.get(at..))
            && path.contains(fill_attr)
        {
            out.push_str(path);
        }
    }
    out.push_str("</svg>");
    out
}

/// The SVG without its first self-closing `tag` element (for example `<rect`).
fn without_element(source: &str, tag: &str) -> String {
    let Some(start) = source.find(tag) else {
        return source.to_string();
    };
    let (before, from) = source.split_at(start);
    match from.split_once("/>") {
        Some((_, after)) => format!("{before}{after}"),
        None => source.to_string(),
    }
}

/// The SVG without the `<svg>` nested in it.
fn without_nested_svg(source: &str) -> String {
    let nested = source
        .char_indices()
        .skip(1)
        .find(|(at, _)| source.get(*at..).is_some_and(|s| s.starts_with("<svg")))
        .map(|(at, _)| at);
    let Some(start) = nested else {
        return source.to_string();
    };
    let (before, from) = source.split_at(start);
    match from.split_once("</svg>") {
        Some((_, after)) => format!("{before}{after}"),
        None => source.to_string(),
    }
}

fn layer(data: &str, colour: u32) -> Svg {
    svg()
        .data(data.as_bytes())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .text_color(rgb(colour))
}

/// The pad icon (our gamepad mod's rows: „Gra na padzie”, Sterowanie padem), `size` square, in `colour`.
pub fn pad_icon(size: Rems, colour: u32) -> Svg {
    svg()
        .data(PAD_ICON.as_bytes())
        .flex_none()
        .size(size)
        .text_color(rgb(colour))
}

/// One of the three support icons, `size` square, in `colour`.
fn support_icon(data: &'static str, size: Rems, colour: u32) -> Svg {
    svg()
        .data(data.as_bytes())
        .flex_none()
        .size(size)
        .text_color(rgb(colour))
}

/// The pad support icon (the Library's „Wsparcie pada”, the versions with our pad).
pub fn pad_support_icon(size: Rems, colour: u32) -> Svg {
    support_icon(PAD_SUPPORT_ICON, size, colour)
}

/// The split screen icon (the Library's „Podzielony ekran”, the versions that play split).
pub fn split_icon(size: Rems, colour: u32) -> Svg {
    support_icon(SPLIT_ICON, size, colour)
}

/// The LAN icon (the Library's „Gra w sieci LAN”, the versions that play on the LAN).
pub fn lan_icon(size: Rems, colour: u32) -> Svg {
    support_icon(LAN_ICON, size, colour)
}

/// The VR icon (Ustawienia's „Wsparcie VR”, the Library's VR section).
pub fn vr_icon(size: Rems, colour: u32) -> Svg {
    support_icon(VR_ICON, size, colour)
}

/// The status icon (Ustawienia's „Status na Discordzie”: a speech bubble, not Discord's mark).
pub fn status_icon(size: Rems, colour: u32) -> Svg {
    support_icon(STATUS_ICON, size, colour)
}

/// The Playergency logo mark (the four red links in a white outline; violet in the test build), `size` square.
pub fn logo_mark(size: Rems) -> Div {
    div()
        .relative()
        .flex_none()
        .size(size)
        .child(layer(&LOGO_MARK_RED, theme::LOGO_MARK))
        .child(layer(&LOGO_MARK_WHITE, LOGO_WHITE))
}

/// The "PLAYERGENCY" lettering, `height` tall.
pub fn logo_text(height: Rems) -> Div {
    div()
        .relative()
        .flex_none()
        .h(height)
        .w(Rems(height.0 * LOGO_TEXT_ASPECT))
        .child(layer(LOGO_TEXT, LOGO_WHITE))
}

/// The author's BWitek.dev mark, `size` square.
pub fn bwitek_mark(size: Rems) -> Div {
    div()
        .relative()
        .flex_none()
        .size(size)
        .child(layer(&BWITEK_SQUARE, BWITEK_ORANGE))
        .child(layer(&BWITEK_LETTER, BWITEK_CREAM))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn logo_mark_splits_into_its_two_colours() {
        assert_eq!(LOGO_MARK.matches("<path").count(), 5);
        assert_eq!(LOGO_MARK_RED.matches("<path").count(), 4);
        assert_eq!(LOGO_MARK_WHITE.matches("<path").count(), 1);
        for layer in [&*LOGO_MARK_RED, &*LOGO_MARK_WHITE] {
            assert!(layer.starts_with(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"774 718 452 452\">"
            ));
            assert!(layer.ends_with("</svg>"));
        }
        // Every path of the file is in exactly one layer.
        assert_eq!(
            LOGO_MARK_RED.len() + LOGO_MARK_WHITE.len(),
            LOGO_MARK.trim_end().len()
                + "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"774 718 452 452\"></svg>"
                    .len()
        );
    }

    /// Every shot there is decodes, is a ready pack's and is small enough for the repository; a
    /// pack without one has none (its card is the text card).
    #[test]
    fn every_pack_shot_decodes_and_belongs_to_a_ready_pack() {
        let packs = crate::library::packs::ready().unwrap();
        #[allow(clippy::unnecessary_operation)]
        for (id, bytes) in PACK_SHOTS {
            assert!(bytes.len() < 400_000, "{id}: {} bytes", bytes.len());
            assert!(pack_picture(id).is_some(), "{id}");
            assert!(packs.iter().any(|p| p.id == id), "{id}");
        }
        assert!(pack_picture("none").is_none());
    }

    #[test]
    fn logo_text_is_one_colour_with_the_aspect_we_lay_out() {
        assert!(LOGO_TEXT.contains("viewBox=\"544 1201 912 81\""));
        assert_eq!(
            LOGO_TEXT.matches("fill=").count(),
            LOGO_TEXT.matches(&fill_attr(LOGO_WHITE)).count()
        );
    }

    #[test]
    fn bwitek_mark_splits_into_square_and_letter() {
        assert!(BWITEK_MARK.contains("fill=\"#c2410c\""));
        assert!(BWITEK_MARK.contains("fill=\"#f2efe8\""));
        assert!(BWITEK_SQUARE.contains("<rect") && !BWITEK_SQUARE.contains("<path"));
        assert!(BWITEK_LETTER.contains("<path") && !BWITEK_LETTER.contains("<rect"));
        for layer in [&*BWITEK_SQUARE, &*BWITEK_LETTER] {
            assert!(
                layer
                    .starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"")
            );
            assert_eq!(
                layer.matches("<svg").count(),
                layer.matches("</svg>").count()
            );
        }
        // A file without the expected parts comes back whole instead of panicking.
        assert_eq!(without_element("<svg></svg>", "<rect"), "<svg></svg>");
        assert_eq!(without_nested_svg("<svg></svg>"), "<svg></svg>");
    }

    #[test]
    fn castle_is_enlarged_by_whole_numbers_only() {
        // Device pixels per rem on the screens we know: the Deck's panel, the Deck's size in
        // a window at scale 2, 1080p, 1440p, 4K, the smallest window, an 8K wall.
        for (rem, scale) in [
            (16.0, 2),
            (15.36, 2),
            (24.0, 3),
            (32.0, 4),
            (48.0, 6),
            (14.0, 2),
            (72.0, 10),
            (0.0, 1),
            (f32::NAN, 1),
            (1.0e9, CASTLE_MAX_SCALE),
        ] {
            assert_eq!(castle_scale(rem), scale, "rem {rem}");
        }
        // Never taller than the body by more than the strip of sky.
        for tenth in 140..=720 {
            let rem = tenth as f32 / 10.0;
            let tall = (castle_scale(rem) * CASTLE_SIZE.1) as f32 / rem;
            assert!(
                tall <= BODY_ROWS * (1.0 + CASTLE_OVERHANG) + 0.01,
                "rem {rem}: {tall}"
            );
        }

        let once = castle(1).unwrap();
        let (w, h) = CASTLE_SIZE;
        assert_eq!(
            (once.size(0).width.0, once.size(0).height.0),
            (w as i32, h as i32)
        );
        let thrice = castle(3).unwrap();
        assert_eq!(thrice.size(0).width.0, 3 * w as i32);
        // Every pixel of the picture is a 3×3 square of one colour, and it is not one flat
        // colour altogether (the castle is in it, in BGRA: the banners' red is high in byte 2).
        let (small, large) = (once.as_bytes(0).unwrap(), thrice.as_bytes(0).unwrap());
        let at = |bytes: &[u8], width: u32, x: u32, y: u32| {
            let i = ((y * width + x) * 4) as usize;
            [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
        };
        let mut reds = 0;
        for y in 0..h {
            for x in 0..w {
                let pixel = at(small, w, x, y);
                assert_eq!(pixel[3], 255, "the picture is opaque");
                reds += u32::from(pixel[2] > 180 && pixel[0] < 90 && pixel[1] < 90);
                for (dx, dy) in [(0, 0), (2, 0), (0, 2), (2, 2), (1, 1)] {
                    assert_eq!(at(large, 3 * w, 3 * x + dx, 3 * y + dy), pixel);
                }
            }
        }
        assert!(reds > 200, "{reds} red pixels: where are the banners?");
        // A scale outside the range is brought into it instead of making a huge picture.
        assert_eq!(castle(0).unwrap().size(0).width.0, w as i32);
    }

    /// A layer GPUI cannot parse paints nothing and says nothing: render each one.
    #[gpui::test]
    fn every_layer_renders(cx: &mut TestAppContext) {
        let covered = |svg: &str| {
            let image = cx
                .update(|cx| cx.svg_renderer().render_single_frame(svg.as_bytes(), 1.0))
                .unwrap();
            let bytes = image.as_bytes(0).unwrap();
            let opaque = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 127)
                .count();
            opaque as f32 / (bytes.len() / 4) as f32
        };
        let red = covered(&LOGO_MARK_RED);
        let white = covered(&LOGO_MARK_WHITE);
        assert!(red > 0.15 && red < 0.6, "{red}");
        assert!(white > 0.01 && white < 0.2, "{white}");
        assert!(covered(LOGO_TEXT) > 0.2);
        let square = covered(&BWITEK_SQUARE);
        let letter = covered(&BWITEK_LETTER);
        assert!(square > 0.95, "{square}");
        assert!(letter > 0.1 && letter < 0.5, "{letter}");
        // The support icons and the pad drawing, at their own size (20 px for the support icons: the size
        // they have in a list on the Deck): each paints a real part of its square, none fills it.
        for (name, icon) in [
            ("pad support", PAD_SUPPORT_ICON),
            ("split", SPLIT_ICON),
            ("lan", LAN_ICON),
            ("pad drawing", PAD_ICON),
        ] {
            let c = covered(icon);
            assert!(c > 0.25 && c < 0.75, "{name}: {c}");
        }
    }
}
