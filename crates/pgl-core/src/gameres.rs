//! „Rozdzielczość gry”: a game drawn smaller than the screen in Steam's gaming mode, which Steam's
//! gamescope then stretches to it (a heavy pack at 1440p on a 4K TV).
//!
//! How it works: the game simply opens at the chosen size (`--width/--height`, [`crate::launch::gaming_window_args`]) and a
//! split session's sway window has that size. gamescope keeps the size of a window that belongs to a game and is not
//! full screen (`steamcompmgr.cpp`, `determine_and_apply_focus`, read at 3.17.0-ogc1 and 3.16.30.2) and scales the
//! picture and the pointer to the output by itself. Nothing global is changed (gamescope's
//! `GAMESCOPE_XWAYLAND_MODE_CONTROL` would resize the whole X server the launcher runs on and stay so after a crash),
//! so nothing has to be put back. A game that opens in its own full screen would be resized to the whole screen: its
//! `fullscreen` option is off for every gaming-mode start ([`crate::split::override_fullscreen`]).
//!
//! What is kept is the picture's height („1440p”), not a pair of numbers or a share of the screen: it means the same on
//! another screen, in that screen's own shape, and a height the screen does not exceed is the screen's own size (a
//! docked Deck's 1440p back in the hands).

/// The heights offered on a screen `h` pixels high, tallest first; every one is lower than the screen.
fn ladder(h: u32) -> &'static [u32] {
    match h {
        2161.. => &[2880, 2160, 1440],
        1441..=2160 => &[1800, 1440, 1080],
        1081..=1440 => &[1080, 900, 720],
        801..=1080 => &[900, 720, 600],
        _ => &[720, 600, 480],
    }
}

/// The heights a saved value may have (anything else in the file is no choice).
pub const HEIGHTS: std::ops::RangeInclusive<u32> = 240..=8640;

/// The heights the setting offers on `screen` besides the screen's own size, tallest first; none on a screen whose
/// size is not known or that has nothing smaller to offer.
pub fn offered(screen: (u32, u32)) -> Vec<u32> {
    (ladder(screen.1).iter().copied())
        .filter(|h| size_at(Some(*h), screen).is_some_and(|(_, to)| to == *h))
        .collect()
}

/// The size a game drawn `height` pixels high has on `screen`: the screen's own shape, the width even, never under half
/// the screen (the Deck's session runs gamescope with `--max-scale 2`: a smaller picture would get borders). `None`: the
/// screen's own size (nothing chosen, a height the screen does not exceed, or a screen not known).
pub fn size_at(height: Option<u32>, screen: (u32, u32)) -> Option<(u32, u32)> {
    let (w, h) = (u64::from(screen.0), u64::from(screen.1));
    let to = height
        .filter(|v| HEIGHTS.contains(v) && *v < screen.1)?
        .max(screen.1.div_ceil(2));
    // The nearest even width: w × to / h, halves up.
    let half = (w * u64::from(to) + h) / (2 * h);
    let width = u32::try_from(half * 2).ok()?;
    (width > 0 && width <= screen.0).then_some((width, to))
}

/// [`size_at`], or the screen itself.
pub fn size_or_screen(height: Option<u32>, screen: (u32, u32)) -> (u32, u32) {
    size_at(height, screen).unwrap_or(screen)
}

/// One step of the setting on `screen` from `height`: to the next smaller size, or (`more`) to the next larger one, the
/// screen's own (`None`) last. The outer `None`: no step that way. A height that is not on the screen's list is stepped
/// from where it stands.
pub fn step(height: Option<u32>, screen: (u32, u32), more: bool) -> Option<Option<u32>> {
    let list = offered(screen);
    let from = size_at(height, screen).map(|(_, h)| h);
    match (from, more) {
        (None, true) => None,
        (None, false) => list.first().map(|h| Some(*h)),
        (Some(at), false) => (list.iter().find(|h| **h < at)).map(|h| Some(*h)),
        (Some(at), true) => Some(list.iter().rev().find(|h| **h > at).copied()),
    }
}

/// Whether a game of this Minecraft version takes a window size at its start: 1.6 (13w24a) and newer. The older ones
/// open a fixed 854×480 window whatever they are told; in a split session their size is the tile's as every other's.
pub fn takes_size(minecraft: &str) -> bool {
    crate::packopts::era(minecraft) != crate::packopts::Era::TexturePacks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sizes_smaller_than_the_screen_in_its_own_shape() {
        let sizes = |s: (u32, u32)| -> Vec<(u32, u32)> {
            (offered(s).into_iter())
                .map(|h| size_at(Some(h), s).unwrap())
                .collect()
        };
        assert_eq!(
            sizes((3840, 2160)),
            [(3200, 1800), (2560, 1440), (1920, 1080)]
        );
        assert_eq!(
            sizes((2560, 1440)),
            [(1920, 1080), (1600, 900), (1280, 720)]
        );
        assert_eq!(sizes((1920, 1080)), [(1600, 900), (1280, 720), (1066, 600)]);
        // The Deck, 16:10 all the way down.
        assert_eq!(sizes((1280, 800)), [(1152, 720), (960, 600), (768, 480)]);
        assert_eq!(
            sizes((1920, 1200)),
            [(1728, 1080), (1440, 900), (1152, 720)]
        );
        // Ultrawide.
        assert_eq!(
            sizes((3440, 1440)),
            [(2580, 1080), (2150, 900), (1720, 720)]
        );
        assert_eq!(sizes((2560, 1080)), [(2134, 900), (1706, 720), (1422, 600)]);
        assert_eq!(sizes((7680, 4320)), [(5120, 2880), (3840, 2160)]);
        // 720p has only what is below it; nothing for a tiny or unknown screen.
        assert_eq!(sizes((1280, 720)), [(1066, 600), (854, 480)]);
        assert!(offered((640, 480)).is_empty() && offered((0, 0)).is_empty());
        assert!(offered((0, 1080)).is_empty());
    }

    #[test]
    fn every_offer_is_smaller_and_fills_the_screen_to_a_pixel() {
        // (A game's screen is never on its side: a tall one's width rounds to more than a row.)
        for w in [
            800, 1024, 1280, 1366, 1600, 1920, 2048, 2560, 3440, 3840, 5120, 7680,
        ] {
            for h in [
                480, 600, 720, 768, 800, 1050, 1080, 1200, 1440, 1600, 2160, 4320,
            ] {
                if h > w {
                    continue;
                }
                let o = offered((w, h));
                assert!(o.is_sorted_by(|a, b| a > b), "{w}x{h}: {o:?}");
                for to in o {
                    let (sw, sh) = size_at(Some(to), (w, h)).unwrap();
                    assert!(sw < w && sh < h && sw % 2 == 0, "{w}x{h}: {sw}x{sh}");
                    // The Deck's gamescope scales by 2 at the most (`--max-scale 2`); a smaller picture would get borders.
                    assert!(sh * 2 >= h, "{w}x{h}: {sw}x{sh}");
                    // gamescope scales by the smaller ratio: what is left at the edges is under two pixels of the picture.
                    let k = (f64::from(w) / f64::from(sw)).min(f64::from(h) / f64::from(sh));
                    let left = f64::from(w) - f64::from(sw) * k;
                    let below = f64::from(h) - f64::from(sh) * k;
                    assert!(left / k <= 1.01 && below / k <= 1.01, "{w}x{h}: {sw}x{sh}");
                }
            }
        }
    }

    #[test]
    fn a_height_the_screen_does_not_exceed_is_the_screens_own_size() {
        // 1440p of the docked Deck, back in the hands; the same on a 1440p screen; nothing chosen.
        for (h, screen) in [
            (Some(1440), (1280, 800)),
            (Some(1440), (2560, 1440)),
            (None, (3840, 2160)),
            (Some(0), (3840, 2160)),
            (Some(720), (0, 0)),
        ] {
            assert_eq!(size_at(h, screen), None, "{h:?} on {screen:?}");
            assert_eq!(size_or_screen(h, screen), screen);
        }
        // A height that is not on this screen's list still holds: 1000 on a 1200 one.
        assert_eq!(size_at(Some(1000), (1920, 1200)), Some((1600, 1000)));
    }

    #[test]
    fn a_picture_is_never_under_half_the_screen() {
        // The Deck's 600 on a 1440p and a 4K TV: gamescope there scales by 2 at the most.
        assert_eq!(size_at(Some(600), (2560, 1440)), Some((1280, 720)));
        assert_eq!(size_at(Some(600), (3840, 2160)), Some((1920, 1080)));
        assert_eq!(size_at(Some(300), (1366, 769)), Some((684, 385)));
    }

    #[test]
    fn steps_go_down_from_the_screens_own_size_and_back_up_to_it() {
        let tv = (3840, 2160);
        let mut at = None;
        for want in [1800, 1440, 1080] {
            at = step(at, tv, false).unwrap();
            assert_eq!(at, Some(want));
        }
        assert_eq!(step(at, tv, false), None, "nothing smaller");
        for want in [Some(1440), Some(1800), None] {
            at = step(at, tv, true).unwrap();
            assert_eq!(at, want);
        }
        assert_eq!(step(at, tv, true), None, "the screen's own is the largest");
        // A TV's 1440p on the Deck stands at the screen's own size there; a height off the list has its neighbours.
        assert_eq!(step(Some(1440), (1280, 800), false), Some(Some(720)));
        assert_eq!(step(Some(1440), (1280, 800), true), None);
        assert_eq!(step(Some(600), (2560, 1440), true), Some(Some(900)));
        assert_eq!(step(Some(600), (2560, 1440), false), None);
        assert_eq!(step(None, (640, 480), false), None);
    }

    #[test]
    fn versions_before_1_6_open_a_fixed_window() {
        for v in ["a1.0.4", "b1.7.3", "1.2.5", "1.5.2", "13w16a"] {
            assert!(!takes_size(v), "{v}");
        }
        for v in ["1.6.1", "1.7.10", "1.21.11", "26.3", "26.4.1"] {
            assert!(takes_size(v), "{v}");
        }
    }

    #[test]
    fn split_tiles_cover_the_smaller_output() {
        use crate::split::{Layout, layout_in};
        for screen in [(3840, 2160), (1280, 800), (3440, 1440), (1366, 768)] {
            for h in offered(screen) {
                let (w, h) = size_or_screen(Some(h), screen);
                for (n, l) in [
                    (2, Layout::TopBottom),
                    (2, Layout::SideBySide),
                    (3, Layout::TopBottom),
                    (4, Layout::TopBottom),
                ] {
                    let tiles = layout_in(n, w, h, l);
                    assert_eq!(tiles.len(), usize::from(n));
                    let area: u32 = tiles.iter().map(|t| t.w * t.h).sum();
                    assert_eq!(area, w * h, "{n} players on {w}x{h}");
                    assert!(tiles.iter().all(|t| t.x + t.w <= w && t.y + t.h <= h));
                }
            }
        }
    }
}
