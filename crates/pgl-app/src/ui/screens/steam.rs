//! Steam: adding the launcher to Steam. Each state of the flow is one card built like Home
//! (`home::stage`): the card in the place of Home's tile, the castle on the right, the
//! reducer's buttons under the card. The card says what the state is about as its heading,
//! with what fits it under the heading:
//!
//! - before: what adding does, with the cover it brings beside the text; „Dodaj do Steam” /
//!   „Dodaj ponownie” and „Wstecz”;
//! - at work: what happens and that going back does not stop it, a waiting bar, „Wstecz”;
//! - after: how it ended in the past tense, with its icon (done, something to do, failed),
//!   each account by its Steam name with what happened there, what to do next (the way to
//!   the desktop as numbered steps), and „Spróbuj ponownie” or „Sprawdź ponownie” first,
//!   focused. The way out says „Gotowe” only where the launcher was added everywhere;
//!   wherever nothing was done it says „Wstecz”, as B does.
//!
//! Every state starts at the top of Home's tile, so the heading never moves between
//! states; a card too tall to end above the bar there rises only as much as it must.

use gpui::{
    AnyElement, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Stateful,
    Styled as _, div, img, rems, rgb,
};

use crate::backend::{SteamAccount, SteamOutcome};
use crate::i18n::{self, Lang, Str, t};
use crate::state::{AppState, SteamView, ToastKind, steam_tone};
use crate::theme::{self, TextStyleExt as _, space};
use crate::ui::brand;
use crate::ui::screens::home;
use crate::ui::widgets::{self, Notice};

/// The card's width, in rem: wider than Home's tile, for the longer texts (the page is solid
/// under it and the castle fades in to its right, as beside the sign-in code).
pub const CARD_REM: f32 = 44.0;
/// The cover's width in the card before adding and at work, in rem (600×900, so 1.5 times as
/// high): what will be in the library, beside what is said about it.
pub const COVER_REM: f32 = 6.0;
/// At most this many accounts are listed; the rest are counted in one line (problems first).
pub const MAX_ACCOUNTS: usize = 3;
/// On the page that also says how to add the launcher by hand (and shows its file), only the
/// first account with a problem is named and the rest counted, so the card still ends above
/// the bar on the smallest screens (a 1080p screen at scale 2 has the fewest rem).
pub const MAX_ACCOUNTS_BY_HAND: usize = 1;
/// Debug selectors of the screen's parts.
pub const CARD: &str = "steam-card";
pub const HEADLINE: &str = "steam-headline";
pub const LINE: &str = "steam-line";
pub const ACCOUNT: &str = "steam-account";
pub const PATH: &str = "steam-path";
pub const COVER: &str = "steam-cover";
pub const STEP: &str = "steam-step";
pub const CAVEAT: &str = "steam-caveat";

/// One account in the list: done or not, its name, and what happened there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountLine {
    pub kind: Notice,
    pub name: String,
    pub status: String,
}

/// What one state of the screen shows, top to bottom (the buttons come from the reducer).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    /// The icon beside the headline: none before anything was asked.
    pub kind: Option<Notice>,
    pub headline: String,
    /// Paragraphs under the headline.
    pub lines: Vec<String>,
    /// Numbered steps under the paragraphs, one to a line (the way to the desktop).
    pub steps: Vec<String>,
    /// The accounts, problems first, at most [`MAX_ACCOUNTS`].
    pub accounts: Vec<AccountLine>,
    /// "…and 2 more accounts" under a list cut short.
    pub more: Option<String>,
    /// Paragraphs under the list (what to do next).
    pub after: Vec<String>,
    /// Something that went well with a catch (a Flatpak Steam beside the native one): with
    /// the warning's icon on its own line, so the heading keeps the success tick.
    pub caveat: Option<String>,
    /// The launcher's place, on a line of its own, where it has to be added by hand.
    pub path: Option<String>,
    /// At work: a waiting bar under the text.
    pub working: bool,
    /// The cover is shown in the card beside the text (before and at work); after an answer
    /// the icon of how it ended stands there.
    pub cover: bool,
}

fn s(lang: Lang, text: Str) -> String {
    t(lang, text).to_string()
}

/// The accounts' lines: those with something to do first, in the order Steam lists them.
fn account_lines(
    lang: Lang,
    accounts: &[SteamAccount],
    max: usize,
) -> (Vec<AccountLine>, Option<String>) {
    let mut lines: Vec<(bool, AccountLine)> = accounts
        .iter()
        .map(|a| {
            let name = i18n::steam_account_name(lang, a.name.as_deref());
            let (kind, status) = match &a.report.problem {
                Some(pgl_core::steam::shortcut::UserProblem::CorruptVdf(_)) => {
                    (Notice::Error, Str::SteamAccountDamaged)
                }
                Some(_) => (Notice::Error, Str::SteamAccountNotWritten),
                None if a.duplicates > 0 => (Notice::Warning, Str::SteamAccountDuplicate),
                None => (Notice::Success, Str::SteamAccountAdded),
            };
            let line = AccountLine {
                kind,
                name,
                status: s(lang, status),
            };
            (kind == Notice::Success, line)
        })
        .collect();
    // A stable sort: problems first, each group in Steam's order.
    lines.sort_by_key(|(fine, _)| *fine);
    let more = lines.len().saturating_sub(max);
    let lines = lines.into_iter().take(max).map(|(_, l)| l).collect();
    (lines, (more > 0).then(|| i18n::more_accounts(lang, more)))
}

/// The launcher's place as the screen shows it: a home folder as `~` (`/home/<user>/…`), so it
/// fits one line and reads as it is typed in a file picker.
pub fn shown_path(exe: &std::path::Path) -> String {
    let text = exe.display().to_string();
    let mut parts = text.splitn(4, '/');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(""), Some("home"), Some(user), Some(rest)) if !user.is_empty() => {
            format!("~/{rest}")
        }
        _ => text,
    }
}

/// The page of an answer.
fn result(lang: Lang, outcome: &SteamOutcome) -> Page {
    let headline = i18n::steam_headline(lang, outcome);
    let kind = Some(match steam_tone(outcome) {
        ToastKind::Info if matches!(outcome, SteamOutcome::Applied { .. }) => Notice::Success,
        ToastKind::Info => Notice::Info,
        ToastKind::Warning => Notice::Warning,
        ToastKind::Error => Notice::Error,
    });
    let plain = |text: Str| Page {
        kind,
        headline: headline.clone(),
        lines: vec![s(lang, text)],
        ..Page::default()
    };
    match outcome {
        SteamOutcome::Applied {
            accounts,
            flatpak,
            restarted,
            exe,
        } => {
            let added = accounts
                .iter()
                .filter(|a| a.report.problem.is_none())
                .count();
            let problem = |damaged: bool| {
                accounts.iter().any(|a| match &a.report.problem {
                    Some(pgl_core::steam::shortcut::UserProblem::CorruptVdf(_)) => damaged,
                    Some(_) => !damaged,
                    None => false,
                })
            };
            let (damaged, unwritten) = (problem(true), problem(false));
            let max = if damaged {
                MAX_ACCOUNTS_BY_HAND
            } else {
                MAX_ACCOUNTS
            };
            let (list, more) = account_lines(lang, accounts, max);
            let mut page = Page {
                kind,
                headline,
                accounts: list,
                more,
                ..Page::default()
            };
            if accounts.is_empty() {
                page.lines.push(s(lang, Str::SteamNoAccountText));
            } else if added == accounts.len() {
                page.lines.push(s(lang, Str::SteamInLibrary));
            }
            // That Steam started again is worth a line where all went well; beside problems
            // the room goes to what to do about them.
            if *restarted && !damaged && !unwritten {
                page.lines.push(s(lang, Str::SteamRestarted));
            }
            if accounts.iter().any(|a| a.duplicates > 0) {
                page.after.push(s(lang, Str::SteamDuplicateNote));
            }
            if unwritten {
                page.after.push(s(lang, Str::SteamNotWrittenNote));
            }
            // Added beside a Flatpak Steam: a success with a catch. The heading keeps its
            // tick; the catch has the warning's icon on its own line.
            if *flatpak {
                page.caveat = Some(s(lang, Str::SteamFlatpakNote));
                let tidy = accounts.iter().all(|a| a.duplicates == 0);
                if added == accounts.len() && added > 0 && tidy {
                    page.kind = Some(Notice::Success);
                }
            }
            // A damaged file is fixed by adding the launcher by hand there. A Flatpak Steam
            // could not start it from there, so it gets no path: native Steam is the way.
            if damaged {
                page.after.push(s(lang, Str::SteamDamagedByHand));
                page.path = Some(shown_path(exe));
            }
            page
        }
        // Not supported, and not to be worked around by hand: a sandboxed Steam cannot see the
        // launcher in ~/.local. The page says to install Steam natively.
        SteamOutcome::FlatpakOnly { .. } => Page {
            kind,
            headline,
            lines: vec![s(lang, Str::SteamFlatpakText)],
            ..Page::default()
        },
        SteamOutcome::NeedsRestart => plain(Str::SteamRestartText),
        SteamOutcome::DesktopOnly => Page {
            steps: [
                Str::SteamDesktopStep1,
                Str::SteamDesktopStep2,
                Str::SteamDesktopStep3,
                Str::SteamDesktopStep4,
            ]
            .map(|step| s(lang, step))
            .to_vec(),
            ..plain(Str::SteamDesktopText)
        },
        SteamOutcome::NoSteam => plain(Str::SteamNotFoundText),
        SteamOutcome::ShutdownTimedOut => plain(Str::SteamTimeoutText),
        SteamOutcome::AccountUnknown => plain(Str::SteamAccountUnknownText),
    }
}

/// What the screen shows in the state it is in.
pub fn page(state: &AppState) -> Page {
    let lang = state.lang;
    match &state.steam {
        SteamView::Idle if state.steam_added() => Page {
            headline: s(lang, Str::SteamAddedTitle),
            lines: vec![s(lang, Str::SteamAddedText)],
            cover: true,
            ..Page::default()
        },
        SteamView::Idle => Page {
            headline: s(lang, Str::SteamAddTitle),
            lines: vec![
                i18n::steam_intro(lang, state.steam_target.as_ref().map(|n| n.0.as_str())),
                s(lang, Str::SteamIntroRestart),
            ],
            cover: true,
            ..Page::default()
        },
        SteamView::Working { closing } => {
            let (headline, text) = if *closing {
                (Str::SteamClosing, Str::SteamClosingText)
            } else {
                (Str::SteamWorking, Str::SteamWorkingText)
            };
            Page {
                headline: s(lang, headline),
                lines: vec![s(lang, text)],
                working: true,
                cover: true,
                ..Page::default()
            }
        }
        SteamView::Done(outcome) => result(lang, outcome),
    }
}

/// The label of the first button before anything was asked.
pub fn add_label(state: &AppState) -> Str {
    if state.steam_added() {
        Str::AddAgain
    } else {
        Str::AddToSteam
    }
}

/// The label of the way out after an answer: „Gotowe” only where the launcher was added on
/// every account (something was done); everywhere else „Wstecz”, the word of B.
pub fn done_label(state: &AppState) -> Str {
    match &state.steam {
        SteamView::Done(SteamOutcome::Applied { accounts, .. })
            if !accounts.is_empty() && accounts.iter().all(|a| a.report.problem.is_none()) =>
        {
            Str::Done
        }
        _ => Str::Back,
    }
}

/// The label of "try again" after an answer: „Sprawdź ponownie” where something is to be
/// done in Steam first (install it, sign in), „Spróbuj ponownie” elsewhere.
pub fn retry_label(state: &AppState) -> Str {
    match &state.steam {
        SteamView::Done(SteamOutcome::NoSteam | SteamOutcome::AccountUnknown) => Str::CheckAgain,
        SteamView::Done(SteamOutcome::Applied { accounts, .. }) if accounts.is_empty() => {
            Str::CheckAgain
        }
        _ => Str::Retry,
    }
}

fn paragraph(text: String) -> Div {
    div()
        .debug_selector(|| LINE.into())
        .w_full()
        .text(theme::BODY)
        .text_color(rgb(theme::MUTED))
        .child(text)
}

/// An account on one line: its icon, its name, and after it what happened there (on the
/// next line when the two do not fit one).
fn account(line: AccountLine) -> Div {
    let (data, colour) = widgets::notice_icon(line.kind);
    div()
        .debug_selector(|| ACCOUNT.into())
        .w_full()
        .flex()
        .items_start()
        .gap(space(3))
        .child(widgets::icon(data, colour).mt(theme::thin()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_wrap()
                .gap_x(space(3))
                .child(
                    div()
                        .text(theme::LABEL)
                        .text_color(rgb(theme::INK))
                        .child(line.name),
                )
                // What happened there, in its notice's colour (added in green, failed in red).
                .child(
                    div()
                        .text(theme::BODY)
                        .text_color(rgb(widgets::notice_text(line.kind, theme::MUTED)))
                        .child(line.status),
                ),
        )
}

/// A numbered step: its number in a quiet disc (no outline: it is not a control), the step
/// in full ink beside it, on one line.
fn step(number: usize, text: String) -> Div {
    let disc = theme::BODY.size * theme::BODY.line;
    div()
        .debug_selector(|| STEP.into())
        .w_full()
        .flex()
        .items_center()
        .gap(space(3))
        .child(
            div()
                .flex_none()
                .size(rems(disc))
                .rounded(rems(disc / 2.0))
                .bg(rgb(theme::LINE))
                .flex()
                .items_center()
                .justify_center()
                .text(theme::CAPTION)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(theme::INK))
                .child(number.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text(theme::BODY)
                .text_color(rgb(theme::INK))
                .child(text),
        )
}

/// The cover the launcher brings to the library, small, beside the text.
fn cover() -> Option<AnyElement> {
    brand::steam_cover().map(|image| {
        div()
            .debug_selector(|| COVER.into())
            .flex_none()
            .rounded(theme::radius())
            .overflow_hidden()
            .border(theme::thin())
            .border_color(rgb(theme::LINE))
            .child(img(image).w(rems(COVER_REM)).h(rems(COVER_REM * 1.5)))
            .into_any_element()
    })
}

/// The state's card: at the left the icon of how it ended (or, before an answer, the cover);
/// beside it the heading and under it the text, the steps, the accounts, what to do next,
/// the catch, the launcher's place and the waiting bar. At least as tall as Home's tile, so
/// the buttons of the short states stand where Home's stand.
pub fn card(page: Page, still: bool) -> Div {
    let lead: Option<AnyElement> = match page.kind {
        Some(kind) => {
            let (data, colour) = widgets::notice_icon(kind);
            Some(
                widgets::icon(data, colour)
                    .size(space(10))
                    .into_any_element(),
            )
        }
        None if page.cover => cover(),
        None => None,
    };
    let headline = div()
        .debug_selector(|| HEADLINE.into())
        .w_full()
        .text(theme::HEADING)
        .text_color(rgb(theme::INK))
        .child(page.headline);
    let accounts = (!page.accounts.is_empty()).then(|| {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(space(2))
            .children(page.accounts.into_iter().map(account))
            .children(page.more.map(paragraph))
    });
    let steps = (!page.steps.is_empty()).then(|| {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(space(2))
            .children((page.steps.into_iter().enumerate()).map(|(i, text)| step(i + 1, text)))
    });
    let path = page.path.map(|path| {
        div()
            .debug_selector(|| PATH.into())
            .w_full()
            .px(space(4))
            .py(space(2))
            .rounded(theme::radius())
            .bg(rgb(theme::BG))
            .text(theme::CAPTION)
            .text_color(rgb(theme::INK))
            .child(path)
    });
    let content =
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(space(3))
            .child(headline)
            .children(page.lines.into_iter().map(paragraph))
            .children(steps)
            .children(accounts)
            .children(page.after.into_iter().map(paragraph))
            .children(page.caveat.map(|text| {
                widgets::message(Notice::Warning, text).debug_selector(|| CAVEAT.into())
            }))
            .children(path)
            .children(page.working.then(|| {
                div()
                    .w_full()
                    .pt(space(1))
                    .child(widgets::progress_waiting(still))
            }));
    div()
        .debug_selector(|| CARD.into())
        .w_full()
        .min_h(rems(home::TILE_HIGH_REM))
        .flex()
        .items_start()
        .gap(space(5))
        .p(space(6))
        .rounded(theme::radius())
        .border(theme::thin())
        .border_color(rgb(theme::LINE))
        .bg(rgb(theme::SURFACE))
        .children(lead)
        .child(content)
}

/// The screen's body: the state's card where Home's tile stands, the buttons of the
/// reducer's row under it, and the castle (`art`) on the right.
pub fn body(state: &AppState, buttons: Vec<Stateful<Div>>, art: Option<home::Art>) -> Div {
    // A frozen clock (the rig's shots): the waiting bar stands still.
    let still = state.frozen_now.is_some();
    let card = card(page(state), still);
    home::stage_rising(
        art,
        CARD_REM,
        home::card_column(card.into_any_element(), buttons, Some(CARD_REM)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{BackendEvent, JavaTile};
    use crate::settings::AppSettings;
    use crate::state::Msg;
    use pgl_core::steam::shortcut::{UserProblem, UserReport};
    use std::path::PathBuf;

    const EXE: &str = "/home/x/.local/share/playergency-launcher/bin/playergency-launcher";
    const SHOWN: &str = "~/.local/share/playergency-launcher/bin/playergency-launcher";

    #[test]
    fn a_home_folder_is_shown_as_a_tilde() {
        assert_eq!(shown_path(std::path::Path::new(EXE)), SHOWN);
        assert_eq!(shown_path(std::path::Path::new("/opt/pgl/x")), "/opt/pgl/x");
        assert_eq!(shown_path(std::path::Path::new("/home/x")), "/home/x");
    }

    fn account(id: &str, name: Option<&str>, problem: Option<UserProblem>) -> SteamAccount {
        SteamAccount {
            report: UserReport {
                user_dir: PathBuf::from("/home/x/.local/share/Steam/userdata").join(id),
                appid: None,
                created: false,
                problem,
            },
            name: name.map(str::to_string),
            duplicates: 0,
        }
    }

    fn applied(accounts: Vec<SteamAccount>, flatpak: bool, restarted: bool) -> SteamOutcome {
        SteamOutcome::Applied {
            accounts,
            flatpak,
            restarted,
            exe: PathBuf::from(EXE),
        }
    }

    fn page_of(outcome: SteamOutcome) -> Page {
        result(Lang::Pl, &outcome)
    }

    #[test]
    fn everything_added_is_a_success_with_the_accounts() {
        let p = page_of(applied(
            vec![account("1", Some("Blokowy Kuba"), None)],
            false,
            true,
        ));
        assert_eq!(p.kind, Some(Notice::Success));
        assert_eq!(p.headline, "Dodano launcher do Steam na 1\u{a0}koncie");
        assert_eq!(
            p.lines,
            [
                s(Lang::Pl, Str::SteamInLibrary),
                s(Lang::Pl, Str::SteamRestarted)
            ]
        );
        assert_eq!(p.accounts[0].name, "Blokowy Kuba");
        assert!(p.path.is_none() && p.after.is_empty());
    }

    #[test]
    fn a_partial_success_says_how_many_and_lists_the_problems_first() {
        let p = page_of(applied(
            vec![
                account("1", Some("Blokowy Kuba"), None),
                account(
                    "2",
                    Some("Ania_MC"),
                    Some(UserProblem::CorruptVdf("x".into())),
                ),
                account("3", None, Some(UserProblem::Io("/secret".into()))),
            ],
            false,
            false,
        ));
        assert_eq!(p.kind, Some(Notice::Warning));
        assert_eq!(p.headline, "Dodano na 1\u{a0}z\u{a0}3\u{a0}kont Steam");
        let names: Vec<&str> = p.accounts.iter().map(|a| a.name.as_str()).collect();
        // Beside the way to add it by hand, the first problem and a count of the rest.
        assert_eq!(names, ["Ania_MC"]);
        assert_eq!(p.more, Some(i18n::more_accounts(Lang::Pl, 2)));
        assert_eq!(p.accounts[0].status, s(Lang::Pl, Str::SteamAccountDamaged));
        assert!(!format!("{p:?}").contains("secret"));
        // A damaged file is fixed by hand: how, and the file to pick.
        assert_eq!(
            p.after,
            [
                s(Lang::Pl, Str::SteamNotWrittenNote),
                s(Lang::Pl, Str::SteamDamagedByHand)
            ]
        );
        assert_eq!(p.path.as_deref(), Some(SHOWN));
        // Nothing added at all: a failure.
        let none = page_of(applied(
            vec![account("3", None, Some(UserProblem::Io("x".into())))],
            false,
            false,
        ));
        assert_eq!(none.kind, Some(Notice::Error));
        assert_eq!(none.headline, s(Lang::Pl, Str::SteamNothingAdded));
        assert_eq!(none.path, None);
        assert_eq!(
            none.accounts[0].status,
            s(Lang::Pl, Str::SteamAccountNotWritten)
        );
        assert_eq!(none.after, [s(Lang::Pl, Str::SteamNotWrittenNote)]);
    }

    #[test]
    fn a_long_list_is_cut_and_counted() {
        let accounts = (1..=7)
            .map(|i| account(&i.to_string(), None, None))
            .collect();
        let p = page_of(applied(accounts, false, false));
        assert_eq!(p.accounts.len(), MAX_ACCOUNTS);
        assert_eq!(
            p.more,
            Some(i18n::more_accounts(Lang::Pl, 7 - MAX_ACCOUNTS))
        );
    }

    #[test]
    fn an_old_entry_beside_ours_is_named_for_removal_by_hand() {
        let mut dup = account("2", Some("Ania_MC"), None);
        dup.duplicates = 1;
        let p = page_of(applied(vec![account("1", None, None), dup], false, false));
        assert_eq!(p.kind, Some(Notice::Warning));
        assert_eq!(p.headline, "Dodano launcher do Steam na 2\u{a0}kontach");
        assert_eq!(p.after, [s(Lang::Pl, Str::SteamDuplicateNote)]);
        assert_eq!(p.accounts[0].name, "Ania_MC");
        assert_eq!(
            p.accounts[0].status,
            s(Lang::Pl, Str::SteamAccountDuplicate)
        );
    }

    #[test]
    fn flatpak_steam_is_not_supported_and_native_steam_is_the_way() {
        let alone = page_of(SteamOutcome::FlatpakOnly {
            exe: PathBuf::from(EXE),
        });
        assert_eq!(alone.headline, "Steam z\u{a0}Flatpaka nie jest obsługiwany");
        assert_eq!(alone.lines, [s(Lang::Pl, Str::SteamFlatpakText)]);
        assert!(
            alone.lines[0].contains("piaskownicy") && alone.lines[0].contains("pakietów systemu")
        );
        // No path to add by hand: the sandboxed Steam could not start it.
        assert_eq!(alone.path, None);
        assert!(alone.after.is_empty());
        assert!(!format!("{alone:?}").contains("flatpak override"));
        // Beside a native Steam that was done: a success (the tick on the heading), and the
        // catch on its own line with the warning's icon.
        let beside = page_of(applied(vec![account("1", None, None)], true, false));
        assert_eq!(beside.kind, Some(Notice::Success));
        assert_eq!(beside.caveat, Some(s(Lang::Pl, Str::SteamFlatpakNote)));
        assert!(beside.after.is_empty());
        assert_eq!(beside.path, None);
        // With an old shortcut to remove as well, it stays a warning.
        let mut dup = account("1", None, None);
        dup.duplicates = 1;
        assert_eq!(
            page_of(applied(vec![dup], true, false)).kind,
            Some(Notice::Warning)
        );
    }

    #[test]
    fn each_other_answer_has_its_own_page() {
        for (outcome, headline, text, kind) in [
            (
                SteamOutcome::DesktopOnly,
                Str::SteamDesktopTitle,
                Str::SteamDesktopText,
                Notice::Info,
            ),
            (
                SteamOutcome::NoSteam,
                Str::SteamNotFoundTitle,
                Str::SteamNotFoundText,
                Notice::Warning,
            ),
            (
                SteamOutcome::ShutdownTimedOut,
                Str::SteamTimeoutTitle,
                Str::SteamTimeoutText,
                Notice::Error,
            ),
            (
                SteamOutcome::AccountUnknown,
                Str::SteamAccountUnknownTitle,
                Str::SteamAccountUnknownText,
                Notice::Warning,
            ),
        ] {
            let p = page_of(outcome);
            assert_eq!(p.headline, s(Lang::Pl, headline));
            assert_eq!(p.lines, [s(Lang::Pl, text)]);
            assert_eq!(p.kind, Some(kind));
            assert!(p.accounts.is_empty() && p.path.is_none() && !p.cover);
        }
        // The way to the desktop is a list of steps, in Steam's own menu words, with no
        // arrow (a glyph the font has not got).
        let desktop = page_of(SteamOutcome::DesktopOnly);
        assert_eq!(desktop.steps.len(), 4);
        assert!(desktop.steps[1].contains("„Zasilanie”"));
        assert!(desktop.steps[2].contains("Przełącz na\u{a0}pulpit"));
        for lang in [Lang::Pl, Lang::En] {
            let p = result(lang, &SteamOutcome::DesktopOnly);
            for text in p.lines.iter().chain(&p.steps) {
                assert!(!text.contains('→'), "{text}");
            }
        }
        let none = page_of(applied(vec![], false, false));
        assert_eq!(none.headline, s(Lang::Pl, Str::SteamNoAccountTitle));
        assert_eq!(none.lines, [s(Lang::Pl, Str::SteamNoAccountText)]);
    }

    #[test]
    fn before_and_at_work() {
        let mut state = AppState::new(&AppSettings::default());
        state.update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
        let p = page(&state);
        assert_eq!(p.headline, s(Lang::Pl, Str::SteamAddTitle));
        assert_eq!(p.kind, None);
        assert!(p.cover);
        assert_eq!(add_label(&state), Str::AddToSteam);
        let added = AppState::new(&AppSettings {
            steam_setup_done: true,
            steam_added: true,
            ..AppSettings::default()
        });
        assert_eq!(page(&added).headline, s(Lang::Pl, Str::SteamAddedTitle));
        assert_eq!(add_label(&added), Str::AddAgain);
        // Answered without being added (only a Flatpak Steam): offered as new.
        let answered = AppState::new(&AppSettings {
            steam_setup_done: true,
            ..AppSettings::default()
        });
        assert_eq!(page(&answered).headline, s(Lang::Pl, Str::SteamAddTitle));
        state.steam = SteamView::Working { closing: true };
        let p = page(&state);
        assert_eq!(p.headline, s(Lang::Pl, Str::SteamClosing));
        assert!(p.working);
    }

    /// „Gotowe” only where something was done everywhere; wherever nothing was done, or not
    /// everywhere, the way out is „Wstecz”, as B says.
    #[test]
    fn the_way_out_says_done_only_when_something_was_done() {
        let mut state = AppState::new(&AppSettings::default());
        let mut label = |outcome: SteamOutcome| {
            state.steam = SteamView::Done(outcome);
            done_label(&state)
        };
        assert_eq!(
            label(applied(vec![account("1", None, None)], false, false)),
            Str::Done
        );
        assert_eq!(
            label(applied(vec![account("1", None, None)], true, false)),
            Str::Done
        );
        for nothing in [
            SteamOutcome::DesktopOnly,
            SteamOutcome::NoSteam,
            SteamOutcome::ShutdownTimedOut,
            SteamOutcome::AccountUnknown,
            SteamOutcome::FlatpakOnly {
                exe: PathBuf::from(EXE),
            },
            applied(vec![], false, false),
            applied(
                vec![
                    account("1", None, None),
                    account("2", None, Some(UserProblem::Io("x".into()))),
                ],
                false,
                false,
            ),
        ] {
            assert_eq!(label(nothing.clone()), Str::Back, "{nothing:?}");
        }
    }

    #[test]
    fn the_cover_can_be_read() {
        let cover = brand::steam_cover().expect("the portrait decodes");
        let size = cover.size(0);
        assert_eq!((size.width.0, size.height.0), (600, 900));
    }
}
