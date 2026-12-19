//! O launcherze: the product's name as its logo, the version line, who made it (the author's
//! name with the BWitek.dev mark, and his site as a QR code beside it), the licences of what
//! the launcher is built from, and the line Mojang asks for.

use std::sync::LazyLock;

use gpui::{
    Div, InteractiveElement as _, ParentElement as _, Pixels, SharedString, Size, Stateful,
    Styled as _, div, rems, rgb,
};
use pgl_core::QrMatrix;

use crate::i18n::{self, Lang, Str, t};
use crate::theme::{self, TextStyleExt as _, space};
use crate::ui::{brand, qr};

/// The width of the text column, in rem: the width of a column of the other screens.
pub const COLUMN_REM: f32 = 44.0;
/// Debug selectors of the screen's parts (the QR code's is `qr::QR`).
pub const LOGO: &str = "about-logo";
pub const VERSION: &str = "about-version";
pub const AUTHOR: &str = "about-author";
pub const LICENCES: &str = "about-licences";
pub const DISCLAIMER: &str = "about-disclaimer";
pub const SITE: &str = "about-site";

/// The author's site as a QR code: the address and nothing else.
static SITE_QR: LazyLock<Option<QrMatrix>> =
    LazyLock::new(|| pgl_core::qr_matrix(i18n::AUTHOR_URL).ok());

/// The matrix of the author's site (`None` only if the address could not be encoded, which
/// the tests rule out).
pub fn site_qr() -> Option<&'static QrMatrix> {
    SITE_QR.as_ref()
}

/// The address as a person reads it: without the `https://`.
pub fn shown_site() -> &'static str {
    i18n::AUTHOR_URL
        .strip_prefix("https://")
        .unwrap_or(i18n::AUTHOR_URL)
}

fn caption(text: impl Into<SharedString>) -> Div {
    div()
        .text(theme::CAPTION)
        .text_color(rgb(theme::MUTED))
        .child(text.into())
}

/// The screen's body in a window GPUI reports as `viewport` at `scale_factor` (the QR code is
/// sized for it, as on the sign-in screen). `back` comes with its mouse handlers attached.
pub fn body(lang: Lang, viewport: Size<Pixels>, scale_factor: f32, back: Stateful<Div>) -> Div {
    let text = div()
        .flex_none()
        .w(rems(COLUMN_REM))
        .max_w_full()
        .flex()
        .flex_col()
        .items_start()
        // A step closer than the screen's other gaps: the disclaimer's Polish line and the larger captions (UI polish
        // items 9, 15) keep the column inside the body of a 960x540 window.
        .gap(space(5))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(space(2))
                .child(
                    // The name as on Home and on the Steam pictures.
                    div()
                        .debug_selector(|| LOGO.into())
                        .flex()
                        .items_center()
                        .gap(space(4))
                        .child(brand::logo_text(space(8)))
                        .child(
                            div()
                                .text(theme::TITLE)
                                .text_color(rgb(theme::MUTED))
                                .child(brand::PRODUCT_WORD),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| VERSION.into())
                        .text(theme::BODY)
                        .text_color(rgb(theme::MUTED))
                        .child(crate::version_line()),
                ),
        )
        .child(
            div()
                .debug_selector(|| AUTHOR.into())
                .flex()
                .items_center()
                .gap(space(4))
                .child(brand::bwitek_mark(space(12)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(caption(t(lang, Str::AboutAuthor)))
                        .child(
                            div()
                                .text(theme::HEADING)
                                .text_color(rgb(theme::INK))
                                .child(i18n::AUTHOR),
                        ),
                ),
        )
        .child(
            div()
                .debug_selector(|| LICENCES.into())
                .flex()
                .flex_col()
                .gap(space(1))
                .child(
                    div()
                        .text(theme::LABEL)
                        .text_color(rgb(theme::INK))
                        .child(t(lang, Str::AboutLicences)),
                )
                .child(caption(t(lang, Str::AboutOwnLicence)))
                .child(caption(t(lang, Str::AboutFont)))
                .child(caption(t(lang, Str::AboutLibraries))),
        )
        .child(
            div()
                .debug_selector(|| DISCLAIMER.into())
                .flex()
                .flex_col()
                .gap(space(1))
                .child(caption(i18n::DISCLAIMER))
                // Mojang's line stays as required, in English; a Polish reader gets it in Polish under it.
                .children((lang == Lang::Pl).then(|| caption(i18n::DISCLAIMER_PL))),
        )
        .child(back);
    let site = site_qr().map(|matrix| {
        let module = qr::module_px(viewport, scale_factor, matrix.width);
        div()
            .debug_selector(|| SITE.into())
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(space(3))
            .child(caption(t(lang, Str::AboutScan)))
            .child(qr::qr_element(matrix, module))
            .child(
                div()
                    .text(theme::HEADING)
                    .text_color(rgb(theme::INK))
                    .child(shown_site()),
            )
    });
    // The code flush with the body's right edge (the frame's safe margin), the text at the
    // left: both on the frame's grid.
    // Centred down by auto margins, which never go below zero: in a body shorter than the column (1920x540, 960x540)
    // it starts at the top and the body scrolls, instead of being centred up under the title (audit item 2: the
    // wordmark was cut to a strip of letter bottoms).
    div()
        .size_full()
        .flex()
        .items_start()
        .justify_between()
        .gap(space(12))
        .child(text.my_auto())
        .children(site.map(|s| s.my_auto()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_site_code_holds_the_address_and_nothing_else() {
        let matrix = site_qr().expect("the author's address encodes");
        assert_eq!(matrix.dark.len(), matrix.width * matrix.width);
        // Read back as a phone would: one pixel per module, with the quiet zone.
        let side = qr::modules(matrix.width);
        let dark: std::collections::HashSet<(usize, usize)> = qr::runs(matrix)
            .into_iter()
            .flat_map(|run| (run.x..run.x + run.len).map(move |x| (x, run.y)))
            .collect();
        let by = 4;
        let mut image =
            rqrr::PreparedImage::prepare_from_greyscale(side * by, side * by, |x, y| {
                if dark.contains(&(x / by, y / by)) {
                    0
                } else {
                    255
                }
            });
        let grids = image.detect_grids();
        assert_eq!(grids.len(), 1);
        let (_, content) = grids[0].decode().unwrap();
        assert_eq!(content, "https://bwitek.dev");
        assert_eq!(shown_site(), "bwitek.dev");
        assert!(crate::i18n::AUTHOR.ends_with(shown_site()));
    }
}
