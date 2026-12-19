//! The diagnostics screen's body: what the device checks read off a device.
//!
//! On the left the three checks (the 200-tile grid, the screen hand-over test, saving the
//! report) and the way back; on the right the facts: version, display server, font, window,
//! device, idle CPU, frame times, the pads gilrs sees and the raw pad events as they arrive.
//! The shell owns the measuring; this only draws.

use gpui::{
    Div, InteractiveElement as _, ParentElement as _, SharedString, Styled as _, div, rems, rgb,
};

use crate::diag::FrameStats;
use crate::i18n::{self, Lang, Str, t};
use crate::state::AppState;
use crate::theme::{self, TextStyleExt as _, space};

/// Debug selector of the facts column.
pub const FACTS: &str = "diag-facts";
/// Debug selectors of the 200-tile grid's window and of the line under it that says how
/// many rows are left out, and which way.
pub const GRID: &str = "diag-grid";
pub const GRID_MORE: &str = "diag-grid-more";
/// The line over the grid that says how many rows are left out above.
pub const GRID_MORE_ABOVE: &str = "diag-grid-more-above";

/// The grid's tile, the gap between tiles and rows, the height of its top line ("Wstecz" and
/// the status: a button) and of the line under it, and the gap between those three parts,
/// all in rem.
pub const TILE_REM: (f32, f32) = (5.0, 3.0);
pub const TILE_GAP_REM: f32 = 0.5;
const GRID_TOP_REM: f32 = theme::LABEL.size * theme::LABEL.line + 2.0 * 0.5 + 2.0 * 0.25;
const GRID_MORE_REM: f32 = 1.5;
pub const GRID_PART_GAP_REM: f32 = 0.75;

/// How many whole rows of tiles the grid shows in a body `body_rem` high: as many as fit
/// between its top line, the line over it ("more above") and the line under it, and one at
/// least. The grid's window is
/// exactly that many rows high ([`grid_window_rem`]), so no row is ever shown in part.
pub fn grid_rows_shown(body_rem: f32) -> usize {
    let room = body_rem - GRID_TOP_REM - 2.0 * GRID_MORE_REM - 3.0 * GRID_PART_GAP_REM;
    let pitch = TILE_REM.1 + TILE_GAP_REM;
    // A hair of slack: the body is a whole number of pixels, not of rem.
    (((room + TILE_GAP_REM + 0.01) / pitch).floor() as usize).max(1)
}

/// The height of a window of `rows` whole rows, in rem.
pub fn grid_window_rem(rows: usize) -> f32 {
    rows as f32 * TILE_REM.1 + rows.saturating_sub(1) as f32 * TILE_GAP_REM
}

/// Which rows a grid window of `shown` rows shows when it is scrolled by `scrolled_rem`:
/// the first row in view (rounded: the focus moves it by whole rows), and how many rows are
/// left out above and below.
pub fn grid_rows_left(scrolled_rem: f32, shown: usize, rows: usize) -> (usize, usize) {
    let pitch = TILE_REM.1 + TILE_GAP_REM;
    let last_first = rows.saturating_sub(shown);
    let first = ((scrolled_rem / pitch).round().max(0.0) as usize).min(last_first);
    (first, last_first - first)
}

/// The line under the grid (`down`: how many rows are left out below) or over it (above),
/// in the words and the look of Zaawansowane's list. `None` while no row is left out there.
pub fn grid_more(lang: Lang, rows: usize, down: bool) -> Option<Div> {
    let selector = if down { GRID_MORE } else { GRID_MORE_ABOVE };
    (rows > 0).then(|| {
        crate::ui::widgets::more_cue(i18n::more_rows(lang, rows, down), down)
            .debug_selector(move || selector.into())
    })
}

/// What the shell measured or was told at start-up.
#[derive(Debug, Clone)]
pub struct Facts {
    /// The display server the environment asks for, and what GPUI says it uses.
    pub display: String,
    pub font: String,
    pub window: String,
    pub host: String,
    pub cpu_idle: Option<f32>,
    pub frames: FrameStats,
}

/// `12.3 ms / 16.7 ms`: the median and the 95th percentile.
pub fn frame_text(frames: &FrameStats) -> String {
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    format!("{:.1} ms / {:.1} ms", ms(frames.p50()), ms(frames.p95()))
}

fn fact(label: &'static str, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .gap(space(4))
        .child(
            div()
                .w(rems(10.))
                .flex_none()
                .text_color(rgb(theme::MUTED))
                .child(label),
        )
        // Long values (the device line) wrap inside the column instead of running off.
        .child(div().flex_1().min_w_0().child(value.into()))
}

/// The facts column.
/// `events` is how many of the latest pad events are listed: fewer while a notice stands
/// under the columns, so the list ends on a whole line above it.
pub fn facts(lang: Lang, state: &AppState, facts: &Facts, events: usize) -> Div {
    let cpu = match facts.cpu_idle {
        Some(p) => format!("{p:.1} %"),
        None => t(lang, Str::DiagMeasuring).to_string(),
    };
    let frames = if facts.frames.is_empty() {
        format!("– ({})", t(lang, Str::DiagOpenGrid))
    } else {
        frame_text(&facts.frames)
    };
    let pads: Vec<String> = match (&state.pad_error, state.pads.is_empty()) {
        (Some(why), _) => vec![i18n::pads_unavailable(lang, why)],
        (None, true) => vec![t(lang, Str::DiagNoPads).to_string()],
        (None, false) => state
            .pads
            .iter()
            .map(|(pad, accepted)| {
                if *accepted {
                    pad.label()
                } else {
                    format!("{} – {}", pad.label(), t(lang, Str::DiagPadIgnored))
                }
            })
            .collect(),
    };
    div()
        .debug_selector(|| FACTS.into())
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(space(1))
        .text(theme::CAPTION)
        .child(fact(t(lang, Str::DiagVersion), crate::version_line()))
        .child(fact(t(lang, Str::DiagDisplay), facts.display.clone()))
        .child(fact(t(lang, Str::DiagFont), facts.font.clone()))
        .child(fact(t(lang, Str::DiagWindow), facts.window.clone()))
        .child(fact(t(lang, Str::DiagDevice), facts.host.clone()))
        .child(fact(t(lang, Str::DiagCpu), cpu))
        .child(fact(t(lang, Str::DiagFrames), frames))
        .child(fact(t(lang, Str::DiagPads), pads.join("\n")))
        .child(
            div()
                .pt(space(2))
                .text_color(rgb(theme::MUTED))
                .child(t(lang, Str::DiagEvents)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .text_color(rgb(theme::MUTED))
                .children(state.raw_events.iter().take(events).cloned()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The grid's window holds whole rows: as many as fit the body, never none, and the line
    /// under it counts what is left out below, the line over it what is left out above.
    #[test]
    fn the_grid_window_is_whole_rows() {
        // A 16:9 screen's body is 32.75 rem, the Deck's (16:10) 37.75.
        assert_eq!(grid_rows_shown(32.75), 7);
        assert_eq!(grid_rows_shown(37.75), 8);
        assert_eq!(grid_rows_shown(0.0), 1);
        for rows in 1..12 {
            let high = grid_window_rem(rows);
            assert_eq!(high, rows as f32 * 3.5 - 0.5);
            // A body that holds exactly that window and its two lines shows that many rows.
            let body = high + GRID_TOP_REM + 2.0 * GRID_MORE_REM + 3.0 * GRID_PART_GAP_REM;
            assert_eq!(grid_rows_shown(body), rows);
            assert_eq!(grid_rows_shown(body + 3.4), rows);
            assert_eq!(grid_rows_shown(body + 3.5), rows + 1);
        }
        assert_eq!(grid_rows_left(0.0, 7, 20), (0, 13));
        assert_eq!(grid_rows_left(3.5, 7, 20), (1, 12));
        assert_eq!(grid_rows_left(13.0 * 3.5, 7, 20), (13, 0));
        // Rounded, and never past the last page.
        assert_eq!(grid_rows_left(3.4, 7, 20), (1, 12));
        assert_eq!(grid_rows_left(999.0, 7, 20), (13, 0));
        assert_eq!(grid_rows_left(-5.0, 7, 20), (0, 13));
        assert_eq!(grid_rows_left(0.0, 20, 20), (0, 0));
        for lang in [Lang::Pl, Lang::En] {
            assert!(grid_more(lang, 0, true).is_none());
            assert!(grid_more(lang, 0, false).is_none());
            assert!(grid_more(lang, 3, true).is_some());
            assert!(grid_more(lang, 3, false).is_some());
        }
    }
}
