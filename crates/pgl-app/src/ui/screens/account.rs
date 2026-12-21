//! Konto: the accounts stored on this device (split screen S6.3), one card each in the
//! place of Home's tile – the skin's face, the name, „Główne konto” on the primary (listed
//! first), „Ustaw jako główne” and „Usuń z tego urządzenia” – then „Dodaj konto”, Skórka and
//! the way back. An account whose saved sign-in Microsoft refused keeps its card („logowanie
//! wygasło”, „Zaloguj ponownie” first). Signed out, one card says so and the button signs in. Home's Profil tab shows
//! the primary account ([`profile_body`]: its card with the skin's figure, the name card, the ways to link accounts).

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

/// The side of a Profil QR code in its dialog, in rem (scaled with the UI): about 260 px on a 1080p TV, big enough to
/// scan from a sofa.
pub const NAME_QR_REM: f32 = 12.0;
/// The least width of the address beside a QR code, in rem: narrower, it goes under the code.
pub const QR_ADDRESS_MIN_REM: f32 = 13.0;
/// A debug selector of the address beside the code.
pub const NAME_URL: &str = "account-name-url";
/// A debug selector of Profil's name card.
pub const NAME_CARD: &str = "account-name-card";

/// A Profil card under its column's heading: the outline and fill of every card of the page.
fn section_card() -> Div {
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
}

/// A Profil column's heading, as Biblioteka's „Polecamy” and „Twoje gry”.
fn section_heading(text: &'static str) -> Div {
    div()
        .flex_none()
        .text(theme::HEADING)
        .text_color(rgb(theme::INK))
        .child(text)
}

/// Profil's name card (design „Name change – information only”): the rules in plain words and `button`, which shows
/// the QR code of the page on minecraft.net in a dialog ([`qr_dialog`]). The launcher never changes the name itself.
pub fn name_card(lang: Lang, button: Stateful<Div>) -> Div {
    section_card()
        .debug_selector(|| NAME_CARD.into())
        .child(
            div()
                .text(theme::LABEL)
                .text_color(rgb(theme::INK))
                .child(t(lang, Str::AccountNameTitle)),
        )
        .child(
            div()
                .text(theme::BODY)
                .text_color(rgb(theme::MUTED))
                .child(t(lang, Str::AccountNameRules)),
        )
        .child(div().pt(space(1)).flex().child(button))
}

/// A debug selector of the QR dialog's panel.
pub const QR_DIALOG: &str = "account-qr-dialog";

/// A Profil QR code in its dialog: what it leads to as the heading, the code with the hint and the address beside
/// it, and `close`. As tall as the code and no more, so it fits every window the page fits (the page itself never
/// grows: a code that opened inside its card pushed what stood under it below the fold).
pub fn qr_dialog(
    lang: Lang,
    title: SharedString,
    matrix: &pgl_core::QrMatrix,
    url: &str,
    module: gpui::Pixels,
    close: Stateful<Div>,
) -> Div {
    div()
        .debug_selector(|| QR_DIALOG.into())
        .flex()
        .flex_col()
        .gap(space(5))
        .child(
            div()
                .text(theme::HEADING)
                .text_color(rgb(theme::INK))
                .child(title),
        )
        .child(qr_panel(lang, matrix, url, module))
        .child(div().flex().child(close))
}

/// The QR code of `url` with the hint and the address beside it (under it where both do not fit side by side).
fn qr_panel(lang: Lang, m: &pgl_core::QrMatrix, url: &str, module: gpui::Pixels) -> Div {
    div()
        .debug_selector(|| NAME_QR.into())
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(space(6))
        .child(
            div()
                .flex_none()
                .child(crate::ui::qr::qr_element(m, module)),
        )
        .child(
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
                    // The address breaks only after a slash, each piece whole, so it stays inside the panel at any
                    // width.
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
                ),
        )
}

/// An address cut after each slash (the slash stays with its piece): where it may break onto the next line.
pub fn url_parts(url: &str) -> Vec<&str> {
    url.split_inclusive('/').collect()
}

/// The debug selector of the QR panel address's piece `i` ([`url_parts`]).
pub fn url_part(i: usize) -> String {
    format!("{NAME_URL}-{i}")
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

/// One method's buttons: „Pokaż kod QR” (its page's code in a dialog) and, for a method with a server, „Dodaj
/// serwer”.
pub struct LinkButtons {
    pub show: Stateful<Div>,
    pub add_server: Option<Stateful<Div>>,
}

/// The address of a linking method's page as a person reads it: without the `https://`.
pub fn shown_link_url(method: &LinkMethod) -> &'static str {
    method.url.strip_prefix("https://").unwrap_or(method.url)
}

/// Profil's linking cards: each method as one card: its name and when it applies, its steps and one row of
/// buttons. `buttons[i]` is method `i`'s.
pub fn link_cards(lang: Lang, buttons: Vec<LinkButtons>) -> Div {
    div()
        .debug_selector(|| LINK_SECTION.into())
        .w_full()
        .flex()
        .flex_col()
        .gap(space(3))
        .children(buttons.into_iter().zip(LINK_METHODS).map(|(b, method)| {
            section_card()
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
                        .flex_wrap()
                        .gap(space(3))
                        .child(b.show)
                        .children(b.add_server),
                )
        }))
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
    card_body(info, art, std::iter::once(back).chain(actions).collect())
}

/// What an account card says: the accounts (the first is shown), its skin's `face`, its Xbox `gamertag`, `owns`
/// (Java, Bedrock as positively known) and the body's height in rem.
pub struct CardInfo<'a> {
    pub lang: Lang,
    pub accounts: &'a [PlayerSummary],
    pub face: Option<&'a [u32]>,
    pub gamertag: Option<&'a str>,
    pub owns: Option<(bool, bool)>,
    /// The window is wide enough for Profil's two columns (the account and its name left, linking right).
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

/// Profil's card says the Xbox gamertag on its own line, when it is known.
pub fn gamertag_line(lang: Lang, gamertag: &str) -> SharedString {
    format!("{}: {gamertag}", t(lang, Str::AccountGamertag)).into()
}

/// The side of the face in an account card, in rem (Konto's list uses the same).
pub const FACE_REM: f32 = 4.0;
/// The side of the face in Profil's card while the skin's figure is not there, in rem.
pub const PROFILE_FACE_REM: f32 = 6.0;
/// The skin's figure in Profil's card, in rem: the 3D preview's picture (`skin3d::PICTURE_REM`, 5:9) at 0.7.
pub const FIGURE_REM: (f32, f32) = (7.0, 12.6);
/// A debug selector of the figure in Profil's card.
pub const FIGURE: &str = "account-figure";

/// The account's card with `buttons` under it: Konto's body when nobody is listed, and Home's Profil signed out.
/// The second line is the account's status in Konto's words and colours (amber when its sign-in ran out).
pub fn card_body(info: CardInfo<'_>, art: Option<home::Art>, buttons: Vec<Stateful<Div>>) -> Div {
    let CardInfo {
        lang,
        accounts,
        face,
        ..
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
                t(lang, Str::AccountMicrosoft).into(),
            ),
            None => (
                theme::MUTED,
                theme::MUTED,
                t(lang, Str::NotSignedIn).into(),
                t(lang, Str::HintSignIn).into(),
            ),
        };
    let icon = card_icon(!accounts.is_empty(), face, tone);
    let card = widgets::card_toned(icon, title, line, line_tone)
        .debug_selector(|| PANEL.into())
        .into_any_element();
    home::stage_rising(art, home::SOLID_REM, home::card_column(card, buttons, None))
}

/// Profil's left column in two-column mode, in rem: wide enough for the figure, a 16-letter name at title size and
/// the card's two buttons.
pub const PROFILE_LEFT_REM: f32 = 36.0;
/// The window width (rem) from which Profil has two columns: the left one, the linking card (about 22 rem) and the
/// margins and gap.
pub const PROFILE_WIDE_REM: f32 = PROFILE_LEFT_REM + 2.0 + 22.0 + 2.0 * theme::SAFE_X;

/// What Profil shows signed in, beside the card's own texts: the skin's `figure` (its 3D picture, when it is
/// drawn), the card's `buttons` („Wyloguj”, „Skórka”), the name card's button and the linking methods' buttons.
pub struct Profile {
    pub figure: Option<gpui::AnyElement>,
    pub buttons: Vec<Stateful<Div>>,
    pub name: Stateful<Div>,
    pub link: Vec<LinkButtons>,
}

/// Profil's account card: who plays, at a glance. The skin's figure (else its face) on the left; beside it the
/// name, the largest text of the page, then the account's kind, its gamertag, what it owns (the one coloured
/// line) and the card's buttons.
fn profile_card(
    info: &CardInfo<'_>,
    figure: Option<gpui::AnyElement>,
    buttons: Vec<Stateful<Div>>,
) -> Div {
    let lang = info.lang;
    let player = info.accounts.first();
    let expired = player.is_some_and(|p| p.needs_sign_in);
    let name: SharedString = player.map_or_else(
        || t(lang, Str::NotSignedIn).into(),
        |p| p.name.clone().into(),
    );
    let picture = match figure {
        Some(figure) => div()
            .debug_selector(|| FIGURE.into())
            .flex_none()
            .w(rems(FIGURE_REM.0))
            .h(rems(FIGURE_REM.1))
            .child(figure)
            .into_any_element(),
        None => match card_face(player.is_some(), info.face) {
            Some(pixels) => face(Some(pixels), PROFILE_FACE_REM).into_any_element(),
            None => widgets::icon_of(Icon::Person, theme::INK, space(10)).into_any_element(),
        },
    };
    let line =
        |text: SharedString, tone: u32| div().text(theme::BODY).text_color(rgb(tone)).child(text);
    let status = if expired {
        line(t(lang, Str::AccountPrimaryExpired).into(), theme::TEXT_WARN)
    } else {
        line(t(lang, Str::AccountMicrosoft).into(), theme::MUTED)
    };
    div()
        .debug_selector(|| PANEL.into())
        .w_full()
        .flex()
        .items_center()
        .gap(space(6))
        .p(space(6))
        .rounded(theme::radius())
        .border(theme::thin())
        .border_color(rgb(theme::LINE))
        .bg(rgb(theme::SURFACE))
        .child(picture)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(space(1))
                .child(
                    div()
                        .debug_selector(|| NAME.into())
                        .whitespace_nowrap()
                        .text(theme::TITLE)
                        .text_color(rgb(theme::INK))
                        .child(name),
                )
                .child(status)
                .children(
                    info.gamertag
                        .map(|tag| line(gamertag_line(lang, tag), theme::MUTED)),
                )
                .children(
                    info.owns
                        .and_then(|o| owns_line(lang, o))
                        .map(|text| line(text.into(), theme::TEXT_OK)),
                )
                .child(
                    div()
                        .pt(space(3))
                        .flex()
                        .flex_wrap()
                        .gap(space(3))
                        .children(buttons),
                ),
        )
}

/// Home's Profil, signed in. Two columns where the window has the width, each under its heading as Biblioteka's
/// sections are: „Konto” (the account card, the name card) and the ways to link Java and Bedrock. Nothing on it
/// grows or opens in place, so every state fits the body without a scroll; a QR code opens in a dialog. A narrow
/// window stacks the same cards in one column.
pub fn profile_body(info: CardInfo<'_>, profile: Profile) -> Div {
    let lang = info.lang;
    let Profile {
        figure,
        buttons,
        name,
        link,
    } = profile;
    let account = div()
        .flex()
        .flex_col()
        .gap(space(3))
        .child(section_heading(t(lang, Str::Account)))
        .child(profile_card(&info, figure, buttons))
        .child(name_card(lang, name));
    let linking = div()
        .flex()
        .flex_col()
        .gap(space(3))
        .child(section_heading(t(lang, Str::LinkHeading)))
        .child(link_cards(lang, link));
    let column = if info.wide {
        div()
            .w_full()
            .flex()
            .items_start()
            .gap(space(8))
            .child(account.flex_none().w(rems(PROFILE_LEFT_REM)))
            .child(linking.flex_1().min_w_0())
    } else {
        div()
            .w(rems(PROFILE_LEFT_REM))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(space(6))
            .child(account)
            .child(linking)
    };
    home::stage_rising(None, home::SOLID_REM, column)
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
    fn the_card_says_the_gamertag_on_its_own_line_in_both_languages() {
        assert_eq!(gamertag_line(Lang::Pl, "GraczDemo"), "Gamertag: GraczDemo");
        assert_eq!(gamertag_line(Lang::En, "GraczDemo"), "Gamertag: GraczDemo");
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
