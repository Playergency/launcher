//! Konto: the accounts stored on this device (split screen S6.3), one card each in the
//! place of Home's tile – the skin's face, the name, „Główne konto” on the primary (listed
//! first), „Ustaw jako główne” and „Usuń z tego urządzenia” – then „Dodaj konto”, Skórka and
//! the way back. An account whose saved sign-in Microsoft refused keeps its card („logowanie
//! wygasło”, „Zaloguj ponownie” first). Signed out, one card says so and the button signs in. Home's Profil tab shows
//! the primary's card ([`card_body`]).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Div, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, Stateful,
    Styled as _, div, rems, rgb,
};

use crate::backend::PlayerSummary;
use crate::i18n::{Lang, Str, t};
use crate::theme::{self, TextStyleExt as _, space};
use crate::ui::screens::home;
use crate::ui::widgets::{self, Icon};

/// The width of an account's panel, in rem: Home's tile, whose place it takes.
pub const PANEL_REM: f32 = home::HERO_REM;
/// Debug selectors of the screen's parts: the `index`-th panel and the name in it.
pub const PANEL: &str = "account-panel";
pub const NAME: &str = widgets::CARD_TITLE;

/// A debug selector of the `index`-th account's card in Konto's list.
pub const ROW: &str = "account-row";

/// A debug selector of the `index`-th account's name in Konto's list.
pub const NAME_ROW: &str = "account-row-name";

/// One stored account as Konto lists it.
pub struct Row {
    pub name: String,
    pub primary: bool,
    /// Microsoft refused the saved sign-in: the line says so, „Zaloguj ponownie” is first.
    pub needs_sign_in: bool,
    /// The cached skin's face (8×8 ARGB), when there is one.
    pub face: Option<Vec<u32>>,
    /// „Zaloguj ponownie” (when needed), „Ustaw jako główne” (not on the primary), „Usuń z tego
    /// urządzenia”.
    pub buttons: Vec<Stateful<Div>>,
}

/// The question of „Usuń z tego urządzenia”: what goes (the sign-in) and what stays.
pub fn remove_text(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Pl => format!(
            "Z tego urządzenia zniknie zapisane logowanie konta {name}. Jego światy i\u{a0}ustawienia \
             zostają; żeby znów nim grać, zaloguj się ponownie."
        ),
        Lang::En => format!(
            "The saved sign-in of {name} leaves this device. Its worlds and settings stay; to play \
             as it again, sign in again."
        ),
    }
}

/// A face as eight rows of eight squares, `side` rem square (pixel-crisp: every square is its
/// own div, nothing is scaled by a filter); a plain square without one. Konto's cards and the
/// skin lists draw with it.
pub(crate) fn face(face: Option<&[u32]>, side: f32) -> Div {
    let pixels = face
        .filter(|f| f.len() == 64)
        .unwrap_or(&crate::library::PLAIN_FACE);
    div()
        .flex_none()
        .w(rems(side))
        .h(rems(side))
        .flex()
        .flex_col()
        .children(pixels.chunks(8).map(|row| {
            div().flex_1().flex().children(
                row.iter()
                    .map(|argb| div().flex_1().bg(rgb(argb & 0xff_ffff))),
            )
        }))
}

/// A debug selector of the name-change line's QR panel.
pub const NAME_QR: &str = "account-name-qr";

/// The name-change line's QR code (`i18n::NAME_CHANGE_URL`: the address and nothing else).
static NAME_QR_MATRIX: std::sync::LazyLock<Option<pgl_core::QrMatrix>> =
    std::sync::LazyLock::new(|| pgl_core::qr_matrix(crate::i18n::NAME_CHANGE_URL).ok());

/// The matrix of the name-change address (`None` only if it could not be encoded, which the tests rule out).
pub fn name_qr() -> Option<&'static pgl_core::QrMatrix> {
    NAME_QR_MATRIX.as_ref()
}

/// The side of the name-change QR code, in rem (scaled with the UI): about 260 px on a 1080p TV, big enough to scan
/// from a sofa (the 7.5 rem one beside the line was too small and stood outside the card).
pub const NAME_QR_REM: f32 = 12.0;
/// What stands above and under the name-change line's code in Profil's left column, in rem (the account card, the
/// line, the paddings): the code takes at most the rest of the body.
pub const NAME_QR_AROUND_REM: f32 = 23.5;
/// The same for the linking section's code in the right column (its heading, the card's title, text, steps and
/// buttons, the paddings), the taller of the two.
pub const LINK_QR_AROUND_REM: f32 = 26.5;
/// The least width of the address beside a QR code, in rem: narrower, it goes under the code. 13, not 16: at 1280×800
/// the linking card's code (at least 4 px a module) and a 16 rem address did not fit side by side, and the address
/// under the code made the panel taller than the body.
pub const QR_ADDRESS_MIN_REM: f32 = 13.0;
/// What of the window's width (rem) the linking card's code may not take in the two columns' layout, so its address
/// stays beside it: the window less the card's panel is 50 rem (the margins, the left column, the gap, the card's
/// padding), then the panel's padding (3), the gap beside the code (1.5), the address's least width and half a rem
/// to spare.
pub const LINK_QR_BESIDE_REM: f32 = 50.0 + 3.0 + 1.5 + QR_ADDRESS_MIN_REM + 0.5;

/// A debug selector of the name-change card (the row, and under it the QR panel once asked).
pub const NAME_CARD: &str = "account-name-card";
/// A debug selector of the address under the hint, on one line.
pub const NAME_URL: &str = "account-name-url";

/// Konto's name-change line (design „Name change – information only”): the rules in one plain line and, once asked
/// (`shown`), the QR code of the page on minecraft.net INSIDE the same card (the card grows, as wide as the account
/// cards above), with a short hint and the address on one line beside it. The launcher never
/// changes the name itself; the focus stays on the row (its toggle). `line` is the focusable row (with its
/// handlers); `module` the QR's module size; `address`: the code under the row with the hint and address (a short
/// window has it beside the row, without them).
pub fn name_line(
    lang: Lang,
    line: Stateful<Div>,
    shown: bool,
    module: gpui::Pixels,
    address: bool,
) -> Div {
    qr_line(
        lang,
        line,
        shown.then(name_qr).flatten(),
        shown_name_url(),
        module,
        address,
    )
}

/// The QR code of `url` with, where there is room (`address`), a hint and the address beside it.
fn qr_panel(
    lang: Lang,
    m: &pgl_core::QrMatrix,
    url: &str,
    module: gpui::Pixels,
    address: bool,
) -> Div {
    div()
        .debug_selector(|| NAME_QR.into())
        .when(address, |d| {
            // Little under the address: the card's own padding follows (two of them left a band at the bottom, and
            // the linking card with its code open ran past a 16:9 TV's body in English).
            d.w_full().px(space(6)).pt(space(2)).pb(space(1))
        })
        .when(!address, |d| d.flex_none().p(space(2)))
        .flex()
        // The text goes under the code only where both do not fit side by side (the Deck's 640×360).
        .flex_wrap()
        .items_center()
        .gap(space(6))
        .child(
            div()
                .flex_none()
                .child(crate::ui::qr::qr_element(m, module)),
        )
        .children(address.then(|| {
            div()
                .flex_1()
                .min_w(rems(QR_ADDRESS_MIN_REM))
                .flex()
                .flex_col()
                .gap(space(2))
                .child(
                    div()
                        .text(theme::LABEL)
                        .text_color(rgb(theme::INK))
                        .child(t(lang, Str::AccountNameScan)),
                )
                .child(
                    // The address breaks only after a slash, each piece whole, so it stays inside the card at any
                    // width (a wide window's narrow left column ran „…/mygames” past the border, test.7).
                    div()
                        .debug_selector(|| NAME_URL.into())
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .text(theme::BODY)
                        .text_color(rgb(theme::MUTED))
                        .children(url_parts(url).into_iter().enumerate().map(|(i, part)| {
                            div()
                                .debug_selector(move || url_part(i))
                                .flex_none()
                                .whitespace_nowrap()
                                .child(SharedString::from(part.to_string()))
                        })),
                )
        }))
}

/// An address cut after each slash (the slash stays with its piece): where it may break onto the next line.
pub fn url_parts(url: &str) -> Vec<&str> {
    url.split_inclusive('/').collect()
}

/// The debug selector of the QR panel address's piece `i` ([`url_parts`]).
pub fn url_part(i: usize) -> String {
    format!("{NAME_URL}-{i}")
}

/// The card of a focusable row with a QR code of `url` inside it once `matrix` is given (see [`name_line`]).
fn qr_line(
    lang: Lang,
    line: Stateful<Div>,
    matrix: Option<&pgl_core::QrMatrix>,
    url: &str,
    module: gpui::Pixels,
    address: bool,
) -> Div {
    let panel = matrix.map(|m| qr_panel(lang, m, url, module, address));
    let open = panel.is_some();
    // One card: while the code is hidden only the row (as before); shown, the card around both, as the account cards.
    // A window smaller than the grid has no height for the code under the row: beside it there.
    div()
        .debug_selector(|| NAME_CARD.into())
        .w_full()
        .flex()
        // Under the row, whatever the window: Profil's column is narrow, and a code beside the row squeezed it.
        .flex_col()
        .when(open, |d| {
            d.rounded(theme::radius())
                .border(theme::thin())
                .border_color(rgb(theme::LINE))
                .bg(rgb(theme::SURFACE))
        })
        .child(div().flex_1().min_w_0().child(line))
        .children(panel)
}

/// One way to link a Java and a Bedrock account: its name, when it applies, a few plain steps and the official page
/// (shown as a QR code). A new way is one entry here plus its texts in `i18n.rs`.
pub struct LinkMethod {
    pub name: Str,
    pub when: Str,
    pub steps: &'static [Str],
    pub url: &'static str,
    /// The server the method uses, when it has one: „Dodaj serwer” adds it to a game's list.
    pub server: Option<LinkServer>,
}

/// A server a linking method needs the player to join.
pub struct LinkServer {
    pub name: Str,
    pub address: &'static str,
}

/// The ways listed on Profil. Only ways that an official source documents today.
pub const LINK_METHODS: &[LinkMethod] = &[LinkMethod {
    name: Str::LinkGeyserName,
    when: Str::LinkGeyserWhen,
    steps: &[
        Str::LinkStep1,
        Str::LinkStep2,
        Str::LinkStep3,
        Str::LinkStep4,
    ],
    url: "https://geysermc.org/wiki/floodgate/linking",
    server: Some(LinkServer {
        name: Str::LinkGeyserServerName,
        address: "link.geysermc.org",
    }),
}];

/// A debug selector of the linking section.
pub const LINK_SECTION: &str = "account-link-section";

/// One method's buttons: „Pokaż kod QR” (toggles its code) and, for a method with a server, „Dodaj serwer”.
pub struct LinkButtons {
    pub toggle: Stateful<Div>,
    pub add_server: Option<Stateful<Div>>,
}

/// Profil's linking section: the heading, then each method as one card: its name and when it applies across the
/// full width, its steps, one row of buttons and, once asked (`shown`), its QR code. `buttons[i]` is method `i`'s.
pub fn link_section(
    lang: Lang,
    buttons: Vec<LinkButtons>,
    shown: Option<usize>,
    module: gpui::Pixels,
    address: bool,
) -> Div {
    let heading = div()
        .px(space(2))
        .text(theme::LABEL)
        .text_color(rgb(theme::INK))
        .child(t(lang, Str::LinkHeading));
    div()
        .debug_selector(|| LINK_SECTION.into())
        .w_full()
        .flex()
        .flex_col()
        .gap(space(3))
        .child(heading)
        .children(
            buttons
                .into_iter()
                .zip(LINK_METHODS)
                .enumerate()
                .map(|(i, (b, method))| {
                    let panel = (shown == Some(i))
                        .then(|| pgl_core::qr_matrix(method.url).ok())
                        .flatten()
                        .map(|m| {
                            let url = method.url.strip_prefix("https://").unwrap_or(method.url);
                            qr_panel(lang, &m, url, module, address)
                        });
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(space(2))
                        .p(space(5))
                        .rounded(theme::radius())
                        .border(theme::thin())
                        .border_color(rgb(theme::LINE))
                        .bg(rgb(theme::SURFACE))
                        .child(
                            div()
                                .text(theme::LABEL)
                                .text_color(rgb(theme::INK))
                                .child(t(lang, method.name)),
                        )
                        .child(
                            div()
                                .text(theme::BODY)
                                .text_color(rgb(theme::MUTED))
                                .child(t(lang, method.when)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(space(1))
                                .text(theme::BODY)
                                .text_color(rgb(theme::INK))
                                .children(
                                    method
                                        .steps
                                        .iter()
                                        .enumerate()
                                        .map(|(n, s)| format!("{}. {}", n + 1, t(lang, *s))),
                                ),
                        )
                        .child(
                            div()
                                .pt(space(1))
                                .flex()
                                .gap(space(3))
                                .child(b.toggle)
                                .children(b.add_server),
                        )
                        .children(panel)
                }),
        )
}

/// What the account is positively known to own, as one plain sentence (`owns` = Java, Bedrock as the sign-in saw
/// them): Java always, Bedrock only when the entitlements listed it; never a negative.
pub fn owns_line(lang: Lang, owns: (bool, bool)) -> Option<&'static str> {
    match owns {
        (true, true) => Some(t(lang, Str::OwnJavaBedrock)),
        (true, false) => Some(t(lang, Str::OwnJava)),
        _ => None,
    }
}

/// The name-change address as a person reads it: without the `https://www.`.
pub fn shown_name_url() -> &'static str {
    let url = crate::i18n::NAME_CHANGE_URL;
    url.strip_prefix("https://www.").unwrap_or(url)
}

/// Konto with stored accounts: a card per account (the primary first), its buttons inside it
/// under the name, then `footer` („Dodaj konto”, Skórka, back) under the cards, from the body's top.
pub fn list_body(
    lang: Lang,
    rows: Vec<Row>,
    art: Option<home::Art>,
    footer: Vec<Stateful<Div>>,
) -> Div {
    let cards = rows.into_iter().enumerate().map(|(i, row)| {
        let line = t(
            lang,
            match (row.primary, row.needs_sign_in) {
                (true, false) => Str::AccountPrimary,
                (false, false) => Str::AccountMicrosoft,
                (true, true) => Str::AccountPrimaryExpired,
                (false, true) => Str::AccountExpired,
            },
        );
        // A sign-in that ran out is something to do (amber, as the sign-in screen says it); the primary account
        // signed in is how it should be (green); another account plain.
        let tone = if row.needs_sign_in {
            theme::TEXT_WARN
        } else if row.primary {
            theme::TEXT_OK
        } else {
            theme::MUTED
        };
        div()
            .debug_selector(move || format!("{ROW}-{i}"))
            .w_full()
            .flex()
            .items_center()
            .gap(space(5))
            .px(space(6))
            .py(space(4))
            .rounded(theme::radius())
            .border(theme::thin())
            .border_color(rgb(if row.primary {
                theme::MUTED
            } else {
                theme::LINE
            }))
            .bg(rgb(theme::SURFACE))
            // Where the name and both buttons do not fit on one line (the Deck's panel, a
            // 16-letter name), the buttons go to the next one; the name never wraps.
            .flex_wrap()
            .child(
                div()
                    .flex_1()
                    .min_w(rems(NAME_REM))
                    .flex()
                    .items_center()
                    .gap(space(5))
                    .child(face(row.face.as_deref(), 4.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(space(1))
                            .child(
                                div()
                                    .debug_selector(move || format!("{NAME_ROW}-{i}"))
                                    .whitespace_nowrap()
                                    .text(theme::HEADING)
                                    .text_color(rgb(theme::INK))
                                    .child(row.name),
                            )
                            .child(div().text(theme::CAPTION).text_color(rgb(tone)).child(line)),
                    ),
            )
            // In a window narrower than the buttons, they go over more lines (never cut at the card's edge).
            .child(
                div()
                    .flex_none()
                    .max_w_full()
                    .flex()
                    .flex_wrap()
                    .gap(space(3))
                    .children(row.buttons),
            )
    });
    let column = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(space(4))
        .w(rems(LIST_REM))
        .max_w_full()
        .children(cards)
        .child(
            div()
                .pt(space(2))
                .flex()
                .items_center()
                .gap(space(4))
                .children(footer),
        );
    home::stage_rising(art, LIST_REM, column)
}

/// The room for the face and the longest Minecraft name (16 letters) beside it, in rem.
const NAME_REM: f32 = 21.0;

/// The width of Konto's list, in rem: wider than Home's tile, so a name and both buttons
/// stand on one line.
pub const LIST_REM: f32 = home::HERO_REM * 1.6;

/// The label of an account's button: sign out, or, with nobody signed in, sign in.
pub fn action_label(accounts: &[PlayerSummary]) -> Str {
    if accounts.is_empty() {
        Str::SignIn
    } else {
        Str::SignOut
    }
}

/// The screen's body, built like Home (`home::stage`): the account's card in the place of
/// Home's tile, with the castle beside it, and under it, where Home's buttons are, the
/// buttons of the reducer's row: `back`, then `actions` (one per account; signed out, the one that signs
/// in), all with their mouse handlers attached.
pub fn body(
    info: CardInfo<'_>,
    art: Option<home::Art>,
    actions: Vec<Stateful<Div>>,
    back: Stateful<Div>,
) -> Div {
    // „Wstecz” first in the row (review item 18).
    card_body(
        info,
        art,
        None,
        std::iter::once(back).chain(actions).collect(),
    )
}

/// What an account card says: the accounts (the first is shown), its skin's `face`, its Xbox `gamertag`, `owns`
/// (Java, Bedrock as positively known) and the body's height in rem.
pub struct CardInfo<'a> {
    pub lang: Lang,
    pub accounts: &'a [PlayerSummary],
    pub face: Option<&'a [u32]>,
    pub gamertag: Option<&'a str>,
    pub owns: Option<(bool, bool)>,
    /// The window is wide enough for Profil's two columns (card and name left, linking right).
    pub wide: bool,
}

/// The face a card draws: only for a signed-in account and a whole 8×8 face.
fn card_face(signed_in: bool, face: Option<&[u32]>) -> Option<&[u32]> {
    face.filter(|f| signed_in && f.len() == 64)
}

/// What the account card's first line carries: the skin's face (the same squares as Konto's list, 4 rem) once
/// the account is signed in and its face cached, else the person icon (signed out, or the skin not loaded yet).
fn card_icon(signed_in: bool, face_pixels: Option<&[u32]>, tone: u32) -> gpui::AnyElement {
    match card_face(signed_in, face_pixels) {
        Some(pixels) => face(Some(pixels), FACE_REM).into_any_element(),
        None => widgets::icon_of(Icon::Person, tone, space(10)).into_any_element(),
    }
}

/// A signed-in card's second line: „Konto Microsoft”, and the Xbox gamertag after it when it is known.
pub fn status_line(lang: Lang, gamertag: Option<&str>) -> SharedString {
    match gamertag {
        Some(tag) => format!(
            "{} · {}: {tag}",
            t(lang, Str::AccountMicrosoft),
            t(lang, Str::AccountGamertag)
        )
        .into(),
        None => t(lang, Str::AccountMicrosoft).into(),
    }
}

/// The side of the face in an account card, in rem (Konto's list uses the same).
pub const FACE_REM: f32 = 4.0;

/// The account's card with `buttons` under it: Konto's body when nobody is listed, and Home's Profil tab
/// (which has no way back). The first account's `face` stands in the icon's place; `owns` (what is positively known to be owned, one sentence)
/// and `sections` (the name-change and linking lines) go under the card, before the buttons. The second line is the account's status in Konto's words
/// and colours (amber when its sign-in ran out).
pub fn card_body(
    info: CardInfo<'_>,
    art: Option<home::Art>,
    sections: Option<ProfileSections>,
    buttons: Vec<Stateful<Div>>,
) -> Div {
    let CardInfo {
        lang,
        accounts,
        face,
        gamertag,
        owns,
        wide,
    } = info;
    let (tone, line_tone, title, line): (u32, u32, SharedString, SharedString) =
        match accounts.first() {
            Some(player) if player.needs_sign_in => (
                theme::INK,
                theme::TEXT_WARN,
                player.name.clone().into(),
                t(lang, Str::AccountPrimaryExpired).into(),
            ),
            Some(player) => (
                theme::INK,
                theme::MUTED,
                player.name.clone().into(),
                status_line(lang, gamertag),
            ),
            None => (
                theme::MUTED,
                theme::MUTED,
                t(lang, Str::NotSignedIn).into(),
                t(lang, Str::HintSignIn).into(),
            ),
        };
    let icon = card_icon(!accounts.is_empty(), face, tone);
    let owns_text = owns.and_then(|o| owns_line(lang, o));
    // Signed in on Profil: the buttons stand inside the card on its right (as Konto's card holds its own), and the
    // name-change and linking sections follow it; elsewhere the card is the plain one with its buttons under it.
    let in_card = sections.is_some();
    let (card, buttons) = if in_card {
        // The editions line is the card's third line, in the OK colour. Two columns: the buttons under the text
        // (the status line keeps one line); one column: at the card's right, one above the other.
        let third = owns_text.map(|text| (SharedString::from(text), theme::TEXT_OK));
        let group = div().flex().gap(space(3)).children(buttons);
        let (trailing, below) = if wide {
            (None, Some(group.into_any_element()))
        } else {
            (Some(group.flex_none().flex_col().into_any_element()), None)
        };
        let card = widgets::card_with(icon, title, line, line_tone, third, trailing, below)
            .items_center()
            .debug_selector(|| PANEL.into());
        (card, Vec::new())
    } else {
        (
            widgets::card_toned(icon, title, line, line_tone).debug_selector(|| PANEL.into()),
            buttons,
        )
    };
    let Some(ProfileSections { name, link }) = sections else {
        let card = card.into_any_element();
        return home::stage_rising(art, home::SOLID_REM, home::card_column(card, buttons, None));
    };
    if wide {
        // Two columns, no picture: the account and its name on the left, the ways to link on the right.
        let left = div()
            .flex_none()
            .w(rems(PROFILE_LEFT_REM))
            .flex()
            .flex_col()
            .gap(space(4))
            .child(card)
            .child(name);
        let right = div().flex_1().min_w_0().child(link);
        let column = div()
            .w_full()
            .flex()
            .items_start()
            .gap(space(8))
            .child(left)
            .child(right);
        return home::stage_rising(None, home::SOLID_REM, column);
    }
    // One column: the card, the name, then the linking, under the picture's side as on Konto.
    let column = div()
        .w(rems(home::HERO_REM))
        .max_w_full()
        .flex()
        .flex_col()
        .gap(space(4))
        .child(card)
        .child(name)
        .child(link);
    home::stage_rising(art, home::SOLID_REM, column)
}

/// Profil's left column in two-column mode, in rem: wide enough for the face, the name, „Konto Microsoft · Gamertag: …”
/// on one line and the card's two buttons.
pub const PROFILE_LEFT_REM: f32 = 36.0;
/// The window width (rem) from which Profil has two columns: the left one, the linking card (about 22 rem) and the
/// margins and gap.
pub const PROFILE_WIDE_REM: f32 = PROFILE_LEFT_REM + 2.0 + 22.0 + 2.0 * theme::SAFE_X;

/// Profil's two sections under the account card: the name-change line and the ways to link accounts.
pub struct ProfileSections {
    pub name: Div,
    pub link: Div,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::qr;

    // Profil has two columns at 1280 px (the Deck's 1280×800 included) and one stacked column at ~900 px.
    const _: () = assert!(PROFILE_WIDE_REM <= 1280.0 / 16.0);
    const _: () = assert!(PROFILE_WIDE_REM > 900.0 / 16.0);

    /// Every way to link accounts has its texts in both languages, 3–5 steps and an https official page.
    #[test]
    fn every_link_method_has_both_languages_steps_and_an_https_page() {
        assert!(!LINK_METHODS.is_empty());
        for m in LINK_METHODS {
            assert!((3..=5).contains(&m.steps.len()), "{}", m.url);
            assert!(
                m.url.starts_with("https://") && !m.url.contains(' '),
                "{}",
                m.url
            );
            assert!(pgl_core::qr_matrix(m.url).is_ok(), "{}", m.url);
            if let Some(s) = &m.server {
                assert!(
                    !s.address.contains("://") && !s.address.contains(' '),
                    "{}",
                    s.address
                );
                for lang in [Lang::Pl, Lang::En] {
                    assert!(!t(lang, s.name).trim().is_empty());
                }
                assert_ne!(t(Lang::Pl, s.name), t(Lang::En, s.name));
            }
            for lang in [Lang::Pl, Lang::En] {
                for s in [m.name, m.when].into_iter().chain(m.steps.iter().copied()) {
                    assert!(!t(lang, s).trim().is_empty());
                }
            }
            for s in m.steps {
                assert_ne!(t(Lang::Pl, *s), t(Lang::En, *s));
            }
        }
    }

    #[test]
    fn a_qr_address_breaks_only_after_a_slash_and_loses_nothing() {
        assert_eq!(
            url_parts(shown_name_url()),
            ["minecraft.net/", "pl-pl/", "msaprofile/", "mygames"]
        );
        for url in [shown_name_url(), "geysermc.org/wiki/floodgate/linking"] {
            assert_eq!(url_parts(url).concat(), url);
            assert!(
                url_parts(url).iter().all(|p| p.chars().count() <= 16),
                "{url}"
            );
        }
    }

    #[test]
    fn the_owned_editions_are_one_sentence_and_never_a_negative() {
        assert_eq!(
            owns_line(Lang::Pl, (true, false)),
            Some("Posiadasz wersję Java")
        );
        assert_eq!(
            owns_line(Lang::Pl, (true, true)),
            Some("Posiadasz wersje Java i\u{a0}Bedrock")
        );
        assert_eq!(
            owns_line(Lang::En, (true, false)),
            Some("You own the Java edition")
        );
        assert_eq!(
            owns_line(Lang::En, (true, true)),
            Some("You own the Java and Bedrock editions")
        );
        assert_eq!(owns_line(Lang::Pl, (false, false)), None);
    }

    #[test]
    fn the_card_says_the_gamertag_after_the_account_kind_in_both_languages() {
        assert_eq!(status_line(Lang::Pl, None), "Konto Microsoft");
        assert_eq!(
            status_line(Lang::Pl, Some("GraczDemo")),
            "Konto Microsoft · Gamertag: GraczDemo"
        );
        assert_eq!(
            status_line(Lang::En, Some("GraczDemo")),
            "Microsoft account · Gamertag: GraczDemo"
        );
    }

    /// The card draws the face only when signed in and the face is whole (8×8); else the person icon.
    #[test]
    fn a_card_shows_a_face_only_when_signed_in_and_whole() {
        let whole = [0xff00_00ffu32; 64];
        assert_eq!(card_face(true, Some(&whole)), Some(&whole[..]));
        assert_eq!(card_face(false, Some(&whole)), None);
        assert_eq!(card_face(true, Some(&whole[..10])), None);
        assert_eq!(card_face(true, None), None);
    }

    /// The name-change code holds the page on minecraft.net and nothing else (read back as a phone would), and the
    /// line says the rules in both languages (design „Name change – information only”).
    #[test]
    fn the_name_change_code_holds_the_minecraft_net_page_and_the_line_the_rules() {
        let matrix = name_qr().expect("the address encodes");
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
        assert_eq!(
            content,
            "https://www.minecraft.net/pl-pl/msaprofile/mygames"
        );
        assert_eq!(shown_name_url(), "minecraft.net/pl-pl/msaprofile/mygames");
        for lang in [Lang::Pl, Lang::En] {
            let rules = t(lang, Str::AccountNameRules);
            assert!(
                rules.contains("minecraft.net") && rules.contains("30") && rules.contains("3–16"),
                "{rules}"
            );
        }
        assert!(t(Lang::Pl, Str::AccountNameRules).contains("raz na 30\u{a0}dni"));
        assert!(t(Lang::En, Str::AccountNameRules).contains("once every 30 days"));
    }
}
