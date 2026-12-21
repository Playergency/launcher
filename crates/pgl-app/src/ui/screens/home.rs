//! Home: the one screen everybody sees every time, so it is the launcher's showcase.
//!
//! On the left, over the night sky: the Java tile and the two buttons (the frame's header
//! carries the Playergency lettering on this screen). The tile says in words what A does (play, update and play, install and play, sign
//! in), what it will start (game and loader versions) and how things stand; while the game is
//! being installed it shows the phase, the step and the bar instead. On the right: the castle
//! of playergency.com's home page, pixel for pixel.
//!
//! Every text sits on a token fill: the tile and the buttons bring their own, and the page
//! under the whole column is solid; the picture fades in to the right of it, so nothing in
//! the column ever cuts through something drawn in the picture.

use std::sync::Arc;

use std::time::Duration;

use gpui::{Animation, AnimationExt as _, AnyElement, IntoElement as _, pulsating_between};
use gpui::{
    Div, InteractiveElement as _, ParentElement as _, Pixels, RenderImage, SharedString, Size,
    Stateful, Styled as _, div, img, linear_color_stop, linear_gradient, rems, rgb, rgba,
};

use crate::backend::{BackendEvent, Failure, InstalledFor, JavaTile, Origin, PlayerSummary};
use crate::focus::FocusId;
use crate::i18n::{self, Str, t};
use crate::input::{Dir, NavInput};
use crate::settings::AppSettings;
use crate::state::{AppState, Hero, Msg, Work};
use crate::theme::{self, TextStyleExt as _, Tone, space};
use crate::ui::widgets::{self, Icon};

/// The width of the Java tile and of the column it heads, in rem.
pub const HERO_REM: f32 = 38.0;
// Wide enough for the longest progress line with its step.
const _: () = assert!(HERO_REM >= widgets::TILE_PROGRESS_MIN_REM);

/// From the body's left edge, how far the page is solid under the column, and over how much
/// more the picture fades in (both in rem). The page is solid under the whole column: the
/// tile's edge never lies across the picture, where its corner cut a torch in half.
pub const SOLID_REM: f32 = HERO_REM;
const FADE_REM: f32 = 4.0;
/// The height of the progress bar, and of the gap above it, in rem (`widgets::progress`).
const BAR_REM: f32 = 0.5;
/// One breath of the icon while the tile waits for an answer (checking, starting).
const WAIT_PULSE: Duration = Duration::from_millis(1400);
/// How much of the picture's height its top edge takes to fade into the page.
const TOP_FADE: f32 = 0.15;

/// Debug selectors of Home's parts. The tile's own parts are its selector plus `-cta`,
/// `-summary`, `-hint`, `-label` and `-step`.
pub const ART: &str = "home-art";
/// The part of the picture that is on screen, and the fade at its top.
pub const ART_FRAME: &str = "home-art-frame";
pub const ART_FADE: &str = "home-art-fade";
pub const WHO: &str = "home-who";
/// The debug selector of the face on Graj's account button.
pub const ACCOUNT_FACE: &str = "home-account-face";
pub const COLUMN: &str = "home-column";
/// Where a short message stands on Home: under the column, as wide as it.
pub const BELOW: &str = "home-below";
/// The offer of a report after a game that ended with an error ([`report_offer`]).
pub const REPORT_OFFER: &str = "home-report-offer";
/// The Steam hint with „Nie pokazuj więcej” ([`steam_hint`]).
pub const STEAM_HINT: &str = "home-steam-hint";
/// The room between the line that says who is signed in and a message under it, in quarter
/// rems (`theme::space`).
pub const BELOW_GAP: u8 = 4;

/// The third line of the tile.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Nothing to say yet.
    Empty,
    /// How things stand, in a sentence.
    Hint(String),
    /// At work: what is being done (with this phase's files, where it has any), which step
    /// that is (`None` for a job of one step: a Java update), and how full the current step
    /// is: the share of those same files. `None` while there is nothing to measure (no file
    /// yet, or a step without files): that step's part of the bar then only shows that work
    /// goes on. `steps` is the step's place and the number of steps: the bar has one part
    /// per step, so it shows the whole job.
    Working {
        label: String,
        step: Option<String>,
        fraction: Option<f32>,
        steps: (usize, usize),
    },
}

/// Everything the Java tile says.
#[derive(Debug, Clone, PartialEq)]
pub struct HeroText {
    pub icon: Icon,
    /// The icon's colour.
    pub tone: u32,
    /// The icon breathes: the tile is waiting for an answer.
    pub waiting: bool,
    /// Nothing on the tile moves (a scenario demo's frozen clock, for the rig's shots).
    pub still: bool,
    /// What A does, or what is going on.
    pub cta: &'static str,
    /// What Play starts (`Minecraft 26.3 · Fabric 0.20.1`); empty until it is known.
    pub summary: String,
    /// The parts of `summary` in a colour of their own: „Najnowsza” in the OK green, offline play in amber.
    pub summary_tones: Vec<(std::ops::Range<usize>, Tone)>,
    pub status: Status,
}

/// The tile's texts for the state as it stands.
pub fn hero_text(state: &AppState) -> HeroText {
    let lang = state.lang;
    let hint = |s: Str| Status::Hint(t(lang, s).to_string());
    let hero = state.hero();
    let (icon, tone, cta, status) = match hero {
        Hero::Checking => (Icon::Dots, theme::MUTED, Str::TileChecking, Status::Empty),
        Hero::NoGame => (
            Icon::Play,
            theme::INK,
            Str::CtaNoGame,
            hint(Str::HintNoGame),
        ),
        Hero::SignIn => (
            Icon::Person,
            theme::INK,
            Str::CtaSignIn,
            hint(Str::HintSignIn),
        ),
        Hero::Install => (
            Icon::Download,
            theme::INK,
            Str::CtaInstall,
            hint(Str::HintInstall),
        ),
        // Which update, when the install on disk says what it is for: "26.2 → 26.3".
        Hero::Update => (
            Icon::Download,
            theme::INK,
            Str::CtaUpdate,
            Status::Hint(update_hint(state)),
        ),
        Hero::Repair => (
            Icon::Download,
            theme::INK,
            Str::CtaRepair,
            hint(Str::HintRepair),
        ),
        // Once the game has run here, when: the state a returning player looks for.
        Hero::Play => (
            Icon::Play,
            theme::INK,
            Str::Play,
            match state.last_played {
                Some(days) => Status::Hint(i18n::last_played(lang, days)),
                None => hint(Str::HintReady),
            },
        ),
        // The last game ended with an error: the action in the title, as in every other
        // state, and what happened under it, in the warning colour, which is not the focus
        // colour and stays when the focus leaves. The report has its own offer under the
        // column.
        Hero::Crashed(code) => (
            Icon::Warning,
            theme::WARM,
            Str::PlayAgain,
            Status::Hint(i18n::crash_hint(lang, code)),
        ),
        // The play mark, breathing: what is starting, not a "more" menu. Under it a job of
        // one step with nothing to measure: the bar that shows work goes on, so the tile
        // does not look frozen in a still picture either.
        Hero::Starting => (
            Icon::Play,
            theme::MUTED,
            Str::TileStarting,
            Status::Working {
                label: t(lang, Str::HintStarting).to_string(),
                step: None,
                fraction: None,
                steps: (0, 1),
            },
        ),
        // A job of its own, one step long: no step counter. An install that follows counts
        // its own five.
        Hero::UpdatingJava(p) => (
            Icon::Download,
            theme::MUTED,
            Str::TileUpdatingJava,
            Status::Working {
                label: i18n::progress_line_label_only(lang, &p),
                step: None,
                fraction: i18n::progress_fraction(&p),
                steps: (0, 1),
            },
        ),
        Hero::Installing(p) => (
            Icon::Download,
            theme::MUTED,
            match state.work() {
                Work::Install => Str::TileInstalling,
                Work::Update => Str::TileUpdating,
                Work::Repair => Str::TileRepairing,
            },
            Status::Working {
                label: i18n::progress_line_label_only(lang, &p),
                step: Some(i18n::progress_step(lang, &p)),
                fraction: i18n::progress_fraction(&p),
                steps: i18n::progress_steps(&p),
            },
        ),
        // The game process is up, its window not yet: the same travelling bar as a start, so
        // the tile never says "running" over an empty screen.
        // A stop was asked for (up to `STOP_GAME_GRACE`): the tile says so, whether the window was
        // up or not, and no longer offers to end the game.
        Hero::Launching | Hero::Running if state.stopping => (
            Icon::Play,
            theme::MUTED,
            Str::TileStopping,
            // The title says it; the bar alone moves under it (audit item 18: „Kończenie gry” over „Gra się zamyka…”).
            Status::Working {
                label: String::new(),
                step: None,
                fraction: None,
                steps: (0, 1),
            },
        ),
        Hero::Launching => (
            Icon::Play,
            theme::MUTED,
            Str::TileLaunching,
            Status::Working {
                label: t(lang, Str::HintLaunching).to_string(),
                step: None,
                fraction: None,
                steps: (0, 1),
            },
        ),
        Hero::Running => (
            Icon::Play,
            theme::LIVE,
            Str::TileRunning,
            hint(Str::HintRunning),
        ),
    };
    HeroText {
        icon,
        tone,
        // A scenario demo's frozen clock holds the pulse still too, so the rig's shot can be.
        waiting: (matches!(hero, Hero::Checking | Hero::Starting | Hero::Launching)
            || (state.stopping && hero == Hero::Running))
            && state.frozen_now.is_none(),
        still: state.frozen_now.is_some(),
        cta: t(lang, cta),
        summary: summary(state),
        summary_tones: summary_rich(state).tones,
        status,
    }
}

/// What the waiting update is, from the versions the install on disk is for and the ones the
/// instance names now; the plain sentence while either is not known.
fn update_hint(state: &AppState) -> String {
    let from = match &state.java {
        Some(JavaTile::UpdateAvailable { from: Some(from) }) => {
            Some((from.minecraft.as_str(), from.fabric_loader.as_deref()))
        }
        _ => None,
    };
    match &state.instance {
        // The backend leaves out the install's loader version when it was another loader's (Fabric to Quilt).
        Some((config, ..)) => i18n::update_hint_as(
            state.lang,
            config.loader.name(),
            from,
            (&config.minecraft, config.fabric_loader.as_deref()),
        ),
        None => t(state.lang, Str::HintUpdate).to_string(),
    }
}

/// What Play starts: the game's name (a ready pack's title, an own pack's
/// name, „Moja gra”) and its Minecraft version, never the loader's (the tile truncates the line
/// with an ellipsis when it is too long).
fn summary(state: &AppState) -> String {
    summary_rich(state).text
}

/// [`summary`] in parts, each in its tone.
fn summary_rich(state: &AppState) -> widgets::Rich {
    // No game at all: nothing to name (a version still known from a removed game would mislead).
    if state.hero() == Hero::NoGame {
        return widgets::Rich::new();
    }
    // Narrow offline play: what the game can do now, from the start to the game's end. In amber: not the usual way.
    if state.offline_play {
        return widgets::Rich::new().push(t(state.lang, Str::OfflinePlay), Tone::Warn);
    }
    // A ready pack's game (or the player's copy of one) shows its pack's version, the newest, marked „Najnowsza” –
    // the target while its move is pending (Home said 26.3 until Play).
    let shown = (state.library.instance_of(&state.home_target))
        .filter(|i| state.library.followed_pack(i).is_some())
        .map(|i| state.library.game_version(i));
    let (version, latest) = match (&state.instance, shown) {
        (_, Some(v)) if v.latest => (i18n::game_summary(&v.minecraft, None), true),
        (Some((config, ..)), _) => (i18n::game_summary(&config.minecraft, None), false),
        (None, _) => (String::new(), false),
    };
    let name = (state.library.instance_of(&state.home_target))
        .map(|i| i.name.get(state.lang).to_string())
        .or_else(|| state.target_title());
    let mut out = widgets::Rich::new();
    if let Some(name) = name {
        out = out.then(name, Tone::Plain);
    }
    if !version.is_empty() {
        out = out.then(version, Tone::Plain);
    }
    if latest {
        out = out.then(t(state.lang, Str::LibLatest), Tone::Ok);
    }
    out
}

/// Who is signed in, for the line under the buttons. Nothing until the backend has said: "not
/// signed in" would be a guess.
pub fn who(state: &AppState) -> String {
    who_rich(state).text
}

/// [`who`] in its tone: nobody signed in in amber (Play asks for a sign-in first).
pub fn who_rich(state: &AppState) -> widgets::Rich {
    match state.accounts.first() {
        Some(player) => i18n::logged_in_as(state.lang, &player.name).into(),
        None if state.hero() == Hero::Checking => widgets::Rich::new(),
        None => widgets::Rich::new().push(t(state.lang, Str::NotSignedIn), Tone::Warn),
    }
}

/// How the tile is drawn, from whether it has the focus and whether A does anything on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The primary action at rest: its own tinted fill inside the neutral outline every
    /// resting control has. Its size and title make it the main thing on the screen; the
    /// focus ring on a small button is then the only red box.
    Primary,
    /// Focused, and A starts something: the focus ring.
    Focused,
    /// Focused, but at work (or the game runs): a neutral ring. The focus is here; the
    /// colour that invites a press is not.
    Inert,
    /// Not focused and at work: a quiet panel, as the small buttons are.
    Quiet,
}

impl Look {
    pub fn of(focused: bool, acts: bool) -> Look {
        match (focused, acts) {
            (true, true) => Look::Focused,
            (true, false) => Look::Inert,
            (false, true) => Look::Primary,
            (false, false) => Look::Quiet,
        }
    }

    /// The tile's fill and its outline.
    pub const fn colours(self) -> (u32, u32) {
        match self {
            Look::Primary => (theme::PRIMARY, theme::CONTROL_LINE),
            Look::Focused => (theme::FOCUS, theme::BRAND_HI),
            Look::Inert => (theme::PRIMARY, theme::FOCUS_INERT),
            Look::Quiet => (theme::RAISE, theme::CONTROL_LINE),
        }
    }
}

/// One line of the tile: as tall as a line of `style` whether or not it holds anything, so
/// the tile is the same size in every state.
fn line(style: theme::TextStyle) -> Div {
    div()
        .h(rems(style.size * style.line))
        .text(style)
        .text_color(rgb(theme::MUTED))
}

/// The Java tile. `acts` is whether A does anything on it now (`AppState::accepts`): a tile
/// that is busy does not show the hand, and does not wear the focus colour ([`Look`]).
pub fn hero(id: FocusId, focused: bool, acts: bool, text: HeroText) -> Stateful<Div> {
    let look = Look::of(focused, acts);
    let (fill, outline) = look.colours();
    let name = |part: &'static str| move || format!("{}-{part}", widgets::selector(id));
    let spoken = match &text.status {
        Status::Empty => format!("{}. {}", text.cta, text.summary),
        Status::Hint(hint) => format!("{}. {} {hint}", text.cta, text.summary),
        Status::Working {
            label,
            step: Some(step),
            ..
        } => format!("{}: {label} ({step})", text.cta),
        Status::Working { label, .. } if label.is_empty() => text.cta.to_string(),
        Status::Working { label, .. } => format!("{}: {label}", text.cta),
    };
    let (status, bar) = match text.status {
        Status::Empty => (line(theme::BODY), None),
        Status::Hint(hint) => (
            line(theme::BODY).child(
                div()
                    .debug_selector(name("hint"))
                    .truncate()
                    .child(SharedString::from(hint)),
            ),
            None,
        ),
        Status::Working {
            label,
            step,
            fraction,
            steps: (current, count),
        } => (
            line(theme::BODY).child(widgets::progress_line(
                id,
                label.into(),
                step.map(SharedString::from),
            )),
            Some(widgets::progress_steps(
                current, count, fraction, text.still,
            )),
        ),
    };
    let icon = widgets::icon_of(text.icon, text.tone, space(10));
    let icon: AnyElement = if text.waiting {
        // Slow and small: it says "still at it" without pulling the eye.
        icon.with_animation(
            "home-waiting",
            Animation::new(WAIT_PULSE)
                .repeat()
                .with_easing(pulsating_between(0.35, 1.0)),
            |icon, breath| icon.opacity(breath),
        )
        .into_any_element()
    } else {
        icon.into_any_element()
    };
    // The border keeps its width in every look, so nothing moves when the look changes.
    // The ring (coral, or neutral at work) is drawn in the look's own outline colour.
    let ringed = matches!(look, Look::Focused | Look::Inert);
    let tile = widgets::control(id, false, spoken.into())
        .bg(rgb(fill))
        .border_color(rgb(outline))
        .children(ringed.then(|| widgets::focus_ring(outline)));
    let tile = if acts { tile } else { tile.cursor_default() };
    tile.flex()
        .flex_col()
        .gap(space(4))
        .p(space(6))
        .child(
            div().flex().items_center().gap(space(4)).child(icon).child(
                // Two lines tall whether or not the second is there; the action alone
                // sits in the middle, beside the icon.
                div()
                    .flex_1()
                    .min_w_0()
                    .h(rems(
                        theme::TITLE.size * theme::TITLE.line + theme::BODY.size * theme::BODY.line,
                    ))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        div()
                            .debug_selector(name("cta"))
                            .text(theme::TITLE)
                            .truncate()
                            .child(text.cta),
                    )
                    .children((!text.summary.is_empty()).then(|| {
                        line(theme::BODY).child(
                            widgets::rich_text(
                                widgets::Rich {
                                    text: text.summary,
                                    tones: text.summary_tones,
                                },
                                theme::MUTED,
                                true,
                            )
                            .debug_selector(name("summary"))
                            .truncate(),
                        )
                    })),
            ),
        )
        .child(
            // As tall as the line, the gap and the bar together in every state, so the tile
            // never changes size, and the line is in the same place with or without the bar.
            div()
                .h(rems(theme::BODY.size * theme::BODY.line + 2.0 * BAR_REM))
                .flex()
                .flex_col()
                .gap(rems(BAR_REM))
                .child(status)
                .children(bar),
        )
}

/// The castle, enlarged for this window, and the size to draw it at so that one of its pixels
/// is a whole number of device pixels (`brand::castle`).
#[derive(Clone)]
pub struct Art {
    pub image: Arc<RenderImage>,
    pub size: Size<Pixels>,
}

/// The picture at the body's bottom right, fading into the page at its top and towards the
/// column on the left. Where it is taller than the body its top (plain sky) is cut, and the
/// fade starts at the body's top edge, not at the picture's: there is never a seam.
fn backdrop(art: Art, solid_rem: f32) -> Div {
    let Size { width, height } = art.size;
    let clear = rgba(theme::BG << 8);
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(
            // The part of the picture that is on screen: as tall as the picture, or the body.
            div()
                .debug_selector(|| ART_FRAME.into())
                .absolute()
                .right_0()
                .bottom_0()
                .w(width)
                .h(height)
                .max_w_full()
                .max_h_full()
                .overflow_hidden()
                .child(
                    img(art.image)
                        .debug_selector(|| ART.into())
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .w(width)
                        .h(height),
                )
                .child(
                    div()
                        .debug_selector(|| ART_FADE.into())
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(height * TOP_FADE)
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(rgb(theme::BG), 0.),
                            linear_color_stop(clear, 1.),
                        )),
                ),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(rems(solid_rem + FADE_REM))
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(rgb(theme::BG), solid_rem / (solid_rem + FADE_REM)),
                    linear_color_stop(clear, 1.),
                )),
        )
}

/// What stands under the column after a game that ended with an error: why a report is worth
/// saving, and `button` ("Zapisz raport"), which does it in one press. Once it is written
/// (`saved`, the file's name), where it went (the logs folder), and the button says so ("Raport zapisany"); the
/// diagnostics screen it opens then shows the whole path.
/// `why`: what the game's log said (Fabric's refusal of the mods), told instead of the generic line.
pub fn report_offer(
    lang: i18n::Lang,
    saved: Option<&str>,
    why: Option<&str>,
    button: Stateful<Div>,
) -> Div {
    let text = match (saved, why) {
        (Some(file), _) => i18n::report_saved_as(lang, file),
        (None, Some(note)) => note.to_string(),
        (None, None) => t(lang, Str::ReportOffer).to_string(),
    };
    widgets::notice(widgets::Notice::Info, text)
        .debug_selector(|| REPORT_OFFER.into())
        .items_center()
        .child(button)
}

/// Home's Steam hint with „Nie pokazuj więcej” (batch 2), laid out as the report offer.
pub fn steam_hint(text: String, hide: Stateful<Div>) -> Div {
    widgets::notice(widgets::Notice::Info, text)
        .debug_selector(|| STEAM_HINT.into())
        .items_center()
        .child(hide)
}

/// Home's body: the column over the picture. `tile` and the `buttons` under it (Konto, Ustawienia, Wyjdź) come
/// with their mouse handlers attached. `below` is a short message (a toast, or the offer of
/// a report): it hangs under the column, as wide as the column whatever it says, so it stays
/// on the solid page and moves nothing above it.
#[allow(clippy::too_many_arguments)] // Home's parts, each drawn by the shell.
pub fn body(
    art: Option<Art>,
    tile: Stateful<Div>,
    buttons: [Stateful<Div>; 3],
    who: widgets::Rich,
    pad: Option<Stateful<Div>>,
    slider: Option<Div>,
    below: Option<Div>,
) -> Div {
    // A message stands in the slider's place while it is shown (the slider's cards are no focus
    // row then, `AppState::rows_for`): the column has no room under it on a 16:9 screen.
    let below = below.map(|message| {
        div()
            .debug_selector(|| BELOW.into())
            .w(rems(HERO_REM))
            .max_w_full()
            .child(message.w_full())
    });
    let slider = if below.is_some() { None } else { slider };
    let column = div()
        .debug_selector(|| COLUMN.into())
        .relative()
        .flex()
        .flex_col()
        .items_start()
        .gap(space(6))
        .w(rems(HERO_REM))
        .max_w_full()
        .child(tile.w_full())
        .child(div().flex().items_center().gap(space(4)).children(buttons))
        // The signed-in line, and at its right end Graj's „Sterowanie padem” (as low as the line, so the
        // column keeps its height).
        .child(
            div()
                .w_full()
                .h(rems(theme::CAPTION.size * theme::CAPTION.line))
                .flex()
                .items_center()
                .justify_between()
                .gap(space(4))
                .child(
                    div()
                        .debug_selector(|| WHO.into())
                        .min_w_0()
                        .truncate()
                        .text(theme::CAPTION)
                        .child(widgets::rich_text(who, theme::MUTED, true)),
                )
                .children(pad.map(|p| p.flex_none())),
        )
        // The installed games' slider, its place kept while it has no card.
        .child(
            div()
                .h(rems(SLIDER_HIGH_REM))
                .flex_none()
                .children(slider)
                .children(below),
        );
    stage(art, column)
}

/// The height of Home's tile, in rem: its outline, its padding, the action's two lines, the
/// gap and the status line with its bar. The same in every state (`hero`).
pub const TILE_HIGH_REM: f32 = 2.0 * 0.25
    + 2.0 * 1.5
    + (theme::TITLE.size * theme::TITLE.line + theme::BODY.size * theme::BODY.line)
    + 1.0
    + (theme::BODY.size * theme::BODY.line + 2.0 * BAR_REM);
/// A button's height, in rem (`widgets::button`): its label line, padding and outline.
const BUTTON_HIGH_REM: f32 = theme::LABEL.size * theme::LABEL.line + 2.0 * 0.5 + 2.0 * 0.25;
/// The height of Home's column, in rem: the tile, its buttons and the signed-in line, with
/// the gaps between them. [`stage`] centres a box of this height in the body.
pub const COLUMN_HIGH_REM: f32 = TILE_HIGH_REM
    + 1.5
    + BUTTON_HIGH_REM
    + 1.5
    + theme::CAPTION.size * theme::CAPTION.line
    + 1.5
    + SLIDER_HIGH_REM;
/// The height of Home's packs slider, in rem: a card's outline and padding, its picture
/// (`SLIDE_PICTURE_REM`), the gap, its title line and the line under it (the version beside the
/// Graj pill: a caption line and the pill's outline).
pub const SLIDER_HIGH_REM: f32 = 2.0 * 0.25
    + 2.0 * 0.5
    + SLIDE_PICTURE_REM
    + 0.25
    + theme::LABEL.size * theme::LABEL.line
    + theme::CAPTION.size * theme::CAPTION.line
    + 2.0 * 0.125
    + 0.1;
/// The height of a slider card's picture, in rem: lower than before the card had a title and a
/// version line (6.5), so Home's column still fits a 16:9 window's 45 rem.
pub const SLIDE_PICTURE_REM: f32 = 5.6;

/// The debug selector of [`stage`]'s box and of a card's place in it ([`card_column`]).
pub const STAGE: &str = "home-stage";
pub const CARD_SLOT: &str = "home-card-slot";

thread_local! {
    /// How tall the last stage's column was drawn, in px: a column taller than Home's (Konto with two accounts, a
    /// message under the sign-in card) makes the body's net that tall ([`column_high_px`]).
    static COLUMN_PX: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// The height of the column of the stage drawn last, in px (0 before the first).
pub fn column_high_px() -> f32 {
    COLUMN_PX.with(std::cell::Cell::get)
}

/// Forgets the column measured last: a new screen measures its own (until then the body is laid out for Home's).
pub fn forget_column_high() {
    COLUMN_PX.with(|c| c.set(0.0));
}

/// Records the column's drawn height; a new one draws the window again, so the net follows at once.
fn column_mark() -> impl gpui::IntoElement {
    gpui::canvas(
        |b, window, _| {
            let h = b.size.height.as_f32();
            if (COLUMN_PX.with(std::cell::Cell::get) - h).abs() > 0.5 {
                COLUMN_PX.with(|c| c.set(h));
                // Not `refresh`: GPUI drops it while drawing.
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Home's composition, for Home and for every screen that is one card and its buttons (the
/// sign-in screen's states, Konto, the screen shown when the launcher cannot run): the
/// castle on the right (`art`, when the screen shows it), and on the left `column`, from the
/// body's top, as every other page starts (a tall window centred it under an empty band, 940×1030, test.7). So the
/// card stands where Home's tile stands, at every size, and its buttons where Home's buttons stand.
pub fn stage(art: Option<Art>, column: Div) -> Div {
    stage_beside(art, SOLID_REM, column)
}

/// [`stage`] for a column wider than Home's: the page is solid under `solid_rem` from the
/// body's left edge, and the picture fades in to the right of that, so the column's text
/// never lies across it.
pub fn stage_beside(art: Option<Art>, solid_rem: f32, column: Div) -> Div {
    stage_box(art, solid_rem, column, false)
}

/// [`stage_beside`] for a column that may get much taller than Home's (the sign-in code over its lines in a narrow
/// window): its box grows to it, so it is not centred past the body's foot.
pub fn stage_beside_growing(art: Option<Art>, solid_rem: f32, column: Div) -> Div {
    stage_box(art, solid_rem, column, true)
}

fn stage_box(art: Option<Art>, solid_rem: f32, column: Div, grows: bool) -> Div {
    // From the body's top; in a shorter body it gives way from below, what it shows still from its top.
    let stage = div()
        .debug_selector(|| STAGE.into())
        .flex_shrink(1.0)
        .min_h_0()
        .h(rems(COLUMN_HIGH_REM));
    let stage = if grows {
        stage.min_h(gpui::px(column_high_px()))
    } else {
        stage
    };
    div()
        .relative()
        .size_full()
        .children(art.map(|art| backdrop(art, solid_rem)))
        .child(
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .child(stage.child(column.child(column_mark()))),
        )
}

/// [`stage_beside`] for a column that may be taller than Home's (Konto's list, Profil, Steam's card): from the
/// body's top like every stage, its box as tall as the column (the body scrolls past a short window's foot).
pub fn stage_rising(art: Option<Art>, solid_rem: f32, column: Div) -> Div {
    div()
        .relative()
        .size_full()
        .children(art.map(|art| backdrop(art, solid_rem)))
        .child(
            div().relative().size_full().flex().flex_col().child(
                div()
                    .debug_selector(|| STAGE.into())
                    .flex_none()
                    .child(column.child(column_mark())),
            ),
        )
}

/// The column of a card screen. The anchor is Home's tile: `card` starts at the tile's top
/// left corner and is as wide as the tile; it is as tall as what it says, and `buttons`
/// follow under it at the gap Home's buttons keep. `wide_rem` is for content wider than the
/// tile (the sign-in code beside its QR code): the column is that wide instead, and the
/// screen's picture starts further right ([`stage_beside`]).
pub fn card_column(card: AnyElement, buttons: Vec<Stateful<Div>>, wide_rem: Option<f32>) -> Div {
    card_column_spaced(card, buttons, wide_rem, space(6), space(4))
}

/// [`card_column`] with its own gaps: `under` between the card and the buttons, `between` between the buttons (a
/// narrow window's first start packs them closer).
pub fn card_column_spaced(
    card: AnyElement,
    buttons: Vec<Stateful<Div>>,
    wide_rem: Option<f32>,
    under: gpui::Rems,
    between: gpui::Rems,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(under)
        .w(rems(wide_rem.unwrap_or(HERO_REM)))
        .max_w_full()
        .child(
            div()
                .debug_selector(|| CARD_SLOT.into())
                .flex_none()
                .w_full()
                .child(card),
        )
        // Buttons wider together than the column (a narrow window, a long language) go on to a next line, whole.
        .child(
            div()
                .max_w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(between)
                .children(buttons),
        )
}

/// Home signed in, installed and never played: what [`showcase`]'s steps start from. Its game is on the Minecraft
/// our server and packs are on, as the published Play-screen pictures show it (shots2641).
pub fn showcase_base(settings: &AppSettings) -> AppState {
    let mut state = AppState::new(settings);
    let config = pgl_core::InstanceConfig {
        fabric_loader: Some("0.20.1".into()),
        ..pgl_core::InstanceConfig::new("main", "26.4.1")
    };
    let host = pgl_core::HostInfo::from_sources(|_| None, |_| None, |_| None);
    for event in [
        BackendEvent::Accounts(vec![PlayerSummary {
            name: "Gracz_Demo".into(),
            uuid: "0".into(),
            needs_sign_in: false,
        }]),
        // The account's skin face, Xbox name and editions, as a sign-in leaves them.
        BackendEvent::AccountFaces(vec![(
            "0".into(),
            crate::backend::demo::demo_face(0x4a_2f1b),
        )]),
        BackendEvent::AccountGamertags(vec![("0".into(), "GraczDemo".into())]),
        BackendEvent::AccountEditions(vec![("0".into(), true, true)]),
        BackendEvent::Home(JavaTile::Ready {
            version: "26.4.1".into(),
        }),
        BackendEvent::Instance(config, host, None),
    ] {
        state.update(Msg::Backend(event));
    }
    state
}

/// Every state Home can be in, by name, as the messages that bring [`showcase_base`] there.
/// One list for the layout tests and for the example that holds Home still for a shot
/// (`examples/home.rs`), so a state cannot be shot without being tested, or the other way.
/// (`checking` is not in it: that is Home before any message.)
pub fn showcase() -> Vec<(&'static str, Vec<Msg>)> {
    use pgl_core::launch::LaunchWarning;
    use pgl_core::{ErrorKind, Phase, Progress};
    let event = Msg::Backend;
    let home = |tile| Msg::Backend(BackendEvent::Home(tile));
    // As core reports them: the phases that fetch files count them; checking the versions
    // and recording the install are "0 of 1".
    let installing = |phase| {
        let (done, total) = match phase {
            Phase::Metadata | Phase::Finishing => (0, 1),
            Phase::Libraries | Phase::Assets | Phase::Runtime => (1840, 4213),
        };
        Msg::Backend(BackendEvent::Progress(Progress::step(phase, done, total)))
    };
    let accept = || Msg::Nav(NavInput::Accept);
    let network = Failure {
        kind: ErrorKind::Network,
        auth: None,
        service: None,
    };
    let exited = |code| {
        vec![
            event(BackendEvent::GameStarted),
            event(BackendEvent::GameExited {
                code,
                log: "/nonexistent/game.log".into(),
            }),
            event(BackendEvent::LastPlayed(Some(0))),
        ]
    };
    vec![
        ("ready", vec![event(BackendEvent::LastPlayed(Some(1)))]),
        ("ready-first", vec![]),
        (
            "ready-long-ago",
            vec![event(BackendEvent::LastPlayed(Some(124)))],
        ),
        // The row under the tile: Konto (the accounts), Ustawienia, Wyjdź.
        ("ready-account", vec![Msg::Nav(NavInput::Move(Dir::Down))]),
        (
            "ready-settings",
            vec![
                Msg::Nav(NavInput::Move(Dir::Down)),
                Msg::Nav(NavInput::Move(Dir::Right)),
            ],
        ),
        (
            "ready-quit",
            vec![
                Msg::Nav(NavInput::Move(Dir::Down)),
                Msg::Nav(NavInput::Move(Dir::Right)),
                Msg::Nav(NavInput::Move(Dir::Right)),
            ],
        ),
        (
            // The game runs and the quit item is clicked: it says why not.
            "quit-refused",
            vec![
                event(BackendEvent::GameStarted),
                Msg::Pointer {
                    id: crate::state::ids::QUIT,
                    click: true,
                },
            ],
        ),
        (
            "signed-out",
            vec![
                event(BackendEvent::Accounts(vec![])),
                home(JavaTile::NeedsLogin),
            ],
        ),
        ("install", vec![home(JavaTile::InstallNeeded)]),
        (
            // The install on disk is for the game version before the instance's.
            "update",
            vec![home(JavaTile::UpdateAvailable {
                from: Some(InstalledFor {
                    minecraft: "26.2".into(),
                    fabric_loader: Some("0.20.1".into()),
                }),
            })],
        ),
        ("repair", vec![home(JavaTile::RepairNeeded)]),
        ("starting", vec![accept()]),
        (
            "java-update",
            vec![event(BackendEvent::JavaProgress(Progress::step(
                Phase::Runtime,
                12,
                80,
            )))],
        ),
        (
            "installing-metadata",
            vec![home(JavaTile::InstallNeeded), installing(Phase::Metadata)],
        ),
        (
            "installing-libraries",
            vec![home(JavaTile::InstallNeeded), installing(Phase::Libraries)],
        ),
        (
            "installing-assets",
            vec![home(JavaTile::InstallNeeded), installing(Phase::Assets)],
        ),
        (
            "installing-runtime",
            vec![home(JavaTile::InstallNeeded), installing(Phase::Runtime)],
        ),
        (
            "installing-finishing",
            vec![home(JavaTile::InstallNeeded), installing(Phase::Finishing)],
        ),
        (
            // At work and without the focus (it is on Ustawienia): the tile's quiet look.
            "installing-unfocused",
            vec![
                home(JavaTile::InstallNeeded),
                installing(Phase::Assets),
                Msg::Nav(NavInput::Move(Dir::Down)),
                Msg::Nav(NavInput::Move(Dir::Right)),
            ],
        ),
        (
            "updating-assets",
            vec![
                home(JavaTile::UpdateAvailable { from: None }),
                installing(Phase::Assets),
            ],
        ),
        (
            "repairing-runtime",
            vec![home(JavaTile::RepairNeeded), installing(Phase::Runtime)],
        ),
        ("running", vec![event(BackendEvent::GameStarted)]),
        (
            // A Play gone on offline, its game starting: the tile says so.
            "offline-launching",
            vec![
                accept(),
                event(BackendEvent::Offline),
                event(BackendEvent::GameStarted),
            ],
        ),
        (
            "failure",
            vec![accept(), event(BackendEvent::Failed(Origin::Play, network))],
        ),
        ("after-game", exited(Some(0))),
        ("after-crash", exited(Some(1))),
        (
            // The same, with the focus on "Zapisz raport" under the column (past „Sterowanie padem”).
            "after-crash-report",
            exited(Some(1))
                .into_iter()
                .chain([
                    Msg::Nav(NavInput::Move(Dir::Down)),
                    Msg::Nav(NavInput::Move(Dir::Down)),
                    Msg::Nav(NavInput::Move(Dir::Down)),
                ])
                .collect(),
        ),
        (
            "warning",
            vec![event(BackendEvent::Warnings(vec![
                LaunchWarning::OptionLeftOut,
            ]))],
        ),
    ]
    .into_iter()
    // Dialogs with long content over Home, opened by `settings::showcase_finish`.
    .chain(super::settings::LONG_DIALOGS.map(|name| (name, Vec::new())))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use pgl_core::{HostInfo, InstanceConfig, Phase, Progress};

    fn state(lang: Lang) -> AppState {
        let mut state = AppState::new(&AppSettings::default());
        state.lang = lang;
        state
    }

    /// Review 1.0 #21: the saved report's line says where it went (the logs folder, the diagnostics screen shows the
    /// whole path), short enough for two lines under the column (the shell's tests measure it).
    #[test]
    fn a_saved_report_says_where_it_is() {
        for lang in [Lang::Pl, Lang::En] {
            let said = i18n::report_saved_as(lang, "diagnostics-1.txt");
            assert!(
                said.contains("logs") && said.ends_with("diagnostics-1.txt"),
                "{said}"
            );
        }
    }

    fn feed(state: &mut AppState, event: BackendEvent) {
        state.update(Msg::Backend(event));
    }

    fn signed_in(lang: Lang, tile: JavaTile) -> AppState {
        let mut s = state(lang);
        feed(
            &mut s,
            BackendEvent::Accounts(vec![PlayerSummary {
                name: "Steve".into(),
                uuid: "1".into(),
                needs_sign_in: false,
            }]),
        );
        feed(&mut s, BackendEvent::Home(tile));
        let config = InstanceConfig {
            fabric_loader: Some("0.20.1".into()),
            ..InstanceConfig::new("main", "26.3")
        };
        let host = HostInfo::from_sources(|_| None, |_| None, |_| None);
        feed(&mut s, BackendEvent::Instance(config, host, None));
        s
    }

    fn ready() -> JavaTile {
        JavaTile::Ready {
            version: "26.3".into(),
        }
    }

    /// Płynne shadery's game still on 26.3 must never say 26.3 on the Graj card; it
    /// shows its pack's newest version with „Najnowsza” (the move is pending), and a game of no pack its own version.
    #[test]
    fn the_play_card_of_a_pack_game_says_its_packs_newest_version_and_latest() {
        let mut s = signed_in(Lang::Pl, ready());
        s.update(Msg::Library(crate::library::Event::Packs(Ok(
            crate::library::packs::ready().unwrap(),
        ))));
        let mut list = crate::library::fake::instances();
        list.push(crate::library::Instance {
            id: "shadery-plynne".into(),
            name: crate::library::Text::new("Płynne shadery", "Smooth shaders"),
            minecraft: "26.3".into(),
            pack: Some("shadery-plynne".into()),
            ..list[0].clone()
        });
        s.update(Msg::Library(crate::library::Event::Instances(Ok(list))));
        assert_eq!(summary(&s), "Moja gra · Minecraft\u{a0}26.3");
        s.home_target = "shadery-plynne".into();
        let newest = crate::library::packs::PACKS_MINECRAFT;
        assert_eq!(
            summary(&s),
            format!("Płynne shadery · Minecraft\u{a0}{newest} · Najnowsza")
        );
    }

    /// While a stop runs (up to five seconds) the tile says the game is closing, in both
    /// languages, before and after the window came up; it offers no second stop.
    #[test]
    fn the_tile_says_the_game_is_closing_while_a_stop_runs() {
        for window in [false, true] {
            for (lang, cta, line) in [
                // The title says it; no line under it says it again (UI polish item 18).
                (Lang::Pl, "Kończenie gry", ""),
                (Lang::En, "Ending the game", ""),
            ] {
                let mut s = signed_in(lang, ready());
                feed(&mut s, BackendEvent::GameStarted);
                if window {
                    feed(&mut s, BackendEvent::GameWindowUp);
                }
                assert!(s.can_stop());
                s.stopping = true;
                let text = hero_text(&s);
                assert_eq!(text.cta, cta);
                let Status::Working { label, .. } = text.status else {
                    panic!("working");
                };
                assert_eq!(label, line);
                assert!(!s.accepts(crate::state::ids::JAVA));
            }
        }
    }

    /// The tile names its action in words in every resting state, and what it will start.
    #[test]
    fn the_tile_says_what_a_does() {
        for (tile, pl, en) in [
            (ready(), "Graj", "Play"),
            (
                JavaTile::UpdateAvailable { from: None },
                "Zaktualizuj i\u{a0}graj",
                "Update and play",
            ),
            (
                JavaTile::InstallNeeded,
                "Zainstaluj i\u{a0}graj",
                "Install and play",
            ),
            (
                JavaTile::NeedsLogin,
                "Zaloguj się, aby grać",
                "Sign in to play",
            ),
        ] {
            for (lang, cta) in [(Lang::Pl, pl), (Lang::En, en)] {
                let text = hero_text(&signed_in(lang, tile.clone()));
                assert_eq!(text.cta, cta, "{tile:?}");
                assert_eq!(text.summary, "Minecraft\u{a0}26.3");
                assert!(matches!(&text.status, Status::Hint(h) if h.ends_with('.')));
                assert_eq!(text.tone, theme::INK);
            }
        }
        // A damaged install is put right, and says so.
        let text = hero_text(&signed_in(Lang::Pl, JavaTile::RepairNeeded));
        assert_eq!(text.cta, "Napraw i\u{a0}graj");
        assert_eq!(
            text.status,
            Status::Hint("Brakujące pliki pobiorą się przed startem gry.".into())
        );
        // Before the backend has said anything there is nothing to promise.
        let text = hero_text(&state(Lang::Pl));
        assert_eq!(
            (text.cta, text.summary.as_str(), &text.status),
            ("Sprawdzanie…", "", &Status::Empty)
        );
        // Nor is anybody "not signed in" before the backend has looked.
        assert_eq!(who(&state(Lang::Pl)), "");
        assert_eq!(
            who(&signed_in(Lang::Pl, JavaTile::NeedsLogin)),
            "Zalogowano jako Steve"
        );
        let mut nobody = state(Lang::Pl);
        feed(&mut nobody, BackendEvent::Accounts(vec![]));
        assert_eq!(who(&nobody), "Nie zalogowano");
        assert_eq!(who(&signed_in(Lang::En, ready())), "Signed in as Steve");
        // A vanilla instance names the game alone.
        let mut vanilla = signed_in(Lang::Pl, ready());
        let host = HostInfo::from_sources(|_| None, |_| None, |_| None);
        feed(
            &mut vanilla,
            BackendEvent::Instance(InstanceConfig::new("main", "26.3"), host, None),
        );
        assert_eq!(hero_text(&vanilla).summary, "Minecraft\u{a0}26.3");
    }

    #[test]
    fn installing_tile_shows_phase() {
        let mut s = signed_in(Lang::Pl, JavaTile::InstallNeeded);
        let progress = Progress {
            phase: Phase::Libraries,
            done: 12,
            total: 40,
            bytes: 0,
        };
        feed(&mut s, BackendEvent::Progress(progress));
        let text = hero_text(&s);
        assert_eq!(text.cta, "Instalowanie gry…");
        // What the work is for is said while it runs.
        for (tile, pl, en) in [
            (
                JavaTile::UpdateAvailable { from: None },
                "Aktualizowanie gry…",
                "Updating the game…",
            ),
            (
                JavaTile::RepairNeeded,
                "Naprawianie gry…",
                "Repairing the game…",
            ),
        ] {
            for (lang, cta) in [(Lang::Pl, pl), (Lang::En, en)] {
                let mut s = signed_in(lang, tile.clone());
                feed(&mut s, BackendEvent::Progress(progress));
                assert_eq!(hero_text(&s).cta, cta);
            }
        }
        assert_eq!(
            text.status,
            Status::Working {
                label: "Pobieranie bibliotek – 12\u{a0}z\u{a0}40\u{a0}plików".into(),
                step: Some("krok\u{a0}2\u{a0}z\u{a0}5".into()),
                // The current step's part of the bar is the share of the files the line
                // counts; the bar has a part for each of the five steps.
                fraction: Some(12.0 / 40.0),
                steps: (1, 5),
            }
        );
        s.lang = Lang::En;
        let Status::Working { label, step, .. } = hero_text(&s).status else {
            panic!("working");
        };
        assert_eq!(
            label,
            "Downloading libraries – 12\u{a0}of\u{a0}40\u{a0}files"
        );
        assert_eq!(step.as_deref(), Some("step\u{a0}2\u{a0}of\u{a0}5"));
        // Before a phase's first file there is nothing to measure: the bar only shows that
        // work goes on. The line still says how many files there are to fetch.
        s.lang = Lang::Pl;
        feed(
            &mut s,
            BackendEvent::Progress(Progress::step(Phase::Assets, 0, 4213)),
        );
        assert_eq!(
            hero_text(&s).status,
            Status::Working {
                label: "Pobieranie zasobów gry – 0\u{a0}z\u{a0}4213\u{a0}plików".into(),
                step: Some("krok\u{a0}3\u{a0}z\u{a0}5".into()),
                fraction: None,
                steps: (2, 5),
            }
        );
        // Recording the install is one step without files: no count.
        feed(
            &mut s,
            BackendEvent::Progress(Progress::step(Phase::Finishing, 0, 1)),
        );
        assert_eq!(
            hero_text(&s).status,
            Status::Working {
                label: "Kończenie instalacji".into(),
                step: Some("krok\u{a0}5\u{a0}z\u{a0}5".into()),
                fraction: None,
                steps: (4, 5),
            }
        );
    }

    /// A Java update shows what every other work shows: the files with their unit and a bar
    /// that is as full as the files say. It is one step long, so no step counter ("krok 1
    /// z 1" read as an unfilled template) and a bar of one part.
    #[test]
    fn a_java_update_has_a_unit_a_step_and_a_bar() {
        let mut s = signed_in(Lang::Pl, ready());
        let runtime = Progress::step(Phase::Runtime, 12, 80);
        feed(&mut s, BackendEvent::JavaProgress(runtime));
        let text = hero_text(&s);
        assert_eq!(text.cta, "Aktualizowanie Javy…");
        assert_eq!(
            text.status,
            Status::Working {
                label: "Pobieranie Javy – 12\u{a0}z\u{a0}80\u{a0}plików".into(),
                step: None,
                fraction: Some(0.15),
                steps: (0, 1),
            }
        );
        s.lang = Lang::En;
        assert_eq!(
            hero_text(&s).status,
            Status::Working {
                label: "Downloading Java – 12\u{a0}of\u{a0}80\u{a0}files".into(),
                step: None,
                fraction: Some(0.15),
                steps: (0, 1),
            }
        );
        // The install proper then counts its own five steps, from the first.
        s.lang = Lang::Pl;
        feed(
            &mut s,
            BackendEvent::Progress(Progress::step(Phase::Metadata, 0, 1)),
        );
        assert_eq!(
            hero_text(&s).status,
            Status::Working {
                label: "Sprawdzanie wersji".into(),
                step: Some("krok\u{a0}1\u{a0}z\u{a0}5".into()),
                fraction: None,
                steps: (0, 5),
            }
        );
    }

    /// The tile's four looks: the focus colour only where A starts something; at rest it is
    /// still the primary action; at work it is a neutral ring or a quiet panel.
    #[test]
    fn the_tile_wears_the_focus_colour_only_when_a_starts_something() {
        for (focused, acts, look) in [
            (true, true, Look::Focused),
            (false, true, Look::Primary),
            (true, false, Look::Inert),
            (false, false, Look::Quiet),
        ] {
            assert_eq!(Look::of(focused, acts), look);
        }
        assert_eq!(Look::Focused.colours(), (theme::FOCUS, theme::BRAND_HI));
        // Only the look that takes A has the focus colour.
        for look in [Look::Primary, Look::Inert, Look::Quiet] {
            assert_ne!(look.colours().1, theme::BRAND_HI, "{look:?}");
        }
        // At rest the tile wears the neutral outline of every resting control: the focus
        // ring on a small button is then the only red box on the screen. Its tint tells it
        // from the small buttons (`widgets::control`), and at work under the focus it is
        // neither the resting tile nor a quiet panel.
        let quiet = (theme::RAISE, theme::CONTROL_LINE);
        assert_eq!(Look::Quiet.colours(), quiet);
        assert_eq!(
            Look::Primary.colours(),
            (theme::PRIMARY, theme::CONTROL_LINE)
        );
        assert_ne!(Look::Primary.colours(), quiet);
        assert_ne!(Look::Inert.colours().1, Look::Primary.colours().1);
        // The tile as drawn takes its look's colours: the outline is what `hero` sets last.
        let id = FocusId::new("java");
        let resting = signed_in(Lang::Pl, ready());
        for (focused, acts) in [(true, true), (false, true), (true, false), (false, false)] {
            let mut tile = hero(id, focused, acts, hero_text(&resting));
            let outline = Look::of(focused, acts).colours().1;
            assert_eq!(
                tile.style().border_color,
                Some(gpui::Hsla::from(rgb(outline))),
                "{focused} {acts}"
            );
        }
    }

    /// A tile that has nothing to start does not show the hand, as an unavailable row does
    /// not.
    #[test]
    fn a_busy_tile_has_no_pointer_cursor() {
        use gpui::CursorStyle;
        let id = FocusId::new("java");
        let cursor = |acts: bool, s: &AppState| {
            let mut tile = hero(id, true, acts, hero_text(s));
            tile.style().mouse_cursor
        };
        let resting = signed_in(Lang::Pl, ready());
        assert!(resting.accepts(id));
        assert_eq!(cursor(true, &resting), Some(CursorStyle::PointingHand));
        let mut busy = resting.clone();
        feed(
            &mut busy,
            BackendEvent::Progress(Progress::step(Phase::Assets, 1, 2)),
        );
        assert!(!busy.accepts(id));
        assert_eq!(cursor(false, &busy), Some(CursorStyle::Arrow));
    }

    /// Every text the tile can show fits its line whole, in both languages, with four-digit
    /// counts: measured with the real font against the room the tile gives it.
    #[test]
    fn every_tile_text_fits_its_line() {
        use crate::ui::test_host;
        use gpui::{IntoElement as _, px, size};
        // The tile without its border and padding, and the same beside the icon.
        let inner = HERO_REM - 2.0 * (0.25 + 1.5);
        let beside_icon = inner - (2.5 + 1.0);
        let mut texts: Vec<(theme::TextStyle, String, f32)> = Vec::new();
        for lang in [Lang::Pl, Lang::En] {
            for cta in [
                Str::Play,
                Str::CtaUpdate,
                Str::CtaInstall,
                Str::CtaRepair,
                Str::TileUpdating,
                Str::TileRepairing,
                Str::CtaSignIn,
                Str::TileChecking,
                Str::TileStarting,
                Str::TileInstalling,
                Str::TileUpdatingJava,
                Str::TileLaunching,
                Str::TileRunning,
                Str::PlayAgain,
            ] {
                texts.push((theme::TITLE, t(lang, cta).to_string(), beside_icon));
            }
            for hint in [
                Str::HintReady,
                Str::HintUpdate,
                Str::HintInstall,
                Str::HintRepair,
                Str::HintSignIn,
                Str::HintStarting,
                Str::HintLaunching,
                Str::HintRunning,
            ] {
                texts.push((theme::BODY, t(lang, hint).to_string(), inner));
            }
            texts.push((theme::BODY, i18n::last_played(lang, 3650), inner));
            // An update between two snapshots, and one of the loader alone.
            let snapshots = Some(("26.3-snapshot-12", None));
            let update = i18n::update_hint(lang, snapshots, ("26.3-snapshot-13", None));
            texts.push((theme::BODY, update, inner));
            let loaders = Some(("26.3", Some("0.20.10")));
            let update = i18n::update_hint(lang, loaders, ("26.3", Some("0.20.11")));
            texts.push((theme::BODY, update, inner));
            // The largest exit code a process on Linux reports.
            texts.push((theme::BODY, i18n::crash_hint(lang, 255), inner));
        }
        // A snapshot name and a two-digit loader version (longer ones end in an ellipsis).
        let summary = i18n::game_summary("26.3-snapshot-12", Some("0.20.10"));
        texts.push((theme::BODY, summary, beside_icon));
        test_host::run(move |cx| {
            let shown = texts.clone();
            let cx = test_host::open(cx, size(px(1280.), px(800.)), 1.0, move || {
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .font_family(theme::FONT_FAMILY)
                    .children(shown.iter().enumerate().map(|(i, (style, text, _))| {
                        div()
                            .debug_selector(move || format!("text-{i}"))
                            .flex_none()
                            .whitespace_nowrap()
                            .text(*style)
                            .child(text.clone())
                    }))
                    .into_any_element()
            });
            for (i, (_, text, room)) in texts.iter().enumerate() {
                let name: &'static str = Box::leak(format!("text-{i}").into_boxed_str());
                let width = test_host::bounds(cx, name).size.width.as_f32() / 16.0;
                assert!(width > 1.0, "{text:?} was not measured");
                assert!(
                    width <= *room,
                    "{text:?} is {width} rem wide, the room is {room}"
                );
            }
        });
    }

    /// Once the game has run here the ready tile says when; before that, that it is ready.
    #[test]
    fn the_ready_tile_says_when_the_game_last_ran() {
        let mut s = signed_in(Lang::Pl, ready());
        let line = |s: &AppState| match hero_text(s).status {
            Status::Hint(hint) => hint,
            other => panic!("{other:?}"),
        };
        assert_eq!(line(&s), "Gra jest gotowa.");
        for (days, pl, en) in [
            (0, "Ostatnia gra: dziś.", "Last played: today."),
            (1, "Ostatnia gra: wczoraj.", "Last played: yesterday."),
            (
                3,
                "Ostatnia gra: 3\u{a0}dni temu.",
                "Last played: 3\u{a0}days ago.",
            ),
        ] {
            feed(&mut s, BackendEvent::LastPlayed(Some(days)));
            s.lang = Lang::Pl;
            assert_eq!(line(&s), pl);
            s.lang = Lang::En;
            assert_eq!(line(&s), en);
        }
        // Only the ready tile: one that needs an update says that.
        s.lang = Lang::Pl;
        feed(
            &mut s,
            BackendEvent::Home(JavaTile::UpdateAvailable { from: None }),
        );
        assert_eq!(line(&s), "Aktualizacja pobierze się przed startem gry.");
    }

    /// The tile that waits to update names the update when the install on disk says what it
    /// is for.
    #[test]
    fn the_update_tile_names_the_update() {
        let from = |minecraft: &str, loader: &str| JavaTile::UpdateAvailable {
            from: Some(InstalledFor {
                minecraft: minecraft.into(),
                fabric_loader: Some(loader.into()),
            }),
        };
        let line = |tile, lang| match hero_text(&signed_in(lang, tile)).status {
            Status::Hint(hint) => hint,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            line(from("26.2", "0.20.1"), Lang::Pl),
            "Aktualizacja z\u{a0}26.2 do\u{a0}26.3"
        );
        assert_eq!(
            line(from("26.2", "0.20.1"), Lang::En),
            "Update from\u{a0}26.2 to\u{a0}26.3"
        );
        assert_eq!(
            line(from("26.3", "0.20.0"), Lang::Pl),
            "Aktualizacja Fabric z\u{a0}0.20.0 do\u{a0}0.20.1"
        );
        // Not known: the plain sentence.
        assert_eq!(
            line(JavaTile::UpdateAvailable { from: None }, Lang::Pl),
            "Aktualizacja pobierze się przed startem gry."
        );
        // The action and what it starts are the same either way.
        let text = hero_text(&signed_in(Lang::Pl, from("26.2", "0.20.1")));
        assert_eq!(text.cta, "Zaktualizuj i\u{a0}graj");
        assert_eq!(text.summary, "Minecraft\u{a0}26.3");
    }

    /// Waiting states breathe; everything else is still.
    #[test]
    fn only_waiting_states_move() {
        let waiting = |s: &AppState| hero_text(s).waiting;
        assert!(waiting(&state(Lang::Pl)), "checking");
        let mut s = signed_in(Lang::Pl, ready());
        assert!(!waiting(&s));
        s.update(Msg::Nav(NavInput::Accept));
        assert!(waiting(&s), "starting");
        // A scenario demo (the rig's shots) holds even the waiting pulse still.
        let mut frozen = s.clone();
        frozen.begin_scenario(&"ready", std::time::Instant::now());
        assert!(!waiting(&frozen), "starting, frozen");
        feed(&mut s, BackendEvent::GameStarted);
        assert!(waiting(&s), "launching");
        feed(&mut s, BackendEvent::GameWindowUp);
        assert!(!waiting(&s));
    }

    /// After a game that ended with an error the tile's title is what A does ("Graj
    /// ponownie"), and the line under it says what happened, the code last; the mark is in
    /// the warning colour, which is not the focus colour. A game that was closed leaves the
    /// tile as it was.
    #[test]
    fn the_tile_says_that_the_game_ended_with_an_error() {
        let ended = |lang, code| {
            let mut s = signed_in(lang, ready());
            feed(&mut s, BackendEvent::GameStarted);
            feed(
                &mut s,
                BackendEvent::GameExited {
                    code,
                    log: "/x/game.log".into(),
                },
            );
            feed(&mut s, BackendEvent::LastPlayed(Some(0)));
            hero_text(&s)
        };
        let text = ended(Lang::Pl, Some(1));
        assert_eq!(text.cta, "Graj ponownie");
        assert_eq!((text.icon, text.tone), (Icon::Warning, theme::WARM));
        assert_ne!(text.tone, theme::BRAND_HI, "the focus colour");
        assert_eq!(text.summary, "Minecraft\u{a0}26.3");
        assert_eq!(
            text.status,
            Status::Hint("Ostatnia gra zakończyła się błędem (kod\u{a0}1).".into())
        );
        let text = ended(Lang::En, Some(134));
        assert_eq!(text.cta, "Play again");
        assert_eq!(
            text.status,
            Status::Hint("The last game stopped with an error (code\u{a0}134).".into())
        );
        let text = ended(Lang::Pl, Some(0));
        assert_eq!((text.cta, text.icon), ("Graj", Icon::Play));
        assert_eq!(text.status, Status::Hint("Ostatnia gra: dziś.".into()));
    }

    #[test]
    fn a_running_game_and_a_pressed_play_are_said() {
        let mut s = signed_in(Lang::Pl, ready());
        s.update(Msg::Nav(NavInput::Accept));
        let text = hero_text(&s);
        assert_eq!(text.cta, "Uruchamianie…");
        // One ellipsis: the play mark (not three dots) and a line that ends in a full stop.
        assert_eq!((text.icon, text.tone), (Icon::Play, theme::MUTED));
        // What is going on, and under it the bar of a job with nothing to measure: in a
        // still picture too the tile is plainly at work.
        assert_eq!(
            text.status,
            Status::Working {
                label: "Microsoft potwierdza konto.".into(),
                step: None,
                fraction: None,
                steps: (0, 1),
            }
        );
        feed(&mut s, BackendEvent::GameStarted);
        // The process is up, its window not yet: the travelling bar, not "running".
        let text = hero_text(&s);
        assert_eq!(text.cta, "Gra się uruchamia…");
        assert_eq!(
            text.status,
            Status::Working {
                label: "Okno gry zaraz się pojawi.".into(),
                step: None,
                fraction: None,
                steps: (0, 1),
            }
        );
        feed(&mut s, BackendEvent::GameWindowUp);
        let text = hero_text(&s);
        assert_eq!(text.cta, "Gra jest uruchomiona");
        assert_eq!(text.tone, theme::LIVE);
        assert_eq!(
            text.status,
            Status::Hint("Wybierz kafelek, aby zakończyć grę.".into())
        );
    }
}
