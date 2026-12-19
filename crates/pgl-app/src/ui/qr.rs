//! A QR code drawn from its matrix: dark modules on a white square with the quiet zone the
//! standard asks for, every module a whole number of device pixels so a phone reads it from
//! across the room.
//!
//! What is painted and what the tests decode come from one list ([`runs`]), so the decode test
//! is a test of the picture, not only of the matrix.

use gpui::{
    Bounds, Div, InteractiveElement as _, ParentElement as _, Pixels, Size, Styled as _, canvas,
    div, fill, point, px, rgb, size,
};
use pgl_core::QrMatrix;

use crate::theme;

/// The empty margin around the code, in modules, on every side (the standard's minimum).
pub const QUIET: usize = 4;
/// The smallest module, in logical pixels: below it a phone camera at arm's length gives up.
pub const MIN_MODULE: f32 = 4.0;
/// The square's colour: pure white, whatever the page's colours, for the contrast scanners need.
pub const PAPER: u32 = 0xffffff;
/// The modules' colour: the page's own dark.
pub const INK: u32 = theme::BG;
/// Debug selector of the drawn square.
pub const QR: &str = "qr-code";

/// The modules along one side of the square, quiet zone included.
pub const fn modules(width: usize) -> usize {
    width + 2 * QUIET
}

/// The size of one module, in logical pixels, for a code of `width` modules in a window GPUI
/// reports as `viewport` at `scale_factor`: the largest whole number of device pixels at which
/// the square is at most a third of the window's shorter side, and never under [`MIN_MODULE`]
/// (on a very small window the code is rather too large than unreadable).
pub fn module_px(viewport: Size<Pixels>, scale_factor: f32, width: usize) -> Pixels {
    let shorter = viewport.width.as_f32().min(viewport.height.as_f32());
    module_for_side(px(shorter / 3.0), scale_factor, width)
}

/// The size of one module, in logical pixels, for a code of `width` modules that may take a
/// square of `side` logical pixels at `scale_factor`: the largest whole number of device
/// pixels at which it fits, and never under [`MIN_MODULE`]. A screen that sizes its code in
/// rem passes that many pixels, so the code grows with the screen (a TV across the room
/// gets a code as large on the grid as the Deck in the hand).
pub fn module_for_side(side: Pixels, scale_factor: f32, width: usize) -> Pixels {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let fits = (side.as_f32() * scale / modules(width) as f32).floor();
    let least = (MIN_MODULE * scale).ceil();
    px(fits.max(least) / scale)
}

/// The side of the square for modules of `module` pixels.
pub fn side(width: usize, module: Pixels) -> Pixels {
    module * modules(width) as f32
}

/// `len` dark modules in a row, starting `x` across and `y` down from the square's corner
/// (in modules, the quiet zone included).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub x: usize,
    pub y: usize,
    pub len: usize,
}

/// Everything dark in the square, row by row, neighbours joined. A matrix whose data does not
/// match its width draws nothing.
pub fn runs(m: &QrMatrix) -> Vec<Run> {
    if m.width == 0 || m.dark.len() != m.width * m.width {
        return Vec::new();
    }
    let mut runs = Vec::new();
    for (y, row) in m.dark.chunks(m.width).enumerate() {
        let mut x = 0;
        while x < row.len() {
            if !row[x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < row.len() && row[x] {
                x += 1;
            }
            runs.push(Run {
                x: start + QUIET,
                y: y + QUIET,
                len: x - start,
            });
        }
    }
    runs
}

/// The code as an element: a white square of `side(m.width, module_px)` that keeps its size in
/// any layout. `module_px` comes from [`module_px`], so its edges fall on device pixels.
pub fn qr_element(m: &QrMatrix, module_px: Pixels) -> Div {
    let side = side(m.width, module_px);
    let dark = runs(m);
    div()
        .debug_selector(|| QR.into())
        .flex_none()
        .size(side)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    // Layout may have put the square between two device pixels.
                    let origin = window.pixel_snap_point(bounds.origin);
                    window.paint_quad(fill(Bounds::new(origin, size(side, side)), rgb(PAPER)));
                    for run in &dark {
                        let at = point(
                            origin.x + module_px * run.x as f32,
                            origin.y + module_px * run.y as f32,
                        );
                        let run_size = size(module_px * run.len as f32, module_px);
                        window.paint_quad(fill(Bounds::new(at, run_size), rgb(INK)));
                    }
                },
            )
            .size_full(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::demo::{DEMO_USER_CODE, DEMO_VERIFICATION_URI};
    use pgl_core::qr_matrix;

    /// How bright a colour is to a camera, 0 to 255.
    fn grey(rgb: u32) -> u8 {
        let channel = |shift: u32| ((rgb >> shift) & 0xff) as f32;
        (0.299 * channel(16) + 0.587 * channel(8) + 0.114 * channel(0)).round() as u8
    }

    /// The square as [`qr_element`] paints it, with modules of `module` device pixels: its
    /// side and one grey value per pixel.
    fn painted(m: &QrMatrix, module: usize) -> (usize, Vec<u8>) {
        let side = modules(m.width) * module;
        let mut pixels = vec![grey(PAPER); side * side];
        for run in runs(m) {
            for y in run.y * module..(run.y + 1) * module {
                for x in run.x * module..(run.x + run.len) * module {
                    pixels[y * side + x] = grey(INK);
                }
            }
        }
        (side, pixels)
    }

    /// Every code a decoder finds in a grey picture.
    fn decode(width: usize, height: usize, pixels: &[u8]) -> Vec<String> {
        let mut picture = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
            pixels[y * width + x]
        });
        picture
            .detect_grids()
            .iter()
            .filter_map(|grid| grid.decode().ok().map(|(_, text)| text))
            .collect()
    }

    #[test]
    fn qr_module_size_fits() {
        // The Deck's panel: a 29-module code is 37 modules with its quiet zone.
        let deck = size(px(1280.), px(800.));
        let module = module_px(deck, 1.0, 29);
        assert_eq!(module, px(7.));
        assert!(module >= px(MIN_MODULE));
        assert!(side(29, module) <= px(800. / 3.));
        // 1080p and 4K, as large as a third of the height allows.
        assert_eq!(module_px(size(px(1920.), px(1080.)), 1.0, 29), px(9.));
        assert_eq!(module_px(size(px(3840.), px(2160.)), 1.0, 29), px(19.));
        // The same screen at scale 2 is the same device pixels.
        assert_eq!(module_px(size(px(960.), px(540.)), 2.0, 29), px(4.5));
        // A window too small for a third: the floor wins, in logical pixels.
        assert_eq!(module_px(size(px(614.4), px(384.)), 2.0, 29), px(4.));
        assert_eq!(module_px(size(px(640.), px(360.)), 1.0, 29), px(4.));
        // Always a whole number of device pixels, also at a fractional scale, and never
        // under the floor.
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            for (w, h) in [(640., 360.), (853., 480.), (1280., 800.), (2560., 1440.)] {
                let module = module_px(size(px(w), px(h)), scale, 29).as_f32();
                let device = module * scale;
                assert!((device - device.round()).abs() < 1e-3, "{w}×{h}@{scale}");
                assert!(module >= MIN_MODULE, "{w}×{h}@{scale}: {module}");
            }
        }
        // A scale GPUI could not tell counts as 1.
        assert_eq!(module_px(deck, 0.0, 29), px(7.));
        assert_eq!(module_px(deck, f32::NAN, 29), px(7.));
    }

    #[test]
    fn the_quiet_zone_is_four_modules_on_every_side() {
        let m = qr_matrix(DEMO_VERIFICATION_URI).unwrap();
        let all = runs(&m);
        let dark: usize = all.iter().map(|r| r.len).sum();
        assert_eq!(dark, m.dark.iter().filter(|d| **d).count());
        assert_eq!(all.iter().map(|r| r.x).min(), Some(QUIET));
        assert_eq!(all.iter().map(|r| r.y).min(), Some(QUIET));
        assert_eq!(all.iter().map(|r| r.x + r.len).max(), Some(QUIET + m.width));
        assert_eq!(all.iter().map(|r| r.y + 1).max(), Some(QUIET + m.width));
        assert_eq!(modules(m.width), 37);
        // Joined: no two runs of a row touch.
        for pair in all.windows(2) {
            assert!(pair[0].y != pair[1].y || pair[0].x + pair[0].len < pair[1].x);
        }
        // A matrix that is not a square of its width draws nothing instead of garbage.
        let broken = QrMatrix {
            width: 29,
            dark: vec![true; 28],
        };
        assert_eq!(runs(&broken), []);
    }

    /// What is painted reads back as the sign-in address, and only that: at the smallest
    /// module there is (4 px on a scale-1 screen) and at the sizes of the Deck and a TV.
    #[test]
    fn the_painted_code_decodes_to_the_address_only() {
        let m = qr_matrix(DEMO_VERIFICATION_URI).unwrap();
        for module in [4, 7, 8, 9, 19] {
            let (side, pixels) = painted(&m, module);
            let found = decode(side, side, &pixels);
            assert_eq!(found, [DEMO_VERIFICATION_URI], "modules of {module} px");
            assert!(!found[0].contains(DEMO_USER_CODE));
        }
    }

    /// The colours are a scanner's: dark on light, far apart.
    #[test]
    fn the_code_is_dark_on_white() {
        assert_eq!(grey(PAPER), 255);
        assert!(grey(INK) < 32, "{}", grey(INK));
    }

    /// The code as the real window drew it. Shots are made on the test laptop
    /// (`scripts/home-shots.sh`); `PGL_QR_SHOTS=<folder> cargo test -p pgl-app --lib
    /// shots_decode -- --ignored` reads every `*code*.png` there and expects the address
    /// the example shows, and nothing else, in each.
    #[test]
    #[ignore = "needs shots of the sign-in screen (PGL_QR_SHOTS)"]
    fn shots_decode() {
        let dir = std::env::var("PGL_QR_SHOTS").expect("PGL_QR_SHOTS names the shots folder");
        let mut read = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.contains("code") || !name.ends_with(".png") {
                continue;
            }
            let shot = image::open(&path).unwrap().to_luma8();
            let (w, h) = (shot.width() as usize, shot.height() as usize);
            let found = decode(w, h, shot.as_raw());
            assert_eq!(found, [DEMO_VERIFICATION_URI], "{name}");
            read += 1;
        }
        assert!(read > 0, "no *code*.png in {dir}");
    }
}
