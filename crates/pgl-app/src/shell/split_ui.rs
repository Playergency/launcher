//! Podzielony ekran after „Dalej” (`crate::split_setup`, design addendum §6 steps 2–5): one card per slot in the
//! players' colours, each showing what its own pad does – „Naciśnij A”, the account list, the device code, ✓ and
//! player 1's world and „Graj” – and under them where the setup stands, „Wróć” and „Graj” for the mouse.

use gpui::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems, rgb,
};

use super::Shell;
use crate::focus::FocusId;
use crate::i18n::{Str, t};
use crate::split_setup::{Choices, Entry, PackLine, Phase, Setup, Who, WorldEntry};
use crate::state::LoginView;
use crate::theme::{self, TextStyleExt as _, space};
use crate::ui::{qr, widgets};

/// Debug selectors: the setup, card `i`, its focused line, the status line.
pub const SPLIT_SETUP: &str = "split-setup";
pub fn split_card(i: usize) -> String {
    format!("split-card-{i}")
}

/// The players' colours, as the pad mod's tag (1 red, 2 green, 3 blue, 4 yellow).
const PLAYER_COLOURS: [u32; 4] = [0xef4444, 0x22c55e, 0x3b82f6, 0xeab308];
/// How many lines of a list a card shows around its focus.
const CARD_LINES: usize = 5;

const BACK: FocusId = FocusId::new("split-back");
const PLAY: FocusId = FocusId::new("split-play");
const KB_JOIN: FocusId = FocusId::new("split-kb-join");
const ALLOW: FocusId = FocusId::new("split-allow");
const ALLOW_COPY: FocusId = FocusId::new("split-allow-copy");

#[cfg(test)]
thread_local! {
    /// A layout test draws the Flatpak's line (the command with „Kopiuj”) on any host.
    pub(super) static AS_FLATPAK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the launcher runs in its Flatpak (no way to ask for root there: the setup shows the command instead).
fn in_flatpak() -> bool {
    #[cfg(test)]
    if AS_FLATPAK.with(std::cell::Cell::get) {
        return true;
    }
    pgl_core::host::in_flatpak()
}

fn entry_id(i: usize) -> FocusId {
    FocusId::at("split-entry", u32::try_from(i).unwrap_or(u32::MAX))
}

/// A card line: text, note under it, face, whether it can be taken, whether it has a face.
type Line<'a> = (String, Option<String>, Option<&'a [u32]>, bool, bool);

fn caption(text: impl Into<SharedString>) -> Div {
    div()
        .text(theme::CAPTION)
        .text_color(rgb(theme::MUTED))
        .child(text.into())
}

impl Shell {
    /// The setup's body (the tab's page while `split_setup` is set).
    pub(super) fn split_setup_page(&self, setup: &Setup, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.state.lang;
        let worlds = self.state.split_worlds_of(setup);
        let packs = self.state.split_packs();
        let choices = Choices {
            accounts: &self.state.accounts,
            worlds: &worlds,
            packs: &packs,
            lang,
        };
        let startable = setup.ready() && setup.packs_ok(&choices);
        let cards: Vec<AnyElement> = (0..usize::from(setup.slots))
            .map(|i| self.split_card(setup, i, &choices, cx))
            .collect();
        let status = if setup.starting {
            t(lang, Str::SplitStarting)
        } else if startable {
            t(lang, Str::SplitHostStarts)
        } else if setup.cards.is_empty() {
            t(lang, Str::SplitLeaveHint)
        } else {
            t(lang, Str::SplitWaitAll)
        };
        let own_world = matches!(setup.world, WorldEntry::World { .. });
        // S6.8: players on different versions meet only on a server; a pack set the machine cannot hold.
        let apart = setup.versions_differ(&choices);
        let short = self.state.split_short_of_ram(setup);
        let outer = self.state.split_outer(setup);
        let play = widgets::button(PLAY, false, t(lang, Str::SplitPlay));
        let play = if startable && !setup.starting {
            self.wired(play, PLAY, cx)
        } else {
            play.text_color(rgb(theme::DIMMED))
        };
        let back = self.wired(widgets::button(BACK, false, t(lang, Str::Back)), BACK, cx);
        div()
            .debug_selector(|| SPLIT_SETUP.into())
            .size_full()
            .flex()
            .flex_col()
            .gap(space(3))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(space(3))
                    .children(cards),
            )
            .children((!setup.pads_offered(&choices)).then(|| {
                div()
                    .debug_selector(|| "split-no-pads".into())
                    .text(theme::LABEL)
                    .text_color(rgb(theme::INK))
                    .child(t(lang, Str::SplitNoPadVersion))
            }))
            .children(self.split_seats_line(setup, setup.pads_offered(&choices), cx))
            .children(own_world.then(|| caption(t(lang, Str::SplitOneWorld))))
            // Drawn smaller than the screen („Rozdzielczość gry” of player 1's game): said here, where the start is.
            .children((outer != self.state.outer_px).then(|| {
                caption(
                    t(lang, Str::SplitGameRes)
                        .replace("{}", &crate::i18n::game_size_value(lang, Some(outer))),
                )
                .debug_selector(|| "split-game-res".into())
            }))
            .children(apart.then(|| {
                caption(t(lang, Str::SplitVersionsDiffer))
                    .debug_selector(|| "split-versions".into())
            }))
            .children(short.then(|| {
                div()
                    .debug_selector(|| "split-ram".into())
                    .text(theme::CAPTION)
                    .text_color(rgb(theme::TEXT_DANGER))
                    .child(t(lang, Str::SplitShortOfRam))
            }))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(space(3))
                    .child(
                        div()
                            .debug_selector(|| "split-status".into())
                            .flex_1()
                            .min_w_0()
                            .text(theme::LABEL)
                            .text_color(rgb(theme::INK))
                            .child(status),
                    )
                    .child(back)
                    .child(play),
            )
            .into_any_element()
    }

    fn split_card(
        &self,
        setup: &Setup,
        i: usize,
        c: &Choices,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = self.state.lang;
        let colour = PLAYER_COLOURS[i.min(3)];
        let card = setup.cards.get(i);
        let title = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(space(2))
            .child(
                div()
                    .text(theme::LABEL)
                    .text_color(rgb(theme::INK))
                    .child(format!("{} {}", t(lang, Str::LibPlayer), i + 1)),
            )
            .children(card.map(|c| {
                caption(match c.who {
                    Who::Pad(_) => t(lang, Str::SplitPad),
                    Who::Keyboard | Who::Keys(_) => t(lang, Str::SplitKeyboard),
                })
            }));
        let body: Vec<AnyElement> = match card {
            None => self.split_empty(setup, i, c, cx),
            Some(card) => self.split_card_body(setup, i, card, c, cx),
        };
        let error = card.and_then(|c| c.error.clone());
        div()
            .debug_selector(move || split_card(i))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(space(2))
            .p(space(3))
            .rounded(theme::radius())
            .border(theme::thin())
            .border_color(rgb(if card.is_some() {
                colour
            } else {
                theme::CONTROL_LINE
            }))
            .bg(rgb(theme::RAISE))
            .child(div().h(rems(0.25)).rounded(theme::radius()).bg(rgb(colour)))
            .child(title)
            .children(body)
            .children(error.map(|e| {
                div()
                    .text(theme::CAPTION)
                    .text_color(rgb(theme::TEXT_DANGER))
                    .child(e)
            }))
            .into_any_element()
    }

    /// Several keyboards (splitall step 2): how each joins, or how to allow it – „Zezwól” on a desktop install, the
    /// one command with „Kopiuj” in the Flatpak (no way out of its sandbox); nothing with one keyboard, except on a
    /// game without pads where the rule is missing: there a second player needs a second keyboard and the rule
    /// .
    fn split_seats_line(
        &self,
        setup: &Setup,
        pads: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use pgl_core::split::seats::Access;
        let lang = self.state.lang;
        let row = || {
            div()
                .debug_selector(|| "split-seats".into())
                .flex()
                .items_center()
                .gap(space(2))
        };
        let flatpak = in_flatpak();
        let (missing, in_flatpak) = if setup.access == Access::OneLocked {
            (Str::SplitSecondKeyboard, Str::SplitSecondKeyboardFlatpak)
        } else {
            (Str::SplitSeatsMissing, Str::SplitSeatsFlatpak)
        };
        match setup.access {
            Access::OneKeyboard => None,
            Access::OneLocked if pads => None,
            Access::Ready => Some(
                row()
                    .child(caption(t(lang, Str::SplitSeatsReady)))
                    .into_any_element(),
            ),
            Access::Missing | Access::OneLocked if flatpak => {
                let copy = widgets::button(ALLOW_COPY, false, t(lang, Str::SplitSeatsCopy));
                Some(
                    div()
                        .debug_selector(|| "split-seats".into())
                        .flex()
                        .flex_col()
                        .gap(space(1))
                        .child(caption(t(lang, in_flatpak)))
                        .child(
                            // The command wraps in the room „Kopiuj” leaves; the button stays whole.
                            row()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text(theme::CAPTION)
                                        .text_color(rgb(theme::INK))
                                        .child(pgl_core::split::seats::copy_command()),
                                )
                                .child(self.wired(copy, ALLOW_COPY, cx).flex_none()),
                        )
                        .into_any_element(),
                )
            }
            Access::Missing | Access::OneLocked => {
                let allow = widgets::button(ALLOW, false, t(lang, Str::SplitSeatsAllow));
                let allow = if setup.allowing {
                    allow.text_color(rgb(theme::DIMMED))
                } else {
                    self.wired(allow, ALLOW, cx)
                };
                let text = if setup.allow_failed {
                    t(lang, Str::SplitSeatsFailed)
                } else {
                    t(lang, missing)
                };
                Some(
                    // The sentence takes the room the button leaves and wraps in it (`min_w_0`: without it the
                    // sentence keeps its one-line width and pushes the button over the page's edge).
                    row()
                        .child(div().flex_1().min_w_0().child(caption(text)))
                        .child(allow.flex_none())
                        .into_any_element(),
                )
            }
        }
    }

    /// A free slot: „Naciśnij A”, and in the first free one the keyboard's way in.
    fn split_empty(
        &self,
        setup: &Setup,
        i: usize,
        c: &Choices,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let lang = self.state.lang;
        if i != setup.cards.len() {
            return vec![caption("…").into_any_element()];
        }
        if !setup.pads_offered(c) {
            // A version without our pad mod: keyboards and mice only.
            let mut out = vec![
                div()
                    .debug_selector(|| "split-press-enter".into())
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text(theme::LABEL)
                    .text_color(rgb(theme::INK))
                    .text_center()
                    .child(t(lang, Str::SplitPressEnterKeys))
                    .into_any_element(),
            ];
            if !setup.seats() && setup.keyboard_offered && setup.card_of(&Who::Keyboard).is_none() {
                let b = widgets::button(KB_JOIN, false, t(lang, Str::SplitJoinKeyboard));
                out.push(self.wired(b, KB_JOIN, cx).into_any_element());
            }
            return out;
        }
        let style = crate::input::GlyphStyle::Pad;
        let mut out = vec![
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(space(2))
                .child(crate::ui::chrome::glyph(
                    crate::input::NavInput::Accept,
                    style,
                ))
                .child(
                    div()
                        .text(theme::LABEL)
                        .text_color(rgb(theme::INK))
                        .text_center()
                        .child(t(lang, Str::SplitPressA)),
                )
                .into_any_element(),
        ];
        if setup.seats() {
            // Every keyboard joins by its own Enter (the launcher cannot tell which one a click came from).
            out.push(caption(t(lang, Str::SplitPressEnter)).into_any_element());
        } else if setup.keyboard_offered && setup.card_of(&Who::Keyboard).is_none() {
            out.push(caption(t(lang, Str::SplitPressEnter)).into_any_element());
            let b = widgets::button(KB_JOIN, false, t(lang, Str::SplitJoinKeyboard));
            out.push(self.wired(b, KB_JOIN, cx).into_any_element());
        } else if !setup.keyboard_offered
            && self.state.glyph_style() == crate::input::GlyphStyle::Keys
        {
            // The keyboard or the mouse used last, and no keyboard of its own on this machine (only a pad's
            // receiver, whose keys cannot be told from the pad's): say why only a pad joins (audit item 15).
            out.push(caption(t(lang, Str::SplitNoKeyboard)).into_any_element());
        }
        out
    }

    fn split_card_body(
        &self,
        setup: &Setup,
        i: usize,
        card: &crate::split_setup::Card,
        c: &Choices,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let lang = self.state.lang;
        let keyboard = card.who == Who::Keyboard;
        if matches!(card.who, Who::Keys(_)) && card.mouse.is_none() {
            // A keyboard of its own: its player's mouse is the next one clicked.
            return vec![
                div()
                    .debug_selector(|| "split-click-mouse".into())
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text(theme::LABEL)
                    .text_color(rgb(theme::INK))
                    .child(t(lang, Str::SplitClickMouse))
                    .into_any_element(),
            ];
        }
        match &card.phase {
            Phase::Account { focus } => {
                let entries = Setup::entries(c);
                let lines: Vec<Line<'_>> = (entries.iter())
                    .map(|e| match *e {
                        Entry::Account(a) => {
                            let acc = &c.accounts[a];
                            let note = match setup.taken_by(&acc.uuid, i) {
                                Some(n) => Some(t(lang, Str::SplitPlaysAs).replacen(
                                    "{}",
                                    &(n + 1).to_string(),
                                    1,
                                )),
                                None if acc.needs_sign_in => {
                                    Some(t(lang, Str::SplitExpired).into())
                                }
                                None => None,
                            };
                            let face = self.state.faces.get(&acc.uuid).map(Vec::as_slice);
                            (acc.name.clone(), note, face, setup.can_take(i, *e, c), true)
                        }
                        Entry::Add => (
                            t(lang, Str::SplitAddAccount).into(),
                            None,
                            None,
                            setup.can_take(i, *e, c),
                            false,
                        ),
                        Entry::Guest => (
                            t(lang, Str::SplitGuest).into(),
                            None,
                            None,
                            setup.can_take(i, *e, c),
                            false,
                        ),
                    })
                    .collect();
                self.split_list(lines, *focus, keyboard, cx)
            }
            Phase::Login => {
                let mut out = vec![caption(t(lang, Str::SplitOwnPhone)).into_any_element()];
                match &self.state.login {
                    LoginView::Code {
                        uri,
                        user_code,
                        qr: m,
                        ..
                    } => {
                        let module =
                            qr::module_px(self.viewport, self.scale(), m.width).min(px(4.0));
                        out.push(
                            div()
                                .flex()
                                .justify_center()
                                .child(qr::qr_element(m, module))
                                .into_any_element(),
                        );
                        out.push(
                            div()
                                .text(theme::CAPTION)
                                .text_color(rgb(theme::INK))
                                .child(uri.clone())
                                .into_any_element(),
                        );
                        out.push(
                            div()
                                .debug_selector(|| "split-code".into())
                                .text(theme::LABEL)
                                .text_color(rgb(theme::INK))
                                .child(user_code.clone())
                                .into_any_element(),
                        );
                    }
                    _ => out.push(caption(t(lang, Str::SplitAskingCode)).into_any_element()),
                }
                out
            }
            Phase::Ready { focus } => {
                let mut out = vec![
                    self.split_account_row(setup, card, c)
                        .child(
                            div()
                                .text(theme::LABEL)
                                .text_color(rgb(theme::TEXT_OK))
                                .child(format!("✓ {}", t(lang, Str::SplitReady))),
                        )
                        .into_any_element(),
                ];
                let pack = format!(
                    "{}: {}",
                    t(lang, Str::SplitPack),
                    self.pack_name(setup, i, c)
                );
                if card.preparing && setup.starting {
                    let installing = (self.state.split_installing.is_some())
                        .then(|| self.state.library.mods_busy.clone())
                        .flatten();
                    let line = match &self.state.java {
                        // A ready pack installed before the start.
                        _ if installing.is_some() => {
                            let p = installing.unwrap_or_default();
                            format!(
                                "{}: {}/{}",
                                t(lang, Str::SplitPackInstalling),
                                p.done,
                                p.total
                            )
                        }
                        Some(crate::backend::JavaTile::Installing(p)) => {
                            crate::i18n::progress_line(lang, p)
                        }
                        _ => t(lang, Str::SplitPreparing).to_string(),
                    };
                    out.push(
                        caption(line)
                            .debug_selector(|| "split-preparing".into())
                            .into_any_element(),
                    );
                }
                let refused = setup.pack_refused(i, c);
                let mut lines: Vec<Line<'_>> = vec![(pack, None, None, !refused, false)];
                if i == 0 {
                    let mut world = format!(
                        "{}: {}",
                        t(lang, Str::SplitWorld),
                        world_name(lang, &setup.world)
                    );
                    // „Otwórz na LAN” (alpha7): left/right on this line, pre-1.3 games only.
                    if crate::split_setup::lan_offered(c, &setup.host_pack)
                        && !matches!(setup.world, WorldEntry::Server { .. })
                    {
                        let l = if setup.lan {
                            Str::SplitLanOpen
                        } else {
                            Str::SplitLanClosed
                        };
                        world = format!("{world} · {}", t(lang, l));
                    }
                    let play = t(lang, Str::SplitPlay).to_string();
                    let ready = setup.ready() && setup.packs_ok(c);
                    lines.push((world, None, None, true, false));
                    lines.push((play, None, None, ready, false));
                }
                let lan_open = i == 0 && setup.lan;
                out.extend(self.split_list(lines, *focus, keyboard, cx));
                // Windows asks its firewall question once when a game listens beyond this PC (Windows' own question, said beforehand); a split's own LAN is loopback only.
                if lan_open && cfg!(windows) {
                    out.push(
                        caption(t(lang, Str::LanWindowsFirewall))
                            .debug_selector(|| "lan-windows-firewall".into())
                            .into_any_element(),
                    );
                }
                if refused {
                    out.push(
                        div()
                            .text(theme::CAPTION)
                            .text_color(rgb(theme::TEXT_DANGER))
                            .child(t(lang, Str::SplitPackNoPad))
                            .into_any_element(),
                    );
                }
                out
            }
            Phase::Pack { focus } => {
                let lines = (Setup::pack_lines(i, c).into_iter())
                    .map(|l| {
                        let ok = setup.can_pick(i, l, c);
                        match l {
                            PackLine::Follow => {
                                let host = (c.packs.iter())
                                    .find(|p| p.id == setup.host_pack)
                                    .map_or(setup.host_pack.clone(), |p| p.name.clone());
                                let note = if ok {
                                    host
                                } else {
                                    format!("{host} · {}", t(lang, Str::SplitNoPad))
                                };
                                (
                                    t(lang, Str::SplitSameAsP1).to_string(),
                                    Some(note),
                                    None,
                                    ok,
                                    false,
                                )
                            }
                            PackLine::Pack(p) => {
                                let p = &c.packs[p];
                                let note = if p.install {
                                    format!(
                                        "{} · {}",
                                        p.minecraft,
                                        t(lang, Str::SplitPackToInstall)
                                    )
                                } else if p.pad {
                                    p.minecraft.clone()
                                } else {
                                    format!("{} · {}", p.minecraft, t(lang, Str::SplitNoPad))
                                };
                                (p.name.clone(), Some(note), None, ok, false)
                            }
                        }
                    })
                    .collect();
                // The card's account stays in view while its pack list is open; one line fewer.
                let mut out = vec![
                    self.split_account_row(setup, card, c).into_any_element(),
                    caption(t(lang, Str::SplitPack)).into_any_element(),
                ];
                out.extend(self.split_list_of(lines, *focus, keyboard, CARD_LINES - 1, cx));
                out
            }
            Phase::World { focus } => {
                let lines = (c.worlds.iter())
                    .map(|w| {
                        let note = match w {
                            WorldEntry::Server { address, .. } => Some(address.clone()),
                            _ => None,
                        };
                        (world_name(lang, w), note, None, true, false)
                    })
                    .collect();
                let mut out = vec![caption(t(lang, Str::SplitWorld)).into_any_element()];
                out.extend(self.split_list(lines, *focus, keyboard, cx));
                out
            }
        }
    }

    /// A card's list: up to [`CARD_LINES`] lines around the focus; a line that cannot be taken is greyed. The
    /// keyboard player's own lines take clicks.
    fn split_list(
        &self,
        lines: Vec<Line<'_>>,
        focus: usize,
        clickable: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.split_list_of(lines, focus, clickable, CARD_LINES, cx)
    }

    /// The card's account: its skin face and name (the ready card; the pack list keeps it in view).
    fn split_account_row(
        &self,
        setup: &Setup,
        card: &crate::split_setup::Card,
        c: &Choices,
    ) -> gpui::Div {
        let name = (card.pick.as_deref())
            .and_then(|u| setup.name_of(u, c))
            .map(str::to_string)
            .unwrap_or_default();
        // A guest says so: nothing of it stays on this device.
        let name = match card.pick.as_deref() {
            Some(u) if setup.is_guest(u) => {
                format!("{name} · {}", t(self.state.lang, Str::SplitGuestNote))
            }
            _ => name,
        };
        let face = (card.pick.as_ref())
            .and_then(|u| self.state.faces.get(u))
            .map(Vec::as_slice);
        div()
            .flex()
            .items_center()
            .gap(space(2))
            .child(crate::ui::screens::account::face(face, 1.5))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text(theme::LABEL)
                    .text_color(rgb(theme::INK))
                    .child(name),
            )
    }

    /// [`Self::split_list`] with at most `shown` lines.
    fn split_list_of(
        &self,
        lines: Vec<Line<'_>>,
        focus: usize,
        clickable: bool,
        shown: usize,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let n = lines.len();
        let start = focus.saturating_sub(shown / 2).min(n.saturating_sub(shown));
        let pad_focus = self.state.glyph_style() == crate::input::GlyphStyle::Pad || !clickable;
        (lines.into_iter().enumerate())
            .skip(start)
            .take(shown)
            .map(|(j, (text, note, face, ok, has_face))| {
                let focused = j == focus;
                let id = entry_id(j);
                let el = div()
                    .id(gpui::ElementId::NamedInteger(
                        id.name.into(),
                        u64::from(id.index),
                    ))
                    .flex()
                    .items_center()
                    .gap(space(2))
                    .px(space(2))
                    .py(space(1))
                    .rounded(theme::radius())
                    .border(theme::focus_border())
                    .border_color(rgb(if focused && (pad_focus || clickable) {
                        theme::INK
                    } else {
                        theme::RAISE
                    }))
                    .bg(rgb(if focused { theme::FOCUS } else { theme::RAISE }))
                    .children(has_face.then(|| crate::ui::screens::account::face(face, 1.25)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text(theme::LABEL)
                                    .text_color(rgb(if ok { theme::INK } else { theme::DIMMED }))
                                    .child(text),
                            )
                            .children(note.map(|n| caption(n).truncate())),
                    );
                let el = if focused {
                    el.debug_selector(|| "split-focus".into())
                } else {
                    el
                };
                if clickable {
                    el.on_click(cx.listener(move |shell, _, window, cx| {
                        shell.dispatch(crate::state::Msg::Pointer { id, click: true }, window, cx);
                    }))
                    .into_any_element()
                } else {
                    el.into_any_element()
                }
            })
            .collect()
    }
}

impl Shell {
    /// The name of card `i`'s game: „Jak gracz 1” cards say so with player 1's game beside it.
    fn pack_name(&self, setup: &Setup, i: usize, c: &Choices) -> String {
        let lang = self.state.lang;
        let id = setup.pack_of(i);
        let name = (c.packs.iter())
            .find(|p| p.id == id)
            .map_or(id.to_string(), |p| p.name.clone());
        let follows = i > 0 && setup.cards.get(i).is_some_and(|card| card.pack.is_none());
        if follows {
            format!("{} ({name})", t(lang, Str::SplitSameAsP1))
        } else {
            name
        }
    }
}

fn world_name(lang: crate::i18n::Lang, w: &WorldEntry) -> String {
    match w {
        WorldEntry::Menu => t(lang, Str::SplitMenu).into(),
        WorldEntry::NewWorld => t(lang, Str::SplitNewWorld).into(),
        WorldEntry::World { name, .. } => name.clone(),
        WorldEntry::Server { name, .. } => name.clone(),
    }
}
