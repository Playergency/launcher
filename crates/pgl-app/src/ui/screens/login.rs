//! The sign-in screen: the backend runs the sign-in, this only shows where it stands.
//!
//! With a code: the address as a QR code on the left; on the right the address in letters, the
//! code to type there in the largest letters the launcher has, and how long it still works.
//! Every other state (asking for a code, waiting for Mojang's approval, a build that cannot
//! sign in yet, a failure) is one panel in Home's language: an icon, what is the matter, and a
//! sentence under it. The way back is always under it, with the failure's next step beside it
//! when there is one: for a failed sign-in the screen is the message, nothing opens over it.
//!
//! Every state is Home's composition: what it shows starts at the top left corner of Home's
//! tile, the buttons follow under it, and the castle stands on the right. The code and its
//! lines are wider than the tile, so there the picture starts further right ([`CODE_REM`]).

use std::time::{Duration, Instant};

use gpui::{Animation, AnimationExt as _, AnyElement, IntoElement as _, pulsating_between};
use gpui::{
    Div, InteractiveElement as _, ParentElement as _, Pixels, SharedString, Size, Stateful,
    Styled as _, div, rems, rgb,
};
use pgl_core::QrMatrix;

use crate::backend::{BackendEvent, Failure, JavaTile, PlayerSummary};
use crate::i18n::{self, Lang, Str, t};
use crate::input::NavInput;
use crate::state::{AppState, LoginView, Msg};
use crate::theme::{self, TextStyleExt as _, space};
use crate::ui::qr;
use crate::ui::screens::home;
use crate::ui::widgets::{self, Icon};

/// The width of a state's panel, in rem: Home's tile, whose place it takes.
pub const PANEL_REM: f32 = home::HERO_REM;
/// The side of the QR code's square, in rem (the largest whole number of device pixels a
/// module that fits it; `qr::module_for_side`). In rem, so the code grows with the screen: a
/// TV read from the sofa gets the same share of the picture as the Deck in the hand.
pub const QR_REM: f32 = 17.0;
/// The gap between the QR code and the lines beside it, in rem.
const CODE_GAP_REM: f32 = 2.5;
/// The widest the lines beside the QR code may run, in rem: room for the code to type in the
/// largest letters, in its panel, with four of its nine letters the widest there is (W). A
/// code of nine W's, which no service sends, would be 2 rem wider and reach under the
/// picture's fade, still whole and in its own panel.
pub const STEPS_REM: f32 = 26.5;
/// The narrowest the lines beside the QR code may get before they go under it: the code as the services send it
/// (nine letters, not nine W's) still whole in its panel.
const STEPS_MIN_REM: f32 = 23.0;
/// The width of the code state's column, in rem: the QR code, the gap and the lines. The
/// page is solid under it, and the picture fades in to its right.
pub const CODE_REM: f32 = QR_REM + CODE_GAP_REM + STEPS_REM;
/// The letters of the code to type: read from the sofa and copied by hand, so never under
/// 3 rem.
pub const CODE_STYLE: theme::TextStyle = theme::DISPLAY;
const _: () = assert!(CODE_STYLE.size >= 3.0);
/// The tallest a panel may be, in rem: its outline and padding, a heading and three lines
/// under it. A panel is as tall as what it says, and never taller than Home's tile, so its
/// buttons are never lower than Home's.
pub const PANEL_MAX_REM: f32 = 2.0 * (0.125 + 1.5) + 1.5 * 1.25 + 0.5 + 3.0 * 1.25 * 1.4;
const _: () = assert!(PANEL_MAX_REM <= home::TILE_HIGH_REM);
/// From here on the countdown is drawn in the warning colour.
const LAST_MINUTE: Duration = Duration::from_secs(60);
/// One breath of the icon while a code is asked for (Home's waiting states breathe the same).
const WAIT_PULSE: Duration = Duration::from_millis(1400);

/// Debug selectors of the screen's parts (the QR code's is `qr::QR`).
pub const STEPS: &str = "login-steps";
pub const SCAN: &str = "login-scan";
pub const ADDRESS: &str = "login-address";
pub const CODE: &str = "login-code";
pub const COUNTDOWN: &str = "login-countdown";
pub const PANEL: &str = "login-panel";
pub const PANEL_TITLE: &str = widgets::CARD_TITLE;

/// The header of the sign-in screen: the invitation while a sign-in is on offer, a neutral
/// word while the panel under it says that signing in is not possible or did not work.
pub fn title(view: &LoginView) -> Str {
    match view {
        LoginView::Idle | LoginView::Starting | LoginView::Code { .. } => Str::LoginTitle,
        LoginView::WaitingApproval | LoginView::NotConfigured | LoginView::Failed(_) => {
            Str::LoginTitleNeutral
        }
    }
}

/// How long a code that stops working at `expires_at` still works at `now`; zero from then on.
pub fn remaining(expires_at: Instant, now: Instant) -> Duration {
    expires_at.saturating_duration_since(now)
}

/// How long the code on screen still works, counted from the state's own clock (the last
/// tick) and from nothing else. `None` without a code, and before the clock's first tick.
pub fn time_left(state: &AppState) -> Option<Duration> {
    match &state.login {
        LoginView::Code { expires_at, .. } => state.now.map(|now| remaining(*expires_at, now)),
        _ => None,
    }
}

/// The countdown line as drawn: the same text for the same state, whenever it is drawn.
pub fn countdown(state: &AppState) -> Option<String> {
    time_left(state).map(|left| i18n::code_valid_for(state.lang, left))
}

/// The address as a person types it into a phone: without the `https://` every browser adds.
pub fn shown_address(uri: &str) -> &str {
    uri.strip_prefix("https://").unwrap_or(uri)
}

/// The code as shown: a space inside it never breaks the line.
pub fn shown_code(code: &str) -> String {
    code.trim().replace(' ', "\u{a0}")
}

/// What a state's panel says.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelText {
    pub icon: Icon,
    /// The icon's colour.
    pub tone: u32,
    /// The icon breathes: an answer is being waited for.
    pub waiting: bool,
    pub title: &'static str,
    pub text: String,
}

/// The panel of a state; `None` for the two that have none (nothing asked yet, a code shown).
pub fn panel_text(lang: Lang, view: &LoginView) -> Option<PanelText> {
    let (icon, tone, title, text) = match view {
        LoginView::Idle | LoginView::Code { .. } => return None,
        LoginView::Starting => (
            Icon::Dots,
            theme::MUTED,
            Str::LoginStarting,
            t(lang, Str::LoginStartingHint).to_string(),
        ),
        // Not errors: nothing the player did, nothing the player can do.
        LoginView::WaitingApproval => (
            Icon::Info,
            theme::MUTED,
            Str::WaitingTitle,
            t(lang, Str::WaitingApproval).to_string(),
        ),
        LoginView::NotConfigured => (
            Icon::Info,
            theme::MUTED,
            Str::NotConfiguredTitle,
            t(lang, Str::NotConfigured).to_string(),
        ),
        // Routine, not an error: the code ran out, a new one is one press away.
        LoginView::Failed(failure) if failure.auth == Some(pgl_core::AuthError::CodeExpired) => (
            Icon::Warning,
            theme::WARM,
            Str::CodeExpiredTitle,
            t(lang, Str::CodeExpiredStep).to_string(),
        ),
        LoginView::Failed(failure) => (
            Icon::Error,
            theme::ERROR,
            Str::LoginFailedTitle,
            i18n::failure_text(lang, failure).0,
        ),
    };
    Some(PanelText {
        icon,
        tone,
        waiting: icon == Icon::Dots,
        title: t(lang, title),
        text,
    })
}

/// The panel of the state as it is drawn: under a scenario demo's frozen clock the waiting
/// icon does not breathe either (the rig's shot needs a picture that holds still; Home's tile
/// follows the same rule).
fn drawn_panel(state: &AppState) -> Option<PanelText> {
    let mut text = panel_text(state.lang, &state.login)?;
    text.waiting &= state.frozen_now.is_none();
    Some(text)
}

/// A state as a panel: a card in the place of Home's tile.
fn panel(text: PanelText) -> Div {
    let icon = widgets::icon_of(text.icon, text.tone, space(10));
    let icon: AnyElement = if text.waiting {
        icon.with_animation(
            "login-waiting",
            Animation::new(WAIT_PULSE)
                .repeat()
                .with_easing(pulsating_between(0.35, 1.0)),
            |icon, breath| icon.opacity(breath),
        )
        .into_any_element()
    } else {
        icon.into_any_element()
    };
    widgets::card(icon, text.title, text.text).debug_selector(|| PANEL.into())
}

/// The debug selector of where the focus rests while the sign-in has nothing to press (`ids::LOGIN_REST`).
fn rest_selector() -> String {
    widgets::selector(crate::state::ids::LOGIN_REST)
}

/// The code to scan and the code to type, side by side.
fn code(
    lang: Lang,
    uri: &str,
    user_code: &str,
    matrix: &QrMatrix,
    left: Option<Duration>,
    (module, stacked): (Pixels, bool),
    (rests, mark): (bool, Option<AnyElement>),
) -> Div {
    let say = |s: Str| {
        div()
            .text(theme::BODY)
            .text_color(rgb(theme::MUTED))
            .child(t(lang, s))
    };
    let countdown_tone = if left.is_some_and(|left| left <= LAST_MINUTE) {
        theme::WARM
    } else {
        theme::MUTED
    };
    // In a window too narrow for both side by side the lines go under the code, whole (every
    // view usable at any size; the code to type is never cut).
    let row = div().flex();
    let row = if stacked { row.flex_col() } else { row };
    row.items_start()
        .gap(rems(CODE_GAP_REM))
        .max_w_full()
        .child(qr::qr_element(matrix, module))
        .child(
            div()
                .debug_selector(|| STEPS.into())
                .flex_1()
                .min_w(if stacked {
                    rems(STEPS_MIN_REM)
                } else {
                    rems(0.)
                })
                .max_w(rems(STEPS_REM))
                .flex()
                .flex_col()
                .items_start()
                .gap(space(3))
                .child(say(Str::LoginScan).debug_selector(|| SCAN.into()))
                .child(
                    // Never cut: an address that is longer than the line wraps.
                    div()
                        .debug_selector(|| ADDRESS.into())
                        .max_w_full()
                        .text(theme::HEADING)
                        .text_color(rgb(theme::INK))
                        .child(SharedString::from(shown_address(uri).to_string())),
                )
                .child(say(Str::LoginEnter))
                .child(
                    div()
                        .debug_selector(rest_selector)
                        .flex_none()
                        .children(mark)
                        .child(
                            div()
                                .debug_selector(|| CODE.into())
                                .flex_none()
                                .px(space(6))
                                .py(space(3))
                                .rounded(theme::radius())
                                .border(theme::thin())
                                .border_color(rgb(if rests {
                                    theme::FOCUS_INERT
                                } else {
                                    theme::LINE
                                }))
                                .children(rests.then(|| widgets::focus_ring(theme::FOCUS_INERT)))
                                .bg(rgb(theme::SURFACE))
                                .text(CODE_STYLE)
                                .text_color(rgb(theme::INK))
                                .whitespace_nowrap()
                                .child(SharedString::from(shown_code(user_code))),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| COUNTDOWN.into())
                        // One line tall also before the clock's first tick, when it is empty.
                        .h(rems(theme::BODY.size * theme::BODY.line))
                        .text(theme::BODY)
                        .text_color(rgb(countdown_tone))
                        .whitespace_nowrap()
                        .children(
                            left.map(|left| SharedString::from(i18n::code_valid_for(lang, left))),
                        ),
                ),
        )
}

/// The screen's body for the state as it stands, in a window GPUI reports as `viewport` at
/// `scale_factor` (the QR code is sized for it). The countdown is counted from the state's own
/// clock (`AppState::now`) and from nothing else. `step` (the failure's next step, when the
/// state offers one) and `back` come with their mouse handlers attached.
///
/// Home's composition (`home::stage`): what a state shows starts at the top left corner of
/// Home's tile, and the buttons follow under it, in every state, with the castle beside it
/// (`art`). A panel is as wide as the tile; the QR code and its lines are wider
/// ([`CODE_REM`]), so there the picture starts further right.
pub fn body(
    state: &AppState,
    viewport: Size<Pixels>,
    scale_factor: f32,
    art: Option<home::Art>,
    step: Vec<Stateful<Div>>,
    back: Stateful<Div>,
    mark: Option<AnyElement>,
) -> Div {
    // „Wstecz” first, the step or the browser's button after it (review item 18).
    let buttons = std::iter::once(back).chain(step).collect();
    // A low body (`short_body`): the buttons closer under the card, so the longest message and its buttons are
    // seen together.
    let column = |content, buttons, wide| match short_body(viewport, scale_factor) {
        true => home::card_column_spaced(content, buttons, wide, space(2), space(4)),
        false => home::card_column(content, buttons, wide),
    };
    match content(state, viewport, scale_factor, mark) {
        (content, true) => {
            home::stage_beside_growing(art, CODE_REM, column(content, buttons, Some(CODE_REM)))
        }
        (content, false) => home::stage(art, column(content, buttons, None)),
    }
}

/// A body lower than Home's column (a window under the grid's minimum, 640×360 at scale 1): the message's card and
/// its buttons are packed closer there, so the longest message stands whole above its buttons.
fn short_body(viewport: Size<Pixels>, scale_factor: f32) -> bool {
    let rem = theme::rem_for_window(viewport, scale_factor);
    viewport.height.as_f32() / rem - crate::ui::chrome::AROUND_BODY_REM < home::COLUMN_HIGH_REM
}

/// What the sign-in shows for its state, without its buttons and stage (the first start's account step shows the
/// same): the QR code and the code to type (`true`: wider than Home's tile, [`CODE_REM`]), or the state's panel
/// (nothing while no sign-in was asked for).
///
/// `mark` is the shell's mark of where the focus is drawn (for the body's reveal), given while the focus rests here.
pub fn content(
    state: &AppState,
    viewport: Size<Pixels>,
    scale_factor: f32,
    mark: Option<AnyElement>,
) -> (AnyElement, bool) {
    // The focus rests on what is shown while the sign-in has nothing to press: the neutral ring of an item that
    // takes no A (`ids::LOGIN_REST`).
    let rests = state.shows_focus(crate::state::ids::LOGIN_REST);
    match &state.login {
        LoginView::Code {
            uri,
            user_code,
            qr: matrix,
            ..
        } => {
            let module = qr_module(viewport, scale_factor, matrix.width);
            let code = code(
                state.lang,
                uri,
                user_code,
                matrix,
                time_left(state),
                (module, stacked(viewport, scale_factor)),
                (rests, mark),
            );
            (code.into_any_element(), true)
        }
        _ => {
            let card = drawn_panel(state).map_or_else(
                || div().into_any_element(),
                |text| {
                    let card = panel(text);
                    let card = if short_body(viewport, scale_factor) {
                        card.p(space(3))
                    } else {
                        card
                    };
                    let card = if rests {
                        card.border_color(rgb(theme::FOCUS_INERT))
                            .child(widgets::focus_ring(theme::FOCUS_INERT))
                    } else {
                        card
                    };
                    // Where the focus rests (the wait for a code): found by the tests and the body's reveal.
                    div()
                        .debug_selector(rest_selector)
                        .w_full()
                        .children(mark)
                        .child(card)
                        .into_any_element()
                },
            );
            (card, false)
        }
    }
}

/// Whether the body is too narrow for the QR code and its lines side by side (the lines at their narrowest, the code
/// whole): then the lines go under the code. The body is the window less the safe margins and the scrollbar's strip.
pub fn stacked(viewport: Size<Pixels>, scale_factor: f32) -> bool {
    let rem = theme::rem_for_window(viewport, scale_factor);
    let body_rem = viewport.width.as_f32() / rem - 2.0 * theme::SAFE_X - 1.25;
    body_rem < QR_REM + CODE_GAP_REM + STEPS_MIN_REM
}

/// The size of one module of the sign-in QR code, in logical pixels, in a window GPUI reports
/// as `viewport` at `scale_factor`: a square of [`QR_REM`] rem at most, every module a whole
/// number of device pixels and never under `qr::MIN_MODULE`.
pub fn qr_module(viewport: Size<Pixels>, scale_factor: f32, width: usize) -> Pixels {
    let rem = theme::rem_for_window(viewport, scale_factor);
    qr::module_for_side(gpui::px(QR_REM * rem), scale_factor, width)
}

/// How long the code of [`showcase`]'s states claims to work: the countdown starts at 14:59.
pub const SHOWCASE_CODE_LIFETIME: Duration = Duration::from_secs(899);

/// Every state of the sign-in, by name, as the messages that bring `home::showcase_base`
/// there: one list for the layout tests and for the example that holds a state still for a
/// shot (`examples/home.rs`), as `home::showcase` is for Home. The last one is Home again,
/// with the toast of a finished sign-in. The code's time runs from the moment of the call.
pub fn showcase() -> Vec<(&'static str, Vec<Msg>)> {
    use crate::backend::demo::{DEMO_USER_CODE, DEMO_VERIFICATION_URI};
    use pgl_core::{AuthError, ErrorKind};
    let event = Msg::Backend;
    // Signed out, then A on the tile: the sign-in screen, asking for a code.
    let asked = || {
        vec![
            event(BackendEvent::Accounts(vec![])),
            event(BackendEvent::Home(JavaTile::NeedsLogin)),
            Msg::Nav(NavInput::Accept),
        ]
    };
    let with = |more: Vec<Msg>| asked().into_iter().chain(more).collect::<Vec<_>>();
    let code = |lifetime: Duration| {
        event(BackendEvent::DeviceCode {
            uri: DEMO_VERIFICATION_URI.into(),
            user_code: DEMO_USER_CODE.into(),
            // The demo's address always encodes.
            qr: pgl_core::qr_matrix(DEMO_VERIFICATION_URI).unwrap_or(QrMatrix {
                width: 0,
                dark: Vec::new(),
            }),
            expires_at: Instant::now() + lifetime,
        })
    };
    // A sign-in fails on Microsoft's side: its network failure names the sign-in (`Failure::service`).
    let failed = |kind, auth| {
        event(BackendEvent::LoginFailed(Failure {
            kind,
            auth,
            service: (kind == pgl_core::ErrorKind::Network).then_some(pgl_core::Service::SignIn),
        }))
    };
    vec![
        ("login-starting", asked()),
        ("login-code", with(vec![code(SHOWCASE_CODE_LIFETIME)])),
        (
            "login-code-last-minute",
            with(vec![code(Duration::from_secs(42))]),
        ),
        (
            "login-waiting",
            with(vec![
                code(SHOWCASE_CODE_LIFETIME),
                failed(ErrorKind::AppNotApproved, Some(AuthError::AppNotApproved)),
            ]),
        ),
        (
            "login-not-configured",
            with(vec![failed(
                ErrorKind::LocalConfig,
                Some(AuthError::NoClientId),
            )]),
        ),
        (
            "login-expired",
            with(vec![
                code(Duration::ZERO),
                failed(ErrorKind::SignInAgain, Some(AuthError::CodeExpired)),
            ]),
        ),
        ("login-failed", with(vec![failed(ErrorKind::Network, None)])),
        (
            // The longest text there is, and no step: the way back alone.
            "login-refused",
            with(vec![failed(
                ErrorKind::Other,
                Some(AuthError::XboxRefused(2148916238)),
            )]),
        ),
        (
            "login-done",
            with(vec![
                code(SHOWCASE_CODE_LIFETIME),
                event(BackendEvent::LoginDone(PlayerSummary {
                    name: "Gracz_Demo".into(),
                    uuid: "0".into(),
                    needs_sign_in: false,
                })),
                event(BackendEvent::Home(JavaTile::Ready {
                    version: "26.3".into(),
                })),
            ]),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::AppSettings;
    use crate::state::Screen;
    use crate::ui::screens::home;
    use pgl_core::{AuthError, ErrorKind};

    fn shown(name: &str, lang: Lang) -> AppState {
        let mut state = home::showcase_base(&AppSettings::default());
        state.lang = lang;
        let (_, steps) = showcase()
            .into_iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no state named {name}"));
        for msg in steps {
            state.update(msg);
        }
        state
    }

    /// The countdown is the time left at the moment of drawing, in whole minutes and seconds,
    /// and stops at the end instead of running backwards.
    #[test]
    fn code_view_shows_countdown() {
        let now = Instant::now();
        let expires_at = now + Duration::from_secs(900);
        let at = |passed: u64| remaining(expires_at, now + Duration::from_secs(passed));
        assert_eq!(at(0), Duration::from_secs(900));
        assert_eq!(i18n::clock(at(0)), "15:00");
        assert_eq!(i18n::clock(at(1)), "14:59");
        assert_eq!(i18n::clock(at(841)), "0:59");
        assert_eq!(i18n::clock(at(900)), "0:00");
        assert_eq!(at(4000), Duration::ZERO, "long after the end");
        assert_eq!(
            i18n::code_valid_for(Lang::Pl, at(61)),
            "Kod jest ważny jeszcze\u{a0}13:59"
        );
        assert_eq!(i18n::code_valid_for(Lang::Pl, at(900)), "Kod wygasł.");

        // The state holds the code with its end, and asks for the clock while it shows.
        let s = shown("login-code", Lang::Pl);
        assert_eq!(s.screen(), Screen::Login);
        assert!(s.needs_tick());
        let LoginView::Code { expires_at, .. } = &s.login else {
            panic!("{:?}", s.login);
        };
        let expires_at = *expires_at;
        // Counted from the state's clock alone: nothing before its first tick, and a clock
        // held still (the same tick again) holds the countdown still.
        let left = |s: &AppState| s.now.map(|now| remaining(expires_at, now));
        assert_eq!(left(&s), None);
        let mut s = s;
        let held = expires_at - Duration::from_secs(600);
        for _ in 0..3 {
            s.update(Msg::Tick(held));
            assert_eq!(left(&s).map(i18n::clock).as_deref(), Some("10:00"));
        }
        // As text, as drawn: two renders at one clock time say the same (a demo with its
        // clock held still relies on it). The line is a function of the state alone.
        let first = countdown(&s);
        assert_eq!(first.as_deref(), Some("Kod jest ważny jeszcze\u{a0}10:00"));
        assert_eq!(countdown(&s), first);
        assert_eq!(countdown(&s.clone()), first);
        assert_eq!(time_left(&s), Some(Duration::from_secs(600)));
        s.update(Msg::Tick(held + Duration::from_secs(1)));
        assert_eq!(left(&s).map(i18n::clock).as_deref(), Some("9:59"));
        assert_eq!(
            countdown(&s).as_deref(),
            Some("Kod jest ważny jeszcze\u{a0}9:59")
        );
        // No code, no countdown.
        assert_eq!(countdown(&shown("login-waiting", Lang::Pl)), None);
    }

    #[test]
    fn the_address_and_the_code_are_shown_as_typed() {
        assert_eq!(
            shown_address("https://www.microsoft.com/link"),
            "www.microsoft.com/link"
        );
        // Anything else is shown as it came.
        assert_eq!(
            shown_address("http://example.org/x"),
            "http://example.org/x"
        );
        assert_eq!(shown_code("ABCD-EFGH"), "ABCD-EFGH");
        assert_eq!(shown_code(" ABCD EFGH "), "ABCD\u{a0}EFGH");
    }

    /// Each state says what is the matter in a heading and why under it; a state that waits
    /// breathes, the two that are not errors are quiet, a failure is red.
    #[test]
    fn every_state_has_its_panel() {
        for (name, lang, title, text) in [
            (
                "login-starting",
                Lang::Pl,
                "Łączenie z\u{a0}Microsoft…",
                "Kod do logowania pojawi się za chwilę.",
            ),
            (
                "login-waiting",
                Lang::Pl,
                "Logowanie jeszcze nie działa",
                "Czekamy, aż Mojang zatwierdzi ten launcher. Logowanie zadziała po zatwierdzeniu.",
            ),
            (
                "login-waiting",
                Lang::En,
                "Sign-in does not work yet",
                "Waiting for Mojang to approve this launcher. Sign-in will work once it is approved.",
            ),
            (
                "login-not-configured",
                Lang::Pl,
                "Logowanie nie jest jeszcze dostępne",
                "Ta wersja testowa nie ma jeszcze logowania, więc gra się w\u{a0}niej nie uruchomi. Logowanie zostanie włączone w\u{a0}jednej z\u{a0}następnych wersji.",
            ),
            (
                "login-not-configured",
                Lang::En,
                "Sign-in is not available yet",
                "This test build has no sign-in yet, so the game cannot start in it. Sign-in will be switched on in one of the next builds.",
            ),
            (
                "login-expired",
                Lang::Pl,
                "Kod wygasł",
                "Wybierz „Nowy kod”, aby pobrać nowy.",
            ),
            (
                "login-failed",
                Lang::En,
                "Sign-in failed",
                "Cannot reach Microsoft. The game needs the internet: at every start Microsoft confirms the account.",
            ),
        ] {
            let s = shown(name, lang);
            let panel = panel_text(lang, &s.login).unwrap_or_else(|| panic!("{name}"));
            assert_eq!((panel.title, panel.text.as_str()), (title, text), "{name}");
            // A code that ran out is routine: the warning tone. Every other failure is red.
            let expired = name == "login-expired";
            let failed = matches!(s.login, LoginView::Failed(_)) && !expired;
            assert_eq!(panel.waiting, name == "login-starting", "{name}");
            // As drawn it breathes too, unless a scenario demo holds the clock still (the
            // rig's shot of this state never held still before).
            let drawn = |s: &AppState| drawn_panel(s).map(|panel| panel.waiting);
            assert_eq!(drawn(&s), Some(panel.waiting), "{name}");
            let mut frozen = s.clone();
            frozen.begin_scenario(&"login-starting", std::time::Instant::now());
            assert_eq!(drawn(&frozen), Some(false), "{name}, frozen");
            assert_eq!(panel.icon == Icon::Error, failed, "{name}");
            assert_eq!(panel.tone == theme::ERROR, failed, "{name}");
            assert_eq!(panel.icon == Icon::Warning, expired, "{name}");
            assert_eq!(panel.tone == theme::WARM, expired, "{name}");
            // The header invites to sign in only while a sign-in is on offer.
            let invites = super::title(&s.login) == Str::LoginTitle;
            assert_eq!(invites, name == "login-starting", "{name}");
            if !invites {
                assert_eq!(super::title(&s.login), Str::LoginTitleNeutral, "{name}");
            }
        }
        assert_eq!(title(&shown("login-code", Lang::Pl).login), Str::LoginTitle);
        // A code is not a panel, and before anything is asked there is nothing to say.
        assert_eq!(
            panel_text(Lang::Pl, &shown("login-code", Lang::Pl).login),
            None
        );
        assert_eq!(panel_text(Lang::Pl, &LoginView::Idle), None);
    }

    /// The states the list promises are the states it brings about.
    #[test]
    fn the_showcase_reaches_every_state() {
        use LoginView::*;
        let view = |name: &str| shown(name, Lang::Pl).login;
        assert_eq!(view("login-starting"), Starting);
        assert!(matches!(view("login-code"), Code { .. }));
        assert!(matches!(view("login-code-last-minute"), Code { .. }));
        assert_eq!(view("login-waiting"), WaitingApproval);
        assert_eq!(view("login-not-configured"), NotConfigured);
        let expired = Failure {
            kind: ErrorKind::SignInAgain,
            auth: Some(AuthError::CodeExpired),
            service: None,
        };
        assert_eq!(view("login-expired"), Failed(expired));
        assert!(shown("login-failed", Lang::Pl).login_step().is_some());
        assert!(shown("login-refused", Lang::Pl).login_step().is_none());
        for (name, _) in showcase() {
            let s = shown(name, Lang::Pl);
            // The sign-in screen is the message in every state: nothing opens over it.
            assert_eq!(s.modal(), None, "{name}");
            let on_home = name == "login-done";
            assert_eq!(s.screen() == Screen::Home, on_home, "{name}");
            assert_eq!(s.screen() == Screen::Login, !on_home, "{name}");
        }
        // No name is one of Home's: the example looks both lists up by name.
        for (name, _) in showcase() {
            assert!(home::showcase().iter().all(|(n, _)| *n != name), "{name}");
        }
    }

    /// A finished sign-in is Home again, saying who signed in.
    #[test]
    fn login_done_returns_home_with_toast() {
        for (lang, toast) in [
            (Lang::Pl, "Zalogowano jako Gracz_Demo"),
            (Lang::En, "Signed in as Gracz_Demo"),
        ] {
            let s = shown("login-done", lang);
            assert_eq!(s.screen(), Screen::Home);
            assert_eq!(s.login, LoginView::Idle);
            assert_eq!(s.toast.as_deref(), Some(toast));
            assert_eq!(s.accounts.len(), 1);
            assert_eq!(s.accounts[0].name, "Gracz_Demo");
            assert_eq!(home::who(&s), toast);
        }
    }

    /// Every heading and every line beside the QR code fits its room on one line, in both
    /// languages: measured with the real font.
    #[test]
    fn every_login_text_fits_its_line() {
        use crate::ui::test_host;
        use gpui::{px, size};
        // The panel without its outline and padding, beside the icon.
        let beside_icon = PANEL_REM - 2.0 * (0.125 + 1.5) - (2.5 + 1.25);
        let mut texts: Vec<(theme::TextStyle, String, f32)> = Vec::new();
        for lang in [Lang::Pl, Lang::En] {
            for title in [
                Str::LoginStarting,
                Str::WaitingTitle,
                Str::NotConfiguredTitle,
                Str::LoginFailedTitle,
                Str::CodeExpiredTitle,
            ] {
                texts.push((theme::HEADING, t(lang, title).to_string(), beside_icon));
            }
            // (The line above the address may take two lines: the shell's layout test
            // measures it as drawn.)
            texts.push((theme::BODY, t(lang, Str::LoginEnter).to_string(), STEPS_REM));
            let longest = Duration::from_secs(59 * 60 + 59);
            texts.push((theme::BODY, i18n::code_valid_for(lang, longest), STEPS_REM));
            texts.push((
                theme::BODY,
                i18n::code_valid_for(lang, Duration::ZERO),
                STEPS_REM,
            ));
        }
        texts.push((
            theme::HEADING,
            shown_address("https://www.microsoft.com/link").to_string(),
            STEPS_REM,
        ));
        // The code in its panel (outline and padding off).
        texts.push((
            CODE_STYLE,
            shown_code("WWWW-AAAA"),
            STEPS_REM - 2.0 * (0.125 + 0.75 * 2.0),
        ));
        test_host::run(move |cx| {
            let drawn = texts.clone();
            let cx = test_host::open(cx, size(px(1280.), px(800.)), 1.0, move || {
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .font_family(theme::FONT_FAMILY)
                    .children(drawn.iter().enumerate().map(|(i, (style, text, _))| {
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
}
