//! Zaawansowane: every tuning option of the game, each a row with a one-line plain
//! explanation and its own "Przywróć domyślne", then what can be done to the install (check
//! for a Java update, repair) and the game's versions.
//!
//! On a tuning row Left and Right change the value and A puts its default back; the row shows
//! "Przywróć domyślne" beside its label while it is not at the default, for the mouse and so
//! that nobody has to guess. The game's screen settings (gamescope's four rows) are on the
//! screen only where they can be changed: in Steam's gaming mode, or without gamescope, one
//! section in their place says why ([`section`]). What was changed is saved when the screen
//! is left.
//!
//! The list is as wide as the frame's grid (the header's badge and the bar's hints end on
//! its right edge). Without settings and with nothing to offer, the screen is one card and
//! the way back, built like Home ([`body`]).
//!
//! The list is longer than the screen. It shows whole rows only: as many as fit, from a first
//! row that moves so the focused row stays among them, with a bar at its right edge that says
//! where in the list that is. "Wstecz" stands under the list and never leaves the screen; a
//! short message that arrives while the screen is open is laid out beside it, so it lies over
//! no row.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Div, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Pixels, ScrollEvent, SharedString, Stateful, Styled as _,
    Window, canvas, div, point, px, rems, rgb, size,
};
use pgl_core::GameModePref;

use crate::backend::{JavaTile, NoSettings};
use crate::focus::FocusId;
use crate::i18n::{self, Lang, Str, t};
use crate::state::{AppState, ids};
use crate::theme::{self, TextStyleExt as _, Tone, space};
use crate::tuning::{Opt, Tuning};
use crate::ui::screens::home;
use crate::ui::widgets::{self, Icon, OptionValue, RowText};

/// How a row of the screen is drawn and what the mouse can do on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A value (changed with Left and Right when it has steps); `restore` while A puts its
    /// default back, which the row then offers by name.
    Option { value: OptionValue, restore: bool },
    /// A row that does something when chosen.
    Action,
}

/// One row of the screen: what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: FocusId,
    pub text: RowText,
    pub kind: Kind,
}

/// The value of a tuning option as the row shows it.
fn value_text(state: &AppState, tuning: &Tuning, opt: Opt, recommended_heap_mb: u32) -> String {
    let lang = state.lang;
    let word = |s: Str| t(lang, s).to_string();
    let g = &tuning.gamescope;
    match opt {
        Opt::Heap => i18n::heap_value(lang, tuning.java_heap_mb, recommended_heap_mb),
        Opt::Gamescope => word(if g.enabled { Str::On } else { Str::Off }),
        Opt::GamescopeSize => i18n::resolution(g.width, g.height),
        Opt::GamescopeRefresh if g.refresh == 0 => word(Str::Auto),
        Opt::GamescopeRefresh => i18n::hertz(g.refresh),
        Opt::GamescopeFilter => g.upscale.clone().unwrap_or_else(|| word(Str::Nothing)),
        Opt::GameMode => word(match tuning.gamemode {
            GameModePref::Auto => Str::Auto,
            GameModePref::Off => Str::Off,
        }),
        // Arguments and variables, when there are any, are a list (see `option_row`).
        Opt::JvmArgs | Opt::Env => word(Str::Nothing),
        Opt::Wrapper if tuning.wrapper.is_empty() => word(Str::Nothing),
        Opt::Wrapper => tuning.wrapper.join(" "),
        Opt::GameLang => i18n::game_lang_value(lang, tuning.game_lang.as_deref()),
        Opt::MangoHud => word(if tuning.mangohud { Str::On } else { Str::Off }),
        Opt::Java => match &tuning.java_path {
            None => word(Str::JavaAuto),
            Some(path) => match state.system_javas.iter().find(|j| j.path == *path) {
                Some(j) => format!("Java {}", j.major),
                None => word(Str::JavaOwn),
            },
        },
    }
}

/// The name of a tuning option and its plain explanation.
fn option_texts(opt: Opt) -> (Str, Str) {
    match opt {
        Opt::Heap => (Str::AdvHeap, Str::AdvHeapHelp),
        Opt::Gamescope => (Str::AdvGamescope, Str::AdvGamescopeHelp),
        Opt::GamescopeSize => (Str::AdvGamescopeSize, Str::AdvGamescopeSizeHelp),
        Opt::GamescopeRefresh => (Str::AdvGamescopeRefresh, Str::AdvGamescopeRefreshHelp),
        Opt::GamescopeFilter => (Str::AdvGamescopeFilter, Str::AdvGamescopeFilterHelp),
        // GameMode's line is its status, picked below.
        Opt::GameMode => (Str::AdvGameMode, Str::GameModeFound),
        Opt::JvmArgs => (Str::AdvJvmArgs, Str::AdvJvmArgsHelp),
        Opt::Env => (Str::AdvEnv, Str::AdvEnvHelp),
        Opt::Wrapper => (Str::AdvWrapper, Str::AdvWrapperHelp),
        Opt::GameLang => (Str::AdvGameLang, Str::AdvGameLangHelp),
        // MangoHud's line is its status too; Java's names the path when one is chosen (below).
        Opt::MangoHud => (Str::AdvMangoHud, Str::MangoHudFound),
        Opt::Java => (Str::AdvJavaPath, Str::AdvJavaPathHelp),
    }
}

/// A tuning option's row.
fn option_row(state: &AppState, id: FocusId, opt: Opt) -> Row {
    let lang = state.lang;
    let (label, help) = option_texts(opt);
    let text = RowText::new(t(lang, label));
    // The row keeps its shape whether or not it can be changed: arrows where it has steps.
    let shaped = |shown: SharedString, less: bool, more: bool| match (opt, &state.tuning) {
        // Shown whole, over as many lines as they take; A types them on „Opcje uruchamiania”.
        (Opt::JvmArgs, Some(tuning)) if !tuning.extra_jvm_args.is_empty() => OptionValue::List(
            (tuning.extra_jvm_args.iter())
                .map(|arg| SharedString::from(arg.clone()))
                .collect(),
        ),
        (Opt::Env, Some(tuning)) if !tuning.env.is_empty() => OptionValue::List(
            (tuning.env.iter())
                .map(|(k, v)| SharedString::from(format!("{k}={v}")))
                .collect(),
        ),
        (Opt::JvmArgs | Opt::Env | Opt::Wrapper, _) => OptionValue::Fixed(shown),
        _ => OptionValue::Steps {
            value: shown,
            less,
            more,
        },
    };
    let (text, value) = match (state.why_unavailable(id), &state.instance, &state.tuning) {
        (None, Some((cfg, host, _)), Some(tuning)) => {
            let help = match opt {
                Opt::GameMode if host.gamemoderun.is_none() => Str::GameModeAbsent,
                Opt::MangoHud if host.mangohud.is_none() => Str::MangoHudAbsent,
                Opt::Java if tuning.java_choices.is_empty() && tuning.java_path.is_none() => {
                    Str::AdvJavaPathNone
                }
                _ => help,
            };
            // A chosen Java: its path is the explanation (which one it is).
            let help_text = match (opt, &tuning.java_path) {
                (Opt::Java, Some(path)) => path.display().to_string(),
                _ => t(lang, help).to_string(),
            };
            // „Domyślnie” names what the game's plan takes: its pack's floor counted.
            let floor = crate::library::packs::heap_floor_mb(cfg.pack.as_deref());
            let shown = value_text(state, tuning, opt, host.heap_for(floor));
            let less = tuning.can_step(opt, host, false);
            let more = tuning.can_step(opt, host, true);
            (text.help(help_text), shaped(shown.into(), less, more))
        }
        // A row that cannot be changed here says why where its explanation would be, and
        // the word "niedostępne" where its value would be. (`why_unavailable` has a reason
        // whenever the settings or the draft are missing.)
        (why, _, _) => (
            text.help(t(lang, why.unwrap_or(Str::Unavailable)))
                .unavailable(t(lang, Str::Unavailable)),
            match opt {
                Opt::JvmArgs | Opt::Env | Opt::Wrapper => {
                    OptionValue::Fixed(SharedString::default())
                }
                _ => shaped(SharedString::default(), false, false),
            },
        ),
    };
    Row {
        id,
        text,
        kind: Kind::Option {
            value,
            // A typed row's A opens „Opcje uruchamiania”, where its default is put back.
            restore: state.accepts(id) && !opt.is_typed(),
        },
    }
}

/// How what was last done from the row `id` ended, while the row still says so.
fn note(state: &AppState, id: FocusId) -> Option<&'static str> {
    match state.note {
        Some((row, how)) if row == id => Some(t(state.lang, how)),
        _ => None,
    }
}

/// "Sprawdź aktualizację Javy", with the runtime in use under it; after a check, how it
/// ended.
fn java_row(state: &AppState) -> Row {
    let lang = state.lang;
    let id = ids::ADV_JAVA;
    let text = RowText::new(t(lang, Str::AdvJava));
    let text = match (&state.instance, state.why_unavailable(id)) {
        (_, Some(why)) => text
            .help(t(lang, why))
            .unavailable(t(lang, Str::Unavailable)),
        // How the last check ended (every note is a success): in green.
        (_, None) if note(state, id).is_some() => {
            text.help_rich(widgets::Rich::new().push(note(state, id).unwrap_or_default(), Tone::Ok))
        }
        (_, None) if state.java_check => text.help(match &state.java_progress {
            Some(progress) => i18n::progress_line_label_only(lang, progress),
            None => t(lang, Str::AdvJavaChecking).to_string(),
        }),
        (Some((_, _, Some(java))), None) => {
            text.help(i18n::java_in_use(lang, &java.component, java.major_version))
        }
        (_, None) => text,
    };
    Row {
        id,
        text,
        kind: Kind::Action,
    }
}

/// "Napraw instalację"; while it runs, what it is doing.
fn repair_row(state: &AppState) -> Row {
    let lang = state.lang;
    let help = match (&state.java, state.repairing) {
        (Some(JavaTile::Installing(progress)), true) => i18n::progress_line(lang, progress).into(),
        (_, true) => t(lang, Str::AdvRepairing).into(),
        // Done: in green.
        (_, false) => match note(state, ids::ADV_REPAIR) {
            Some(done) => widgets::Rich::new().push(done, Tone::Ok),
            None => t(lang, Str::AdvRepairHelp).into(),
        },
    };
    let text = RowText::new(t(lang, Str::AdvRepair));
    Row {
        id: ids::ADV_REPAIR,
        text: match state.why_unavailable(ids::ADV_REPAIR) {
            // Without settings there is nothing a repair could install.
            Some(why) => text
                .help(t(lang, why))
                .unavailable(t(lang, Str::Unavailable)),
            None => text.help_rich(help),
        },
        kind: Kind::Action,
    }
}

/// The game's versions: only shown, until they cannot be played; then the row offers to put
/// the default ones back.
fn version_row(state: &AppState) -> Row {
    let lang = state.lang;
    let id = ids::ADV_VERSION;
    let value = match &state.instance {
        Some((config, _, _)) => i18n::game_summary_as(
            &config.minecraft,
            config.loader.name(),
            config.fabric_loader.as_deref(),
        ),
        // Nothing heard about the settings yet.
        None if state.no_settings.is_none() => t(lang, Str::TileChecking).to_string(),
        None => t(lang, Str::Unknown).to_string(),
    };
    let help = match (
        state.version_reset_offered(),
        &state.instance,
        state.no_settings,
    ) {
        // A file nobody can read: that, not the version, is what the reset mends. Both in red: the game does
        // not start this way.
        (_, _, Some(NoSettings::Unreadable)) => {
            widgets::Rich::new().push(t(lang, Str::AdvVersionUnreadable), Tone::Danger)
        }
        (true, Some(_), _) => {
            widgets::Rich::new().push(t(lang, Str::AdvVersionReset), Tone::Danger)
        }
        (_, None, Some(NoSettings::NotMade)) => t(lang, Str::AdvNoSettings).into(),
        _ => match note(state, id) {
            Some(done) => widgets::Rich::new().push(done, Tone::Ok),
            None => t(lang, Str::AdvVersionHelp).into(),
        },
    };
    Row {
        id,
        text: RowText::new(t(lang, Str::AdvVersion)).help_rich(help),
        kind: Kind::Option {
            value: OptionValue::Fixed(value.into()),
            restore: state.accepts(id),
        },
    }
}

/// The screen's rows for the state as it stands, in the reducer's order
/// (`AppState::advanced_rows`).
pub fn rows(state: &AppState) -> Vec<Row> {
    state
        .advanced_rows()
        .into_iter()
        .map(|id| match (id, ids::option(id)) {
            (_, Some(opt)) => option_row(state, id, opt),
            (ids::ADV_JAVA, None) => java_row(state),
            (ids::ADV_REPAIR, None) => repair_row(state),
            (ids::ADV_SHOTS, None) => Row {
                id: ids::ADV_SHOTS,
                text: RowText::new(t(state.lang, Str::AdvShots))
                    .help(t(state.lang, Str::AdvShotsHelp)),
                kind: Kind::Action,
            },
            (ids::ADV_LOGS, None) => Row {
                id: ids::ADV_LOGS,
                text: RowText::new(t(state.lang, Str::AdvLogs))
                    .help(t(state.lang, Str::AdvLogsHelp)),
                kind: Kind::Action,
            },
            (_, None) => version_row(state),
        })
        .collect()
}

/// The section that stands in place of the game's screen settings while they cannot be
/// changed here: why (its heading) and what it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub text: &'static str,
}

/// The section of the state as it stands, and its place in the list (how many of [`rows`]
/// stand above it: where the first of the rows it replaces would be). `None` while the
/// screen settings are rows ([`AppState::screen_rows_folded`]).
pub fn section(state: &AppState) -> Option<(usize, Section)> {
    let why = state.screen_rows_folded()?;
    let text = match why {
        Str::GamescopeNotInstalled => Str::ScreenRowsNeedGamescope,
        Str::OwnStartTitle => Str::ScreenRowsOwnStart,
        _ => Str::ScreenRowsInGamingMode,
    };
    let rows = state.advanced_rows();
    let above = (ids::TUNING.iter())
        .take_while(|id| **id != ids::ADV_GAMESCOPE)
        .filter(|id| rows.contains(id))
        .count();
    let section = Section {
        title: t(state.lang, why),
        text: t(state.lang, text),
    };
    Some((above, section))
}

/// How many things the list holds: the rows, and the section when there is one.
pub fn item_count(state: &AppState) -> usize {
    state.advanced_rows().len() + usize::from(state.screen_rows_folded().is_some())
}

/// The section as drawn: no control (no fill of a row, a hairline for an outline), its
/// heading and text on the rows' own left edge, and as tall as a row while its text is one
/// line.
fn section_element(section: Section) -> Div {
    div()
        .debug_selector(|| SECTION.into())
        .w_full()
        .flex()
        .flex_col()
        .px(rems(1.25 + 0.125))
        .py(rems(0.75 + 0.125))
        .rounded(theme::radius())
        .border(theme::thin())
        .border_color(rgb(theme::LINE))
        .bg(rgb(theme::SURFACE))
        .child(
            div()
                .debug_selector(|| SECTION_TITLE.into())
                .text(theme::LABEL)
                .text_color(rgb(theme::INK))
                .child(section.title),
        )
        .child(
            div()
                .text(theme::CAPTION)
                .text_color(rgb(theme::MUTED))
                .child(section.text),
        )
}

/// The width of the list, in rem: the frame's grid, less the room for the list's bar. Every
/// explanation stays on one line beside the value, and every row but the JVM arguments' is
/// one height.
pub const ROWS_REM: f32 = theme::GRID_COLS - 2.0 * theme::SAFE_X - GUTTER_REM;
/// The height of a row with one line of explanation, in rem: its outline, its padding, the
/// label's line and the explanation's.
pub const ROW_HIGH_REM: f32 = 2.0 * (0.25 + 0.75)
    + theme::LABEL.size * theme::LABEL.line
    + theme::CAPTION.size * theme::CAPTION.line;
/// A list this short (a file nobody can read leaves one row) does not take the screen's
/// height: its foot, with the way back, stands right under it.
const SHORT_LIST: usize = 2;
/// The room at the list's right edge for its bar, in rem (always kept, so the rows are one
/// width whether or not the list goes on), and the bar's own width.
const GUTTER_REM: f32 = 1.0;
const BAR_REM: f32 = 0.375;

/// Debug selectors: the room the list has, its bar and the bar's thumb (both drawn only
/// while rows are left out), and the foot with "Wstecz".
pub const LIST: &str = "advanced-list";
pub const BAR: &str = "advanced-bar";
pub const THUMB: &str = "advanced-thumb";
pub const FOOT: &str = "advanced-foot";
/// The one message in place of the rows while there are no settings to show.
pub const MESSAGE: &str = "advanced-message";
/// The section in place of the screen settings, and its heading.
pub const SECTION: &str = "advanced-section";
pub const SECTION_TITLE: &str = "advanced-section-title";
/// The line at the foot that says the list goes on below.
pub const MORE: &str = "advanced-more";
/// The faint outline of the next row under the last whole one (the list goes on there).
pub const NEXT_GHOST: &str = "advanced-next-ghost";
/// The line at the list's top that says rows are left out above.
pub const MORE_ABOVE: &str = "advanced-more-above";

/// A row that only shows a value (`AppState::read_only`), drawn as the section is: no
/// control's fill and a hairline for an outline (the same width as a control's, so every row
/// stays one height), with no pointer over it. It is never focused.
pub fn read_only(row: Stateful<Div>) -> Stateful<Div> {
    // (It keeps its own debug selector: an element has one.)
    row.border_color(rgb(theme::LINE))
        .bg(rgb(theme::SURFACE))
        .cursor_default()
}

/// Where the list stands, kept by the shell from one frame to the next.
#[derive(Debug)]
pub struct ListView {
    /// The first row shown.
    first: Cell<usize>,
    /// How many rows the last frame showed.
    shown: Cell<usize>,
    /// The focused row is kept in view: always, but after the mouse wheel moved the list,
    /// until the keyboard or the pad is used again.
    follow: Cell<bool>,
    /// Wheel movement in pixels (a touchpad's) not yet turned into a row.
    wheel: Cell<f32>,
}

impl Default for ListView {
    fn default() -> Self {
        Self {
            first: Cell::new(0),
            shown: Cell::new(0),
            follow: Cell::new(true),
            wheel: Cell::new(0.0),
        }
    }
}

impl ListView {
    /// The list from its top, following the focus: a new screen, or a new window size.
    pub fn reset(&self) {
        self.first.set(0);
        self.follow();
    }

    /// The list stays where it stands, whatever is focused (the pointer moved the focus), until [`Self::follow`].
    pub fn stay(&self) {
        self.follow.set(false);
    }

    /// The keyboard or the pad was used: the focused row is brought into view.
    pub fn follow(&self) {
        self.follow.set(true);
        self.wheel.set(0.0);
    }

    /// The first row shown and how many were, at the last frame.
    pub fn window(&self) -> (usize, usize) {
        (self.first.get(), self.shown.get())
    }

    /// The mouse wheel: the list moves by whole rows, one per notch (a touchpad's pixels
    /// add up to three rem a row), and stops following the focus. True when it moved.
    pub fn wheel(&self, event: &ScrollEvent, rem: Pixels, total: usize) -> bool {
        let rows = match event.delta {
            gpui::ScrollDelta::Lines(lines) if lines.y != 0.0 => -lines.y.signum() as isize,
            gpui::ScrollDelta::Lines(_) => 0,
            gpui::ScrollDelta::Pixels(pixels) => {
                let step = 3.0 * rem.as_f32();
                let sum = self.wheel.get() - pixels.y.as_f32();
                let rows = (sum / step).trunc();
                self.wheel.set(sum - rows * step);
                rows as isize
            }
        };
        let first = self.first.get();
        // The frame that follows pulls the list back if this is past its last page.
        let moved = first
            .saturating_add_signed(rows)
            .min(total.saturating_sub(1));
        self.first.set(moved);
        if moved != first {
            self.follow.set(false);
        }
        moved != first
    }
}

/// Which rows a list shows: from the first row returned, that many. Only whole rows are
/// shown, as many as fit into `room` with `gap` between them (one always, however tall).
/// The list starts at `first` when it can: it moves up to show the row `keep` when that one
/// is above, down by as few rows as bring it in when it is below, and back when rows from
/// further up fit after its last row (so the last page is as full as the others).
pub fn window(
    heights: &[Pixels],
    gap: Pixels,
    room: Pixels,
    first: usize,
    keep: Option<usize>,
) -> (usize, usize) {
    let total = heights.len();
    if total == 0 {
        return (0, 0);
    }
    // Half a pixel of slack: heights are sums of rounded parts.
    let fit = |from: usize| {
        let mut used = px(0.0);
        let mut count = 0;
        for height in &heights[from..] {
            let next = used + *height + if count == 0 { px(0.0) } else { gap };
            if count > 0 && next > room + px(0.5) {
                break;
            }
            used = next;
            count += 1;
        }
        count
    };
    let mut first = first.min(total - 1);
    if let Some(keep) = keep.filter(|keep| *keep < total) {
        first = first.min(keep);
        while keep >= first + fit(first) {
            first += 1;
        }
    }
    while first > 0 && first - 1 + fit(first - 1) == total {
        first -= 1;
    }
    (first, fit(first))
}

/// The list itself: the rows laid out at the room's width, the ones [`window`] picks drawn
/// under each other, and the bar while rows are left out. Nothing is ever drawn in part: a
/// row either fits whole or is not there.
///
/// While rows are left out below, a line at the foot's right end says how many
/// ([`i18n::more_rows`], `lang`), unless `toast` stands there: on a TV the bar alone was too
/// slight a sign that the list goes on. Rows left out above are said the same way at the
/// list's top: while the list does not fit, a line's height there is kept for it (empty at
/// the top of the list), so the rows do not jump when it appears.
fn list(
    rows: Vec<AnyElement>,
    names: Vec<SharedString>,
    focus: Option<usize>,
    view: Rc<ListView>,
    lang: Lang,
    toast: bool,
) -> gpui::Canvas<(Vec<AnyElement>, Option<AnyElement>)> {
    canvas(
        move |bounds, window: &mut Window, cx: &mut App| {
            let rem = window.rem_size();
            let gap = space(2).to_pixels(rem);
            let width = bounds.size.width - rems(GUTTER_REM).to_pixels(rem);
            let room = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
            let mut rows = rows;
            let heights: Vec<Pixels> = (rows.iter_mut())
                .map(|row| row.layout_as_root(room, window, cx).height)
                .collect();
            let keep = focus.filter(|_| view.follow.get());
            // Does the whole list fit (by the window's own rule: one row always, however
            // tall)? If not, the top keeps a line for "more above".
            let fits = self::window(&heights, gap, bounds.size.height, 0, None).1 == heights.len();
            let mut above_line = more_line(lang, 1, false, MORE_ABOVE);
            let free = size(AvailableSpace::MinContent, AvailableSpace::MinContent);
            let slot = if !fits {
                above_line.layout_as_root(free, window, cx).height + gap
            } else {
                px(0.0)
            };
            let rows_box = Bounds::new(
                point(bounds.left(), bounds.top() + slot),
                size(bounds.size.width, bounds.size.height - slot),
            );
            let (first, count) = window_of(&heights, gap, rows_box.size.height, &view, keep);
            let mut drawn: Vec<AnyElement> = Vec::with_capacity(count + 3);
            if first > 0 {
                above_line = more_line(lang, first, false, MORE_ABOVE);
                let measured = above_line.layout_as_root(free, window, cx);
                let at = point(
                    bounds.right() - rems(GUTTER_REM).to_pixels(rem) - measured.width,
                    bounds.top() + (slot - gap - measured.height) * 0.5,
                );
                above_line.prepaint_at(at, window, cx);
                drawn.push(above_line);
            }
            let bounds = rows_box;
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let mut top = bounds.top();
                for (ix, mut row) in rows.into_iter().enumerate().skip(first).take(count) {
                    row.prepaint_at(point(bounds.left(), top), window, cx);
                    top += heights[ix] + gap;
                    drawn.push(row);
                }
                // The room under the last whole row is not left empty (UI polish item 5: about a row's height stood
                // blank over Wstecz on a TV): the next row's outline shows there, faint and cut by the list's edge,
                // the way the list goes on. Its shape and its name (review 1.0 item 17: an empty outline read as a
                // broken row), never its control: no row is ever drawn in part, nothing in it acts.
                if let Some(next) = heights.get(first + count)
                    && bounds.bottom() - top > rems(1.0).to_pixels(rem)
                {
                    let mut ghost = div()
                        .debug_selector(|| NEXT_GHOST.into())
                        .w(width)
                        .h(*next)
                        .px(rems(1.25 + 0.125))
                        .py(rems(0.75 + 0.125))
                        .rounded(theme::radius())
                        .border(theme::thin())
                        .border_color(rgb(theme::LINE))
                        .bg(rgb(theme::SURFACE))
                        .opacity(0.45)
                        .text(theme::LABEL)
                        .text_color(rgb(theme::MUTED))
                        .truncate()
                        .children(names.get(first + count).cloned())
                        .into_any_element();
                    ghost.prepaint_as_root(point(bounds.left(), top), room, window, cx);
                    drawn.push(ghost);
                }
                if count < heights.len() {
                    // Where the rows shown are in the whole list, by their number.
                    let total = heights.len() as f32;
                    let bar = rems(BAR_REM).to_pixels(rem);
                    let left = bounds.right() - bar;
                    let part = |selector: &'static str, colour: u32, from: f32, rows: f32| {
                        let height = bounds.size.height * (rows / total);
                        let at = point(left, bounds.top() + bounds.size.height * (from / total));
                        let part = div()
                            .debug_selector(move || selector.into())
                            .w(bar)
                            .h(height)
                            .rounded(bar * 0.5)
                            .bg(rgb(colour))
                            .into_any_element();
                        (part, at)
                    };
                    for (mut part, at) in [
                        part(BAR, theme::LINE, 0.0, total),
                        part(THUMB, theme::MUTED, first as f32, count as f32),
                    ] {
                        part.prepaint_as_root(at, room, window, cx);
                        drawn.push(part);
                    }
                }
            });
            // The line that says the list goes on: at the foot's right end, on the middle of
            // "Wstecz" (the foot is one button tall), a gap under the list.
            let below = heights.len() - first - count;
            let mut cue = None;
            if below > 0 && !toast {
                let mut line = more_line(lang, below, true, MORE);
                let free = size(AvailableSpace::MinContent, AvailableSpace::MinContent);
                let measured = line.layout_as_root(free, window, cx);
                let foot = rems(FOOT_HIGH_REM).to_pixels(rem);
                let at = point(
                    bounds.right() - rems(GUTTER_REM).to_pixels(rem) - measured.width,
                    bounds.bottom() + gap + (foot - measured.height) * 0.5,
                );
                line.prepaint_at(at, window, cx);
                cue = Some(line);
            }
            (drawn, cue)
        },
        |bounds, (mut drawn, cue), window, cx| {
            // The rows are masked by the list's box; "more above" stands inside it too.
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                for element in &mut drawn {
                    element.paint(window, cx);
                }
            });
            // The line stands in the foot, under the list: outside the list's mask.
            if let Some(mut cue) = cue {
                cue.paint(window, cx);
            }
        },
    )
}

/// The foot's height, in rem: one button (`widgets::button`).
const FOOT_HIGH_REM: f32 = theme::LABEL.size * theme::LABEL.line + 2.0 * 0.5 + 2.0 * 0.25;

/// "Jeszcze 2 poniżej" with an arrow the way the rows are, under `selector`.
fn more_line(lang: Lang, rows: usize, down: bool, selector: &'static str) -> AnyElement {
    widgets::more_cue(i18n::more_rows(lang, rows, down), down)
        .debug_selector(move || selector.into())
        .into_any_element()
}

/// [`window`] for `view`, which then remembers where the list stands.
fn window_of(
    heights: &[Pixels],
    gap: Pixels,
    room: Pixels,
    view: &ListView,
    keep: Option<usize>,
) -> (usize, usize) {
    let (first, count) = window(heights, gap, room, view.first.get(), keep);
    view.first.set(first);
    view.shown.set(count);
    (first, count)
}

/// The screen's body. `rows` are [`rows`] drawn, with their mouse handlers attached; `focus`
/// is the focused one's index among them (`None` on "Wstecz"); `on_wheel` moves `view` (see
/// [`ListView::wheel`]).
///
/// With rows: the list in the room above the foot (the section, when there is one, in its
/// place among the rows), and the foot: "Wstecz", and beside it `toast`, the short message
/// that would otherwise lie over the list. While `state` has no settings, one message above
/// the list says why.
///
/// Without settings and with no row to offer, the screen is that message as a card and the
/// way back under it, built like Home (`home::stage`, with the castle `art`): one thing to
/// read and one thing to do, where the eye already is.
#[allow(clippy::too_many_arguments)]
pub fn body(
    state: &AppState,
    rows: Vec<Stateful<Div>>,
    names: Vec<SharedString>,
    back: Stateful<Div>,
    toast: Option<Div>,
    focus: Option<usize>,
    view: &Rc<ListView>,
    art: Option<home::Art>,
    on_wheel: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let lang = state.lang;
    if let (true, Some(why)) = (rows.is_empty(), state.advanced_message()) {
        return empty(lang, why, art, back);
    }
    // Without settings, one message says why, above the row that is left.
    let message =
        (state.advanced_message()).map(|why| widgets::notice(widgets::Notice::Info, t(lang, why)));
    let mut items: Vec<AnyElement> = (rows.into_iter())
        .map(|row| row.w_full().into_any_element())
        .collect();
    // The section takes its place among the rows; the focused row's place moves with it.
    let mut focus = focus;
    let mut names = names;
    if let Some((above, section)) = section(state) {
        let at = above.min(items.len());
        names.insert(at.min(names.len()), section.title.into());
        items.insert(at, section_element(section).into_any_element());
        focus = focus.map(|row| row + usize::from(row >= at));
    }
    let list = div().debug_selector(|| LIST.into()).relative().w_full();
    let list = if items.len() <= SHORT_LIST {
        let rows = items.len() as f32;
        list.flex_none()
            .h(rems(rows * ROW_HIGH_REM + (rows - 1.0).max(0.0) * 0.5))
    } else {
        list.flex_1().min_h_0()
    };
    div()
        .flex()
        .flex_col()
        .gap(space(2))
        .w(rems(ROWS_REM + GUTTER_REM))
        .max_w_full()
        .h_full()
        .children(message.map(|message| {
            div()
                .debug_selector(|| MESSAGE.into())
                .flex_none()
                .pr(rems(GUTTER_REM))
                .pb(space(2))
                .child(message)
        }))
        .child(
            list.on_scroll(on_wheel).child(
                self::list(items, names, focus, view.clone(), lang, toast.is_some())
                    .absolute()
                    .size_full(),
            ),
        )
        .child(
            div()
                .debug_selector(|| FOOT.into())
                .flex_none()
                .flex()
                .items_center()
                .gap(space(4))
                .pr(rems(GUTTER_REM))
                .child(back)
                .children(toast.map(|toast| toast.flex_1().min_w_0())),
        )
}

/// The screen with nothing to tune: `why` as a card in the place of Home's tile, "Wstecz"
/// under it, the castle on the right.
fn empty(lang: Lang, why: Str, art: Option<home::Art>, back: Stateful<Div>) -> Div {
    // Still finding out: the waiting mark and what is going on; else what will be here.
    let (icon, title, text) = match why {
        Str::TileChecking => (Icon::Dots, Str::TileChecking, Str::AdvCheckingText),
        _ => (Icon::Info, Str::AdvNoSettingsTitle, why),
    };
    let icon = widgets::icon_of(icon, theme::MUTED, space(10)).into_any_element();
    let card = widgets::card(icon, t(lang, title), t(lang, text)).debug_selector(|| MESSAGE.into());
    home::stage(
        art,
        home::card_column(card.into_any_element(), vec![back], None),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::settings::AppSettings;
    use crate::state::Msg;
    use crate::ui::screens::{home, settings};

    fn reach(name: &str, lang: Lang) -> AppState {
        let settings = AppSettings {
            lang,
            ..AppSettings::default()
        };
        let mut state = home::showcase_base(&settings);
        let (_, steps) = settings::showcase()
            .into_iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no state named {name}"));
        for msg in steps {
            state.update(msg);
        }
        state
    }

    fn row(state: &AppState, id: FocusId) -> Row {
        rows(state)
            .into_iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("{id:?} has no row"))
    }

    fn steps(value: &str, less: bool, more: bool) -> OptionValue {
        OptionValue::Steps {
            value: value.to_string().into(),
            less,
            more,
        }
    }

    #[test]
    fn every_row_has_a_name_and_a_plain_explanation() {
        for lang in [Lang::Pl, Lang::En] {
            for (name, _) in settings::showcase() {
                let state = reach(name, lang);
                if state.screen() != crate::state::Screen::Advanced {
                    continue;
                }
                let rows = rows(&state);
                assert_eq!(
                    rows.iter().map(|row| row.id).collect::<Vec<_>>(),
                    state.advanced_rows(),
                    "{name}"
                );
                for row in rows {
                    assert!(!row.text.label.is_empty(), "{name} {:?}", row.id);
                    let help = row.text.help.clone().unwrap_or_default();
                    assert!(!help.is_empty(), "{name} {:?}: no explanation", row.id);
                    // The row and the reducer agree on what can be used.
                    assert_eq!(
                        row.text.is_available(),
                        state.is_available(row.id),
                        "{name} {:?}",
                        row.id
                    );
                    // "Przywróć domyślne" is shown exactly where A restores (a typed option's A opens its page,
                    // which has its own „Przywróć domyślne”).
                    if let Kind::Option { restore, .. } = row.kind {
                        let typed = ids::option(row.id).is_some_and(|o| o.is_typed());
                        assert_eq!(
                            restore,
                            state.accepts(row.id) && !typed,
                            "{name} {:?}",
                            row.id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rows_show_the_values_and_where_the_steps_end() {
        let state = reach("advanced-heap", Lang::Pl);
        let value = |id| match row(&state, id).kind {
            Kind::Option { value, restore } => (value, restore),
            Kind::Action => panic!("{id:?} is an action"),
        };
        // Memory at its default: named so, with what the launcher picks on this machine.
        assert_eq!(
            value(ids::ADV_HEAP),
            (steps("Domyślnie\u{a0}(8192\u{a0}MB)", true, true), false)
        );
        // The showcase's gamescope is on, at 1920 × 1080: not the defaults.
        assert_eq!(
            value(ids::ADV_GAMESCOPE),
            (steps("włączone", true, true), true)
        );
        assert_eq!(
            value(ids::ADV_GAMESCOPE_SIZE),
            (steps("1920\u{a0}×\u{a0}1080", true, true), true)
        );
        // "Auto" (the display's own refresh) is the first step and the default.
        assert_eq!(
            value(ids::ADV_GAMESCOPE_REFRESH),
            (steps("automatycznie", false, true), false)
        );
        assert_eq!(
            value(ids::ADV_GAMESCOPE_FILTER),
            (steps("brak", true, true), false)
        );
        assert_eq!(
            value(ids::ADV_GAMEMODE),
            (steps("automatycznie", true, true), false)
        );
        assert_eq!(
            value(ids::ADV_JVM_ARGS),
            (
                OptionValue::List(vec!["-XX:+UseZGC".into(), "-Xss2M".into()]),
                false
            )
        );
        assert_eq!(
            value(ids::ADV_VERSION),
            (
                OptionValue::Fixed("Minecraft\u{a0}26.3 · Fabric\u{a0}0.20.1".into()),
                false
            )
        );
        assert_eq!(
            row(&state, ids::ADV_GAMEMODE).text.help.as_deref(),
            Some(t(Lang::Pl, Str::GameModeFound))
        );
        assert_eq!(
            row(&state, ids::ADV_JAVA).text.help.as_deref(),
            Some("Zainstalowana: Java\u{a0}21 (java-runtime-delta).")
        );

        // English, and the stepped memory.
        let state = reach("advanced-heap-changed", Lang::En);
        assert_eq!(
            row(&state, ids::ADV_HEAP).kind,
            Kind::Option {
                value: steps("6656\u{a0}MB", true, true),
                restore: true
            }
        );
        assert_eq!(
            row(&state, ids::ADV_GAMESCOPE).text.label,
            "The game’s own resolution"
        );
        assert_eq!(
            row(&state, ids::ADV_GAMEMODE).kind,
            Kind::Option {
                value: steps("automatic", true, true),
                restore: false
            }
        );
    }

    /// The game's screen settings are rows only where they can be changed. In Steam's gaming
    /// mode, and without gamescope, one section in their place says why and what it stands
    /// for: never four rows that each say "niedostępne".
    #[test]
    fn screen_settings_that_cannot_be_changed_are_one_section() {
        let gamescope = [
            ids::ADV_GAMESCOPE,
            ids::ADV_GAMESCOPE_SIZE,
            ids::ADV_GAMESCOPE_REFRESH,
            ids::ADV_GAMESCOPE_FILTER,
        ];
        for (name, why, text) in [
            (
                "advanced-gaming-mode",
                Str::GamescopeInGamingMode,
                Str::ScreenRowsInGamingMode,
            ),
            (
                "advanced-no-gamescope",
                Str::GamescopeNotInstalled,
                Str::ScreenRowsNeedGamescope,
            ),
        ] {
            for lang in [Lang::Pl, Lang::En] {
                let state = reach(name, lang);
                let shown: Vec<FocusId> = rows(&state).iter().map(|row| row.id).collect();
                for id in gamescope {
                    assert!(!shown.contains(&id), "{name} {id:?}");
                }
                // In the place of the first of them: under the memory row.
                let section = section(&state).unwrap_or_else(|| panic!("{name}: no section"));
                assert_eq!(
                    section,
                    (
                        1,
                        Section {
                            title: t(lang, why),
                            text: t(lang, text)
                        }
                    ),
                    "{name}"
                );
                assert_eq!(shown[0], ids::ADV_HEAP, "{name}");
                assert_eq!(item_count(&state), shown.len() + 1, "{name}");
                // The section names what it stands for.
                let named = match lang {
                    Lang::Pl => ["rozdzielczość", "odświeżanie", "skalowania"],
                    Lang::En => ["resolution", "refresh", "upscaling"],
                };
                for word in named {
                    assert!(section.1.text.contains(word), "{name}: {word}");
                }
                // The rows left are as ever, and none of them is unavailable for the
                // section's reason.
                assert!(row(&state, ids::ADV_HEAP).text.is_available());
                assert!(row(&state, ids::ADV_GAMEMODE).text.is_available());
                for row in rows(&state) {
                    assert_ne!(row.text.help.as_deref(), Some(t(lang, why)), "{name}");
                }
            }
        }
        // Where they can be changed they are rows, and there is no section.
        let state = reach("advanced-heap", Lang::Pl);
        assert_eq!(section(&state), None);
        assert_eq!(item_count(&state), ids::TUNING.len());
        for id in gamescope {
            assert!(row(&state, id).text.is_available(), "{id:?}");
        }
        // Without settings there is nothing to fold.
        assert_eq!(section(&reach("advanced-no-settings", Lang::Pl)), None);
        // GameMode can be set where it is missing; the row says the game starts without it.
        let state = reach("advanced-no-gamemode", Lang::Pl);
        let gamemode = row(&state, ids::ADV_GAMEMODE);
        assert!(gamemode.text.is_available());
        assert_eq!(
            gamemode.text.help.as_deref(),
            Some(t(Lang::Pl, Str::GameModeAbsent))
        );
        // No Java before the first install.
        let state = reach("advanced-java-none", Lang::Pl);
        let java = row(&state, ids::ADV_JAVA);
        assert!(!java.text.is_available());
        assert_eq!(
            java.text.help.as_deref(),
            Some(t(Lang::Pl, Str::AdvJavaNone))
        );
    }

    /// Without settings every row says which it is: none made yet, or a file nobody can
    /// read (then the version row is the one that mends it). Never "checking" once the
    /// backend has answered.
    #[test]
    fn rows_without_settings_say_what_is_wrong() {
        for lang in [Lang::Pl, Lang::En] {
            // One message says why, in place of rows that could do nothing; what is left is
            // what works: for a file nobody can read, the version's row that mends it.
            for (name, why, version_help, reset, shown) in [
                (
                    "advanced-no-settings",
                    Str::AdvNoSettings,
                    Str::AdvNoSettings,
                    false,
                    vec![],
                ),
                (
                    "advanced-unreadable",
                    Str::AdvSettingsUnreadable,
                    Str::AdvVersionUnreadable,
                    true,
                    vec![ids::ADV_VERSION],
                ),
            ] {
                let state = reach(name, lang);
                assert_eq!(state.advanced_message(), Some(why), "{name}");
                let ids: Vec<FocusId> = rows(&state).iter().map(|row| row.id).collect();
                assert_eq!(ids, shown, "{name}");
                for row in rows(&state) {
                    // The repair too: it installs what the settings name (core's `repair`
                    // loads them first), so without them it could only fail.
                    let help = row.text.help.clone().unwrap_or_default();
                    assert_ne!(help, t(lang, Str::TileChecking), "{name} {:?}", row.id);
                    if row.id == ids::ADV_VERSION {
                        assert_eq!(help, t(lang, version_help), "{name}");
                        assert_eq!(
                            row.kind,
                            Kind::Option {
                                value: OptionValue::Fixed(t(lang, Str::Unknown).into()),
                                restore: reset
                            },
                            "{name}"
                        );
                        continue;
                    }
                    assert!(!row.text.is_available(), "{name} {:?}", row.id);
                    assert_eq!(help, t(lang, why), "{name} {:?}", row.id);
                }
            }
        }
        // Before the backend has said anything about the settings, "checking" is the truth.
        let mut state = crate::state::AppState::new(&AppSettings::default());
        state.open(crate::state::Screen::Advanced);
        assert_eq!(state.advanced_message(), Some(Str::TileChecking));
        assert!(rows(&state).is_empty());
    }

    /// Sixteen arguments: each is one value of the row's list, none joined or cut.
    #[test]
    fn jvm_arguments_are_a_list() {
        let state = reach("advanced-jvm-args-long", Lang::Pl);
        let Kind::Option {
            value: OptionValue::List(args),
            restore: false,
        } = row(&state, ids::ADV_JVM_ARGS).kind
        else {
            panic!("the arguments are not a list");
        };
        assert_eq!(args.len(), settings::LONG_JVM_ARGS.len());
        assert!(
            args.iter()
                .zip(settings::LONG_JVM_ARGS)
                .all(|(a, b)| a == b)
        );
        // None left (A opens „Opcje uruchamiania”, whose „Przywróć domyślne” and „Zapisz” empty them): the row
        // says so in a word.
        let mut state = state;
        state.update(Msg::Nav(crate::input::NavInput::Accept));
        assert_eq!(
            state.screen(),
            crate::state::Screen::Library(crate::library::Page::LaunchOpts)
        );
        for id in [
            crate::library::ids::LAUNCH_RESET,
            crate::library::ids::LAUNCH_SAVE,
        ] {
            state.update(Msg::Pointer { id, click: true });
        }
        assert_eq!(state.screen(), crate::state::Screen::Advanced);
        assert_eq!(
            row(&state, ids::ADV_JVM_ARGS).kind,
            Kind::Option {
                value: OptionValue::Fixed(t(Lang::Pl, Str::Nothing).into()),
                restore: false
            }
        );
    }

    /// Which rows the list shows: whole ones, the kept row among them, as few moves as that
    /// takes, and a last page as full as the others.
    #[test]
    fn the_list_shows_whole_rows_around_the_kept_one() {
        let even = [px(40.0); 10];
        let gap = px(4.0);
        // Five rows and four gaps are 216 px; six would need 260.
        for room in [216.0, 230.0, 259.0] {
            let room = px(room);
            assert_eq!(window(&even, gap, room, 0, Some(0)), (0, 5));
            assert_eq!(window(&even, gap, room, 0, Some(4)), (0, 5));
            // One row further down moves the list by one row.
            assert_eq!(window(&even, gap, room, 0, Some(5)), (1, 5));
            assert_eq!(window(&even, gap, room, 1, Some(9)), (5, 5));
            // Opened on the last row.
            assert_eq!(window(&even, gap, room, 0, Some(9)), (5, 5));
            // Up again: the list stays until the kept row leaves it, then moves by one.
            assert_eq!(window(&even, gap, room, 5, Some(5)), (5, 5));
            assert_eq!(window(&even, gap, room, 5, Some(4)), (4, 5));
            // Nothing to keep (the mouse wheel, or the focus on "Wstecz"): it stays, but
            // never past its last page.
            assert_eq!(window(&even, gap, room, 3, None), (3, 5));
            assert_eq!(window(&even, gap, room, 9, None), (5, 5));
        }
        assert_eq!(window(&even, gap, px(260.0), 0, Some(9)), (4, 6));
        // Everything fits: all of it, from the top, wherever it stood.
        assert_eq!(window(&even, gap, px(1000.0), 7, Some(2)), (0, 10));
        // A room lower than one row still shows the kept one.
        assert_eq!(window(&even, gap, px(10.0), 0, Some(3)), (3, 1));
        assert_eq!(window(&[], gap, px(100.0), 0, None), (0, 0));

        // Uneven rows (a long list of arguments): still whole rows only.
        let mut uneven = [px(40.0); 10];
        uneven[8] = px(150.0);
        let room = px(216.0);
        assert_eq!(window(&uneven, gap, room, 0, Some(7)), (3, 5));
        // 40 + 4 + 150 = 194 fit; a third row would not.
        assert_eq!(window(&uneven, gap, room, 3, Some(8)), (7, 2));
        assert_eq!(window(&uneven, gap, room, 7, Some(9)), (8, 2));
        assert_eq!(window(&uneven, gap, room, 8, Some(7)), (7, 2));
    }

    /// The wheel moves the list by whole rows and lets go of the focus; the keyboard takes
    /// it back.
    #[test]
    fn the_wheel_moves_the_list_by_whole_rows() {
        use gpui::{ScrollDelta, point};
        let wheel = |delta| ScrollEvent {
            delta,
            ..ScrollEvent::default()
        };
        let lines = |y: f32| wheel(ScrollDelta::Lines(point(0.0, y)));
        let pixels = |y: f32| wheel(ScrollDelta::Pixels(point(px(0.0), px(y))));
        let rem = px(16.0);
        let view = ListView::default();
        assert!(view.follow.get());
        assert!(!view.wheel(&lines(1.0), rem, 10), "already at the top");
        assert!(
            view.follow.get(),
            "nothing moved: the focus is still followed"
        );
        assert!(view.wheel(&lines(-1.0), rem, 10));
        assert!(view.wheel(&lines(-3.0), rem, 10), "one row a notch");
        assert_eq!(view.first.get(), 2);
        assert!(!view.follow.get());
        assert!(view.wheel(&lines(1.0), rem, 10));
        assert_eq!(view.first.get(), 1);
        // A touchpad: 48 px (three rem) a row.
        assert!(!view.wheel(&pixels(-30.0), rem, 10));
        assert!(view.wheel(&pixels(-30.0), rem, 10));
        assert_eq!(view.first.get(), 2);
        view.follow();
        assert!(view.follow.get());
        view.reset();
        assert_eq!(view.first.get(), 0);
    }

    #[test]
    fn work_in_progress_is_said_on_its_row() {
        let state = reach("advanced-java-checking", Lang::Pl);
        assert_eq!(
            row(&state, ids::ADV_JAVA).text.help.as_deref(),
            Some("Pobieranie Javy – 12\u{a0}z\u{a0}80\u{a0}plików")
        );
        let mut state = reach("advanced-java", Lang::Pl);
        state.update(Msg::Nav(crate::input::NavInput::Accept));
        assert_eq!(
            row(&state, ids::ADV_JAVA).text.help.as_deref(),
            Some(t(Lang::Pl, Str::AdvJavaChecking))
        );
        let state = reach("advanced-repairing", Lang::Pl);
        assert_eq!(
            row(&state, ids::ADV_REPAIR).text.help.as_deref(),
            Some(
                "Pobieranie bibliotek – 1840\u{a0}z\u{a0}4213\u{a0}plików (krok\u{a0}2\u{a0}z\u{a0}5)"
            )
        );
        // Done: the row says how it ended, until the screen is left.
        for (name, id, how) in [
            ("advanced-repaired", ids::ADV_REPAIR, Str::RepairDone),
            ("advanced-java-current", ids::ADV_JAVA, Str::JavaCurrent),
            (
                "advanced-versions-restored",
                ids::ADV_VERSION,
                Str::VersionsRestored,
            ),
        ] {
            for lang in [Lang::Pl, Lang::En] {
                let mut state = reach(name, lang);
                assert_eq!(state.toast, None, "{name}");
                assert_eq!(row(&state, id).text.help.as_deref(), Some(t(lang, how)));
                state.update(Msg::Nav(crate::input::NavInput::Back));
                state.update(Msg::Nav(crate::input::NavInput::Accept));
                assert_eq!(state.screen(), crate::state::Screen::Advanced, "{name}");
                assert_ne!(row(&state, id).text.help.as_deref(), Some(t(lang, how)));
            }
        }
    }

    #[test]
    fn the_version_row_offers_its_reset_only_when_needed() {
        for lang in [Lang::Pl, Lang::En] {
            let state = reach("advanced-version", lang);
            let version = row(&state, ids::ADV_VERSION);
            assert_eq!(
                version.text.help.as_deref(),
                Some(t(lang, Str::AdvVersionHelp))
            );
            assert!(matches!(version.kind, Kind::Option { restore: false, .. }));

            let state = reach("advanced-version-reset", lang);
            let version = row(&state, ids::ADV_VERSION);
            assert_eq!(
                version.text.help.as_deref(),
                Some(t(lang, Str::AdvVersionReset))
            );
            assert!(matches!(version.kind, Kind::Option { restore: true, .. }));
        }
    }
}
