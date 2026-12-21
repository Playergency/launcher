//! The building blocks of every screen: the focusable ones (a button and the three setting
//! rows: stepper, toggle, choice; `control` for a screen's own large item) and the passive ones
//! (the progress bar and its line, a notice).
//!
//! A focusable widget takes its [`FocusId`] and whether it is the focused item. Focus is
//! unmistakable: the border turns `BRAND_HI` and the fill changes; at rest the same border is a
//! quiet outline, so nothing moves when the focus does and nothing melts into the page on a TV.
//! The caller attaches the mouse handlers.
//!
//! A setting that cannot be changed here ([`RowText::unavailable`]) is dimmed and says so in
//! words, but stays focusable, so its explanation can still be read; the screen ignores its
//! activation ([`RowText::is_available`]).

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Div, ElementId, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, StyledText, Svg, Window, div, relative, rems,
    rgb, svg, transparent_black,
};

use crate::focus::FocusId;
use crate::theme::{self, TextStyleExt as _, Tone, space};

// Icons are 24-unit line drawings with a 3-unit round stroke, painted in one colour. Drawn, not
// typed: the font's ‹ › are too slight to read from a sofa.
pub(crate) const CHEVRON_LEFT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M15 4.5 7.5 12l7.5 7.5" fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const CHEVRON_DOWN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4.5 9 12 16.5 19.5 9" fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const CHEVRON_UP: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4.5 15 12 7.5 19.5 15" fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
pub(crate) const CHEVRON_RIGHT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M9 4.5 16.5 12 9 19.5" fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const ICON_INFO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"/><path d="M12 11.5v5M12 7.5h.01"/></g></svg>"##;
const ICON_WARNING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3 1.75 21h20.5L12 3z"/><path d="M12 10v4.5M12 17.5h.01" stroke-width="2.5"/></g></svg>"##;
const ICON_ERROR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"/><path d="M12 7v6M12 16.5h.01"/></g></svg>"##;

const ICON_CHECK: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"/><path d="m7.5 12.5 3 3 6-6.5"/></g></svg>"##;

const ICON_PLAY: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M8 5.5v13L18.5 12 8 5.5z" fill="#000" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const ICON_DOWNLOAD: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 3.5v11.5M6.5 10.5 12 16l5.5-5.5M4.5 20.5h15" fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const ICON_DOTS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5 12h.01M12 12h.01M19 12h.01" fill="none" stroke="#000" stroke-width="4.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const ICON_PERSON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="8" r="4.5"/><path d="M3.5 21c.5-4 4-6 8.5-6s8 2 8.5 6"/></g></svg>"##;
// An arrow turning back: put the default back (drawn by `option` itself).
const ICON_RESTORE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3L4.5 8.9M4.5 4.4v4.5H9" fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;

/// The icons of the one set, beyond those the widgets draw themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Download,
    Person,
    Info,
    Warning,
    Error,
    /// A tick in a circle: done.
    Check,
    /// Three dots: something is being waited for.
    Dots,
    /// More rows below, or above.
    ChevronDown,
    ChevronUp,
}

/// An icon of the set in one colour, `size` square.
pub fn icon_of(kind: Icon, colour: u32, size: gpui::Rems) -> Svg {
    let data = match kind {
        Icon::Play => ICON_PLAY,
        Icon::Download => ICON_DOWNLOAD,
        Icon::Person => ICON_PERSON,
        Icon::Info => ICON_INFO,
        Icon::Warning => ICON_WARNING,
        Icon::Error => ICON_ERROR,
        Icon::Check => ICON_CHECK,
        Icon::Dots => ICON_DOTS,
        Icon::ChevronDown => CHEVRON_DOWN,
        Icon::ChevronUp => CHEVRON_UP,
    };
    icon(data, colour).size(size)
}

/// The debug selector of a widget (`java-0`): GPUI records its bounds under it in tests.
pub fn selector(id: FocusId) -> String {
    format!("{}-{}", id.name, id.index)
}

pub fn icon(data: &'static str, colour: u32) -> Svg {
    svg()
        .data(data.as_bytes())
        .flex_none()
        .size(space(6))
        .text_color(rgb(colour))
}

/// What every focusable widget shares: the id, the accessible name, the border (the focus
/// colour, or a quiet outline at rest) and the two fills. For a screen's own large item (the
/// Home tile); everything else uses the widgets below.
pub fn control(id: FocusId, focused: bool, name: SharedString) -> Stateful<Div> {
    #[cfg(test)]
    BUILT.with(|built| built.borrow_mut().push(id));
    div()
        .id(ElementId::NamedInteger(id.name.into(), u64::from(id.index)))
        .debug_selector(move || selector(id))
        .role(Role::Button)
        .aria_label(name)
        .rounded(theme::radius())
        .border(theme::focus_border())
        .border_color(rgb(if focused {
            theme::BRAND_HI
        } else {
            theme::CONTROL_LINE
        }))
        .bg(rgb(if focused { theme::FOCUS } else { theme::RAISE }))
        .cursor_pointer()
        .children(focused.then(|| focus_ring(theme::BRAND_HI)))
}

#[cfg(test)]
thread_local! {
    /// Every control built since the last [`take_built`]: a layout test asks where each one was drawn.
    static BUILT: std::cell::RefCell<Vec<FocusId>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The controls built since the last call (those of the frames drawn in between), each once.
#[cfg(test)]
pub fn take_built() -> Vec<FocusId> {
    let mut ids = BUILT.with(|built| std::mem::take(&mut *built.borrow_mut()));
    ids.sort_by_key(|id| (id.name, id.index));
    ids.dedup();
    ids
}

/// The debug selector of [`focus_ring`].
pub const FOCUS_RING: &str = "focus-ring";

/// The inner part of a focused item's ring, in `colour` (the coral, or the neutral grey of a
/// focused item that takes no A): a stroke of `theme::focus_ring_inner` just inside the
/// reserved border, which wears the same colour. So the ring is half as thick again as the
/// outline of a control at rest, and nothing moves when the focus comes or goes. An
/// absolute child is placed inside its parent's border; it takes no clicks.
pub fn focus_ring(colour: u32) -> Div {
    div()
        .debug_selector(|| FOCUS_RING.into())
        .absolute()
        .inset_0()
        .rounded(rems(theme::radius().0 - theme::focus_border().0))
        .border(theme::focus_ring_inner())
        .border_color(rgb(colour))
}

/// The narrowest an item with a [`progress_line`] may be laid out, in rem (the width of Home's tile): at
/// this width the longest label with four-digit counts, their unit and its step fit whole in both languages.
pub const TILE_PROGRESS_MIN_REM: f32 = 38.0;

/// What a working item is doing and, as its own part at the right, which step that is.
/// Neither part wraps; the label is cut with an ellipsis when the item is narrower than
/// [`TILE_PROGRESS_MIN_REM`]. The parts' debug selectors are the item's plus `-label` and
/// `-step`. Without a step (a Java update on its own) the label has the whole line.
pub fn progress_line(id: FocusId, label: SharedString, step: Option<SharedString>) -> Div {
    div()
        .flex()
        .justify_between()
        .gap(space(4))
        .text(theme::BODY)
        .text_color(rgb(theme::MUTED))
        .child(
            div()
                .debug_selector(move || format!("{}-label", selector(id)))
                .flex_1()
                .min_w_0()
                .truncate()
                .child(label),
        )
        .children(step.map(|step| {
            div()
                .debug_selector(move || format!("{}-step", selector(id)))
                .flex_none()
                .whitespace_nowrap()
                .child(step)
        }))
}

/// A button with one label.
pub fn button(id: FocusId, focused: bool, label: impl Into<SharedString>) -> Stateful<Div> {
    let label = label.into();
    control(id, focused, label.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .min_w(space(40))
        .px(space(6))
        .py(space(2))
        .text(theme::LABEL)
        .child(label)
}

/// The button that leaves the launcher („Wyjdź”): quieter than the actions beside it (review item 20), a plain
/// outline and muted letters, until it has the focus; focused it is drawn as any button.
pub fn button_quiet(id: FocusId, focused: bool, label: impl Into<SharedString>) -> Stateful<Div> {
    let el = button(id, focused, label);
    if focused {
        el
    } else {
        el.border_color(rgb(theme::LINE))
            .bg(gpui::transparent_black())
            .text_color(rgb(theme::MUTED))
    }
}

/// A button that does nothing now (Home's buttons while the game has the pad): its label
/// dimmed, its outline the quiet separator, no hand. Should the focus rest on it, it wears
/// the neutral ring of a focused item that takes no A, never the focus colour.
pub fn button_inert(id: FocusId, focused: bool, label: impl Into<SharedString>) -> Stateful<Div> {
    button(id, false, label)
        .border_color(rgb(if focused {
            theme::FOCUS_INERT
        } else {
            theme::LINE
        }))
        .text_color(rgb(theme::DIMMED))
        .cursor_default()
        .children(focused.then(|| focus_ring(theme::FOCUS_INERT)))
}

/// The name and the one-line explanation of a setting row, and whether it can be changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowText {
    pub label: SharedString,
    pub help: Option<SharedString>,
    /// The word shown in place of the value when the setting cannot be changed here.
    pub unavailable: Option<SharedString>,
    /// Waits for a sign-in (`AppState::locked`): drawn as dimmed as an unavailable row, but
    /// still pressed (A signs in), so no word replaces its value.
    pub locked: bool,
    /// The support icons drawn after the value (a version: pad, split screen, LAN).
    pub marks: Option<Marks>,
    /// The parts of `help` in a colour of their own (a loader, a count, a status), byte ranges of it.
    pub help_tones: Vec<(std::ops::Range<usize>, Tone)>,
    /// A row in a window narrower than the grid: an arrows' value keeps less room for itself, so the name is whole.
    pub compact: bool,
}

/// A text in parts, each with its [`Tone`]: a row's explanation („Fabric · 15 modów · wczoraj”, the loader and the count
/// each in its colour) or its value („Już tu jest · Starsza wersja”). Built part by part, so the ranges are the
/// parts' own, never found again in the joined text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rich {
    pub text: String,
    pub tones: Vec<(std::ops::Range<usize>, Tone)>,
}

impl Rich {
    pub fn new() -> Self {
        Self::default()
    }

    /// One part, appended.
    pub fn push(mut self, part: impl AsRef<str>, tone: Tone) -> Self {
        let part = part.as_ref();
        let at = self.text.len();
        self.text.push_str(part);
        if tone != Tone::Plain && !part.is_empty() {
            self.tones.push((at..self.text.len(), tone));
        }
        self
    }

    /// One part after a „ · ” (none before the first).
    pub fn then(self, part: impl AsRef<str>, tone: Tone) -> Self {
        if self.text.is_empty() {
            self.push(part, tone)
        } else {
            self.push(" · ", Tone::Plain).push(part, tone)
        }
    }

    /// The tone of the part at byte `at`, plain between parts.
    pub fn tone_at(&self, at: usize) -> Tone {
        (self.tones.iter())
            .find(|(r, _)| r.contains(&at))
            .map_or(Tone::Plain, |(_, t)| *t)
    }
}

impl<T: Into<String>> From<T> for Rich {
    fn from(text: T) -> Self {
        Self {
            text: text.into(),
            tones: Vec::new(),
        }
    }
}

/// `text` in `plain`, its toned parts each in its colour; with `coloured` false (a dimmed row) all in `plain`.
pub fn rich_text(text: Rich, plain: u32, coloured: bool) -> Div {
    let el = div().text_color(rgb(plain));
    if !coloured || text.tones.is_empty() {
        return el.child(text.text);
    }
    let highlights = (text.tones.into_iter()).map(|(r, tone)| {
        let style = gpui::HighlightStyle {
            color: Some(rgb(tone.colour(plain)).into()),
            ..Default::default()
        };
        (r, style)
    });
    el.child(StyledText::new(text.text).with_highlights(highlights))
}

/// The support icons a row shows after its value: only those it has, never a
/// grey one for what it lacks. Each has its own place, so in a list the pads, the split screens
/// and the LANs stand in columns and a missing one is a gap. Each one's name (the Library's switch of the same feature, in the
/// UI's language) is its tooltip and joins the row's accessible name, so a pad user and a screen
/// reader get what the mouse's hover gets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Marks {
    /// Pad, split screen, LAN: whether the row has each, and its name.
    pub shown: [(bool, SharedString); 3],
}

impl Marks {
    /// The marks of a version that has `pad`, `split` and `lan`, named `names` (in that order).
    pub fn new(pad: bool, split: bool, lan: bool, names: [SharedString; 3]) -> Self {
        let [p, s, l] = names;
        Self {
            shown: [(pad, p), (split, s), (lan, l)],
        }
    }

    /// The names of the marks shown, in order.
    pub fn names(&self) -> Vec<SharedString> {
        (self.shown.iter())
            .filter(|(on, _)| *on)
            .map(|(_, name)| name.clone())
            .collect()
    }
}

/// The debug selector of a row's support icon: the row's, then `-mark-` and `pad`, `split` or `lan`.
pub const MARK_KINDS: [&str; 3] = ["pad", "split", "lan"];

/// One support icon, `size` square, in `colour`, with its name as the tooltip.
fn mark(row: FocusId, kind: usize, name: SharedString, colour: u32) -> Stateful<Div> {
    let size = rems(theme::LABEL.size);
    let svg = match kind {
        0 => super::brand::pad_support_icon(size, colour),
        1 => super::brand::split_icon(size, colour),
        _ => super::brand::lan_icon(size, colour),
    };
    let tag = MARK_KINDS[kind.min(2)];
    div()
        .id(ElementId::Name(format!("mark-{tag}").into()))
        .debug_selector(move || format!("{}-mark-{tag}", selector(row)))
        .flex_none()
        .flex()
        .items_center()
        .child(svg)
        .tooltip(move |_, cx| cx.new(|_| Tip(name.clone())).into())
}

/// A short text shown while the pointer rests on something (a support icon's name).
struct Tip(SharedString);

impl gpui::Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        div()
            .px(space(2))
            .py(space(1))
            .rounded(theme::radius())
            .border(theme::thin())
            .border_color(rgb(theme::CONTROL_LINE))
            .bg(rgb(theme::RAISE))
            .text(theme::CAPTION)
            .text_color(rgb(theme::INK))
            .child(self.0.clone())
    }
}

impl RowText {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            help: None,
            unavailable: None,
            locked: false,
            marks: None,
            help_tones: Vec::new(),
            compact: false,
        }
    }

    /// Draws the row for a window narrower than the grid (see [`RowText::compact`]).
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// Adds the support icons drawn after the value (see [`Marks`]).
    pub fn marks(mut self, marks: Marks) -> Self {
        self.marks = Some(marks);
        self
    }

    /// Marks the row as waiting for a sign-in (see [`RowText::locked`]).
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    /// Whether the row is drawn dimmed: unavailable, or waiting for a sign-in.
    pub fn dimmed(&self) -> bool {
        self.unavailable.is_some() || self.locked
    }

    /// Adds the plain explanation shown under the label.
    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = Some(help.into());
        self.help_tones.clear();
        self
    }

    /// Adds the explanation in parts, each in its tone (a dimmed row draws it all in its dimmed colour).
    pub fn help_rich(mut self, help: Rich) -> Self {
        self.help = Some(help.text.into());
        self.help_tones = help.tones;
        self
    }

    /// Marks the setting as one that cannot be changed here; `word` (`Str::Unavailable`) is
    /// shown where its value would be. Say why in `help`.
    pub fn unavailable(mut self, word: impl Into<SharedString>) -> Self {
        self.unavailable = Some(word.into());
        self
    }

    /// False for a row the screen must not act on.
    pub fn is_available(&self) -> bool {
        self.unavailable.is_none()
    }
}

/// The colours of a row's name and of its explanation: `INK` over `MUTED`, and for a row
/// that cannot be changed here each one step under that (`MUTED` over `DIMMED`), so both are
/// plainly dimmed, both still read, and the name is never the fainter of the two.
pub const fn row_colours(available: bool) -> (u32, u32) {
    if available {
        (theme::INK, theme::MUTED)
    } else {
        (theme::MUTED, theme::DIMMED)
    }
}

/// A setting row: the label and its explanation on the left, `value` on the right. `spoken` is
/// the value as words, for the accessible name.
fn row(
    id: FocusId,
    focused: bool,
    text: RowText,
    spoken: SharedString,
    value: Div,
) -> Stateful<Div> {
    row_with(id, focused, text, spoken, value, None)
}

/// An [`item`] with a picture before its text (a search hit's icon).
pub fn item_with_lead(
    id: FocusId,
    focused: bool,
    text: RowText,
    state: Option<SharedString>,
    lead: gpui::AnyElement,
) -> Stateful<Div> {
    let state = state.map(|s| Rich::from(s.to_string()));
    item_rich_with_lead(id, focused, text, state, lead)
}

/// An [`item_with_lead`] whose value is in parts, each in its tone ([`item_rich`]).
pub fn item_rich_with_lead(
    id: FocusId,
    focused: bool,
    text: RowText,
    state: Option<Rich>,
    lead: gpui::AnyElement,
) -> Stateful<Div> {
    let spoken: SharedString = state
        .as_ref()
        .map(|s| s.text.clone())
        .unwrap_or_default()
        .into();
    let live = !text.dimmed();
    let column = div().children(state.map(|s| value_rich(s, live)));
    row_with(id, focused, text, spoken, column, Some(lead))
}

fn row_with(
    id: FocusId,
    focused: bool,
    text: RowText,
    spoken: SharedString,
    value: Div,
    lead: Option<gpui::AnyElement>,
) -> Stateful<Div> {
    let available = text.is_available();
    let (name_colour, help_colour) = row_colours(!text.dimmed());
    let marked = text.marks.as_ref().map(Marks::names).unwrap_or_default();
    let label: SharedString = if marked.is_empty() {
        text.label.clone()
    } else {
        format!("{} ({})", text.label, marked.join(", ")).into()
    };
    let name: SharedString = if spoken.is_empty() {
        label
    } else {
        format!("{label}: {spoken}").into()
    };
    let control = control(id, focused, name);
    // A row the screen will not act on does not invite a click.
    let control = if available {
        control
    } else {
        control.cursor_default()
    };
    control
        .flex()
        .items_center()
        .justify_between()
        .gap(space(6))
        .px(space(5))
        .py(space(3))
        .children(lead)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    // The name is as wide as its text (its debug selector is the row's plus
                    // `-label`), so a layout test can tell which language it is in.
                    // Cut with an ellipsis rather than run under the value in a narrow window; a compact row's
                    // name goes on to a second line instead.
                    div().flex().min_w_0().child({
                        let name = div()
                            .debug_selector(move || format!("{}-label", selector(id)))
                            .min_w_0();
                        let name = if text.compact { name } else { name.truncate() };
                        name.text(theme::LABEL)
                            .text_color(rgb(name_colour))
                            .child(text.label)
                    }),
                )
                // The explanation says why the row is unavailable: dimmed with the row, and
                // still at a contrast that reads.
                .children(text.help.map(|help| {
                    let rich = Rich {
                        text: help.to_string(),
                        tones: text.help_tones,
                    };
                    rich_text(rich, help_colour, available && !text.locked).text(theme::CAPTION)
                })),
        )
        // Two rem tall whatever is in it, so every row without help is exactly 4 rem.
        .child(
            value
                .flex_none()
                .h(space(8))
                .flex()
                .items_center()
                .gap(space(3)),
        )
        // The support icons after the value, each in its own place (a gap where it is missing).
        .children(text.marks.map(|m| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(space(2))
                .children(m.shown.into_iter().enumerate().map(|(kind, (on, name))| {
                    let slot = div().flex_none().size(rems(theme::LABEL.size));
                    if on {
                        mark(id, kind, name, name_colour).into_any_element()
                    } else {
                        slot.into_any_element()
                    }
                }))
        }))
}

/// The most characters a field shows before its caret; a longer text shows its end, after „…”.
pub const FIELD_SHOWN: usize = 44;

/// What a field's line shows of its text: the text before the caret (or before the selection),
/// the selected text when there is a selection, and the rest. More than [`FIELD_SHOWN`]
/// characters before the caret show their end after „…” (a selection reaching further back is
/// cut there too).
#[derive(Debug, PartialEq, Eq)]
pub struct ShownText {
    pub before: String,
    pub selected: Option<String>,
    pub after: String,
}

/// The part of `edit` a field's line shows; a selection only while `caret` (the field has the
/// focus), as a field without the focus shows no caret either.
pub fn shown_text(edit: &crate::osk::TextEdit, caret: bool) -> ShownText {
    let text = edit.text();
    let at = edit.caret();
    let (lo, hi) = if caret {
        (at.min(edit.anchor()), at.max(edit.anchor()))
    } else {
        (at, at)
    };
    let skip = text[..at].chars().count().saturating_sub(FIELD_SHOWN);
    let (start, mark) = if skip > 0 {
        let start = text[..at]
            .char_indices()
            .nth(skip + 1)
            .map_or(at, |(i, _)| i);
        (start, "…")
    } else {
        (0, "")
    };
    let lo = lo.max(start);
    ShownText {
        before: format!("{mark}{}", &text[start..lo]),
        selected: (lo != hi).then(|| text[lo..hi].to_string()),
        after: text[hi..].to_string(),
    }
}

/// A field's text as it is drawn: with its selection on the focus colour (Ctrl+A, Shift with the
/// arrows; audit item 5), or with the caret bar where typing goes while `caret`. The field and the
/// on-screen keyboard's own line both draw it, so the keyboard never types over a selection it
/// does not show. Debug selectors: `id`'s plus `-selection` and `-caret`.
pub fn field_text(id: FocusId, edit: &crate::osk::TextEdit, caret: bool) -> Vec<AnyElement> {
    let shown = shown_text(edit, caret);
    let mid = match shown.selected {
        Some(selected) => Some(
            div()
                .debug_selector(move || format!("{}-selection", selector(id)))
                .flex_none()
                .bg(rgb(theme::BRAND))
                .text_color(rgb(theme::BG))
                .child(selected)
                .into_any_element(),
        ),
        None => caret.then(|| {
            div()
                .debug_selector(move || format!("{}-caret", selector(id)))
                .flex_none()
                .w(theme::thin())
                .h(space(6))
                .bg(rgb(theme::BRAND_HI))
                .into_any_element()
        }),
    };
    std::iter::once(shown.before.into_any_element())
        .chain(mid)
        .chain(std::iter::once(shown.after.into_any_element()))
        .collect()
}

/// A one-line text field: its name above, the text under it with the caret where typing goes
/// while `caret` (the field has the focus), or `placeholder` dimmed while it is empty. The
/// caret is a bar between the text before and after it, so no text is measured. Its debug
/// selectors are the field's plus `-text`, `-caret` and `-selection` ([`field_text`]).
pub fn text_field(
    id: FocusId,
    focused: bool,
    label: impl Into<SharedString>,
    edit: &crate::osk::TextEdit,
    placeholder: impl Into<SharedString>,
    caret: bool,
) -> Stateful<Div> {
    let label = label.into();
    let line = div()
        .debug_selector(move || format!("{}-text", selector(id)))
        .h(space(8))
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .text(theme::LABEL)
        .text_color(rgb(theme::INK));
    let line = if edit.text().is_empty() && !caret {
        line.child(
            div()
                .text_color(rgb(theme::DIMMED))
                .child(placeholder.into()),
        )
    } else {
        line.children(field_text(id, edit, caret))
            .children((edit.text().is_empty()).then(|| {
                div()
                    .pl(space(2))
                    .text_color(rgb(theme::DIMMED))
                    .child(placeholder.into())
            }))
    };
    control(id, focused, format!("{label}: {}", edit.text()).into())
        .flex()
        .flex_col()
        .px(space(5))
        .py(space(2))
        .cursor_text()
        .child(
            div()
                .debug_selector(move || format!("{}-label", selector(id)))
                .text(theme::CAPTION)
                .text_color(rgb(theme::MUTED))
                .child(label),
        )
        .child(line)
}

/// The text of the value column: the same style in every kind of row.
fn value_text(text: SharedString, available: bool) -> Div {
    value_rich(Rich::from(text.to_string()), available)
}

/// A row's value in parts: `INK`, each toned part in its colour; on a dimmed row all `DIMMED`.
fn value_rich(text: Rich, available: bool) -> Div {
    let plain = if available { theme::INK } else { theme::DIMMED };
    rich_text(text, plain, available).text(theme::LABEL)
}

thread_local! {
    /// Where each choice row's arrows were last drawn (window coordinates): the shell's click on the row reads it, so
    /// a click on `‹` steps back and one on `›` forward, exactly once (a click on the left arrow
    /// stepped forward, as a click anywhere on the row did).
    static ARROWS: std::cell::RefCell<std::collections::HashMap<FocusId, [Option<gpui::Bounds<gpui::Pixels>>; 2]>> =
        std::cell::RefCell::default();
}

/// Which arrow of choice row `id` the window point `at` is on, as last drawn: `Some(false)` the left one (a step
/// back), `Some(true)` the right one; `None` elsewhere. A dimmed arrow is hit too (a click on it does nothing, never
/// what a click on the row does).
pub fn arrow_at(id: FocusId, at: gpui::Point<gpui::Pixels>) -> Option<bool> {
    ARROWS.with(|a| {
        let [less, more] = a.borrow().get(&id).copied()?;
        if less.is_some_and(|b| b.contains(&at)) {
            Some(false)
        } else if more.is_some_and(|b| b.contains(&at)) {
            Some(true)
        } else {
            None
        }
    })
}

/// `‹ value ›`; an arrow that leads nowhere is dimmed. A live arrow shows the pointer over it (a hover tint and a
/// hand) and records where it is drawn ([`arrow_at`]).
fn arrows(
    id: FocusId,
    text: &RowText,
    value: SharedString,
    less: bool,
    more: bool,
) -> (SharedString, Div) {
    let (shown, less, more) = match &text.unavailable {
        Some(word) => (word.clone(), false, false),
        None => (value, less, more),
    };
    let (less, more) = (less && !text.locked, more && !text.locked);
    let arrow = |data: &'static str, live: bool| {
        let side = usize::from(data == CHEVRON_RIGHT);
        let name = if side == 0 { "less" } else { "more" };
        let mark = gpui::canvas(
            move |b, _, _| {
                ARROWS.with(|a| a.borrow_mut().entry(id).or_default()[side] = Some(b));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let el = div()
            .id(name)
            .debug_selector(move || format!("{}-{name}", selector(id)))
            .relative()
            .flex_none()
            // A box only as tall as the icon (a plain block would add a line's height to the row).
            .flex()
            .rounded(space(1))
            .child(icon(data, theme::INK).opacity(if live { 1.0 } else { theme::DISABLED_OPACITY }))
            .child(mark);
        if live {
            el.cursor_pointer()
                .hover(|s| s.bg(rgb(theme::CONTROL_LINE)))
        } else {
            el
        }
    };
    let column = div()
        .child(arrow(CHEVRON_LEFT, less))
        .child(
            value_text(shown.clone(), !text.dimmed())
                .min_w(if text.compact { space(16) } else { space(24) })
                .flex()
                .justify_center(),
        )
        .child(arrow(CHEVRON_RIGHT, more));
    (shown, column)
}

/// A number changed with left and right. `can_less` and `can_more` are false at the ends.
pub fn stepper(
    id: FocusId,
    focused: bool,
    text: RowText,
    value: impl Into<SharedString>,
    can_less: bool,
    can_more: bool,
) -> Stateful<Div> {
    let (spoken, column) = arrows(id, &text, value.into(), can_less, can_more);
    row(id, focused, text, spoken, column)
}

/// One of a few named options, changed with left and right; it wraps around.
pub fn choice(
    id: FocusId,
    focused: bool,
    text: RowText,
    value: impl Into<SharedString>,
) -> Stateful<Div> {
    let (spoken, column) = arrows(id, &text, value.into(), true, true);
    row(id, focused, text, spoken, column)
}

/// A row of a list (a mod, a world, a version): the label, its explanation and, at the right,
/// a short value (`state`, e.g. „obecna”), in the value colour. A does what the hint bar says.
pub fn item(
    id: FocusId,
    focused: bool,
    text: RowText,
    state: Option<SharedString>,
) -> Stateful<Div> {
    item_rich(id, focused, text, state.map(|s| Rich::from(s.to_string())))
}

/// An [`item`] whose value says how things stand in its own colour („Już tu jest” in the OK green), in parts.
pub fn item_rich(id: FocusId, focused: bool, text: RowText, state: Option<Rich>) -> Stateful<Div> {
    let spoken: SharedString = state
        .as_ref()
        .map(|s| s.text.clone())
        .unwrap_or_default()
        .into();
    let live = !text.dimmed();
    let column = div().children(state.map(|s| value_rich(s, live)));
    row(id, focused, text, spoken, column)
}

/// A row that opens something (another screen): the label, its explanation, and an arrow in
/// place of a value. Unavailable, it shows the word instead of the arrow.
pub fn link(id: FocusId, focused: bool, text: RowText) -> Stateful<Div> {
    link_with(id, focused, text, None)
}

/// A [`link`] that also says how things stand behind it (who is signed in, which version
/// this is): `state`, in the secondary colour, before the arrow. Its debug selector is the
/// row's plus `-state`.
pub fn link_with(
    id: FocusId,
    focused: bool,
    text: RowText,
    state: Option<SharedString>,
) -> Stateful<Div> {
    let state = state.map(|s| Rich::from(s.to_string()));
    link_with_lead(id, focused, text, state, None)
}

/// A [`link_with`] with something before its text (the hub's Sterowanie padem: the pad icon), its state in parts,
/// each in its tone (`MUTED` where plain: „Nie zalogowano” in amber, an update ready in green).
pub fn link_with_lead(
    id: FocusId,
    focused: bool,
    text: RowText,
    state: Option<Rich>,
    lead: Option<gpui::AnyElement>,
) -> Stateful<Div> {
    let (spoken, column) = match (&text.unavailable, state) {
        (Some(word), _) => (word.clone(), div().child(value_text(word.clone(), false))),
        (None, state) => (
            state
                .as_ref()
                .map(|s| s.text.clone())
                .unwrap_or_default()
                .into(),
            div()
                .children(state.map(|state| {
                    rich_text(state, theme::MUTED, true)
                        .debug_selector(move || format!("{}-state", selector(id)))
                        .text(theme::BODY)
                }))
                .child(icon(CHEVRON_RIGHT, theme::INK)),
        ),
    };
    row_with(id, focused, text, spoken, column, lead)
}

/// A switch. `state` is the word for where it stands (`Str::On`, `Str::Off`), shown beside it,
/// so the state is never told by colour alone. An unavailable switch shows its own word, has no
/// green and rests on the off side.
pub fn toggle(
    id: FocusId,
    focused: bool,
    text: RowText,
    on: bool,
    state: impl Into<SharedString>,
) -> Stateful<Div> {
    toggle_with_lead(id, focused, text, on, state, None)
}

/// A [`toggle`] with something before its text (Mody's installed rows: the project's icon).
pub fn toggle_with_lead(
    id: FocusId,
    focused: bool,
    text: RowText,
    on: bool,
    state: impl Into<SharedString>,
    lead: Option<gpui::AnyElement>,
) -> Stateful<Div> {
    let available = text.is_available();
    let lit = on && available;
    // Waiting for a sign-in it still says where it stands, dimmed.
    let drawn = available && !text.locked;
    let shown = text.unavailable.clone().unwrap_or_else(|| state.into());
    // On says so in the OK green too, beside the green track; off stays plain (it is not a fault).
    let word = Rich::new().push(&shown, if lit { Tone::Ok } else { Tone::Plain });
    let column = div()
        .child(value_rich(word, drawn))
        .child(switch_track(lit, drawn));
    row_with(id, focused, text, shown, column, lead)
}

/// A toggle's track with its knob, on the right when `lit`; `drawn` false dims it (unavailable, or waiting for a
/// sign-in).
pub fn switch_track(lit: bool, drawn: bool) -> Div {
    let knob =
        div()
            .size(space(5))
            .rounded(space(3))
            .bg(rgb(if lit { theme::BG } else { theme::MUTED }));
    let track = div()
        .flex_none()
        .flex()
        .items_center()
        .w(space(12))
        .h(space(7))
        .px(space(1))
        .rounded(space(4))
        .border(theme::thin())
        .border_color(rgb(if lit { theme::LIVE } else { theme::MUTED }))
        .bg(if lit {
            rgb(theme::LIVE).into()
        } else {
            transparent_black()
        })
        .opacity(if drawn { 1.0 } else { theme::DISABLED_OPACITY });
    let track = if lit { track.justify_end() } else { track };
    track.child(knob)
}

/// The debug selector of [`scrollbar`]'s thumb.
pub const SCROLL_THUMB: &str = "scroll-thumb";

/// A visible scrollbar for the list `handle` scrolls (the Library's, Światy's and
/// Serwery's lists show how much more there is): a thin track down the right edge of its parent (which is
/// `relative`) with a thumb as tall as the share shown and where the list stands. Read off the handle's last
/// layout, so it follows one frame behind a jump, as the list itself is drawn; `None` while everything fits. A press
/// (a click, a tap) on the track brings that part of the list into view, and dragging along it follows (audit item
/// 8: the mouse and touch had no handle); the pad, the wheel and the keys scroll the list as before.
///
/// `moved` is set when the mouse moves the list by the bar: the list then stays where it was put (the shell's
/// `page_free`), nothing scrolls it back to the focus.
pub fn scrollbar(
    handle: &gpui::ScrollHandle,
    moved: &std::rc::Rc<std::cell::Cell<bool>>,
) -> Option<Div> {
    let shown = handle.bounds().size.height.as_f32();
    let more = handle.max_offset().y.as_f32();
    if shown <= 0.0 || more <= 0.5 {
        return None;
    }
    let total = shown + more;
    let thumb = (shown * shown / total).max(shown * 0.08);
    let at = (-handle.offset().y.as_f32()).clamp(0.0, more) / more;
    let top = (shown - thumb) * at;
    let seek = {
        let handle = handle.clone();
        let moved = moved.clone();
        std::rc::Rc::new(move |y: gpui::Pixels, window: &mut gpui::Window| {
            moved.set(true);
            scroll_to_fraction(&handle, y);
            window.refresh();
        })
    };
    let on_down = seek.clone();
    Some(
        div()
            .debug_selector(|| "scrollbar".into())
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(space(2))
            .rounded(space(1))
            .bg(rgb(theme::LINE))
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, move |e, window, cx| {
                cx.stop_propagation();
                on_down(e.position.y, window);
            })
            .on_mouse_move(move |e, window, _| {
                if e.pressed_button == Some(gpui::MouseButton::Left) {
                    seek(e.position.y, window);
                }
            })
            .child(
                div()
                    .debug_selector(|| SCROLL_THUMB.into())
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(gpui::px(top))
                    .h(gpui::px(thumb))
                    .rounded(space(1))
                    .bg(rgb(theme::MUTED)),
            ),
    )
}

/// Scrolls the list `handle` scrolls so the point at window height `y` along its track is the middle of the view.
pub fn scroll_to_fraction(handle: &gpui::ScrollHandle, y: gpui::Pixels) {
    let b = handle.bounds();
    let shown = b.size.height.as_f32();
    let more = handle.max_offset().y.as_f32();
    if shown <= 0.0 || more <= 0.0 {
        return;
    }
    let along = ((y - b.top()).as_f32() / shown).clamp(0.0, 1.0);
    let to = (along * (shown + more) - shown / 2.0).clamp(0.0, more);
    let mut offset = handle.offset();
    offset.y = gpui::px(-to);
    handle.set_offset(offset);
}

/// A switch as a third of a row (Ustawienia's three support switches): its icon, its name on one
/// line and the track, nothing below them, so three share the width of one row. `spoken` is what a screen reader
/// hears after the name (where it stands, and the help or the reason it is unavailable); `available` false dims
/// the name and the track. `compact` (a window narrower than the grid): a name longer than its room goes on to a
/// second line instead of being cut.
#[allow(clippy::too_many_arguments)]
pub fn switch_tile(
    id: FocusId,
    focused: bool,
    label: SharedString,
    spoken: SharedString,
    on: bool,
    available: bool,
    lead: gpui::AnyElement,
    compact: bool,
) -> Stateful<Div> {
    let (name_colour, _) = row_colours(available);
    let name = div()
        .debug_selector(move || format!("{}-label", selector(id)))
        .min_w_0()
        .text(theme::LABEL)
        .text_color(rgb(name_colour));
    let name = if compact { name } else { name.truncate() };
    let control = control(id, focused, format!("{label}: {spoken}").into());
    let control = if available {
        control
    } else {
        control.cursor_default()
    };
    control
        .flex()
        .items_center()
        .gap(space(3))
        .px(space(4))
        .py(space(3))
        .child(lead)
        .child(
            // The name is as wide as its text (as an option row's), so a layout test can tell when it is cut.
            div().flex_1().min_w_0().flex().child(name.child(label)),
        )
        .child(switch_track(on && available, available))
}

/// A click handler as the shell's `Context::listener` makes one.
pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What the mouse can do inside an [`option`] row. The row itself takes no click: a stray
/// one must not reset a setting.
#[derive(Default)]
pub struct OptionClicks {
    /// One step to the left (the left arrow).
    pub less: Option<OnClick>,
    /// One step to the right.
    pub more: Option<OnClick>,
    /// "Przywróć domyślne".
    pub restore: Option<OnClick>,
}

/// How an [`option`] row shows where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionValue {
    /// `‹ value ›`, changed with left and right; an arrow that leads nowhere is dimmed.
    Steps {
        value: SharedString,
        less: bool,
        more: bool,
    },
    /// A value that is only shown.
    Fixed(SharedString),
    /// Several values that are only shown (the JVM arguments): each whole, wrapped under the
    /// explanation over as many lines as they need, so the row grows with them.
    List(Vec<SharedString>),
}

/// The width of an [`option`] row's value column, in rem: the same in every row, so the
/// arrows of a screen's rows stand under each other.
pub const OPTION_VALUE_REM: f32 = 18.0;

/// A tuning option with its own way back to the default: the label and its one-line
/// explanation on the left, the value on the right, and, while `restore` is given (the
/// option is not at its default), a small "Przywróć domyślne" beside the label. That label
/// takes no room of its own, so a row is the same size with and without it. The parts' debug
/// selectors are the row's plus `-less`, `-more` and `-restore`; a list of values is `-list`
/// and its values `-item-0` and so on.
pub fn option(
    id: FocusId,
    focused: bool,
    text: RowText,
    value: OptionValue,
    restore: Option<SharedString>,
    clicks: OptionClicks,
) -> Stateful<Div> {
    let part = move |name: &'static str| move || format!("{}-{name}", selector(id));
    let available = text.is_available();
    let (name_colour, help_colour) = row_colours(available);
    let (value_shown, steps, items) = match value {
        // Arrows only where a step can be taken: a row that cannot be changed here, or one
        // with no step either way, shows its value alone (arrows that lead nowhere made a
        // live row look like an unavailable one).
        OptionValue::Steps { value, less, more } => (
            value,
            (available && (less || more)).then_some((less, more)),
            Vec::new(),
        ),
        OptionValue::Fixed(value) => (value, None, Vec::new()),
        OptionValue::List(items) => (SharedString::default(), None, items),
    };
    // An unavailable row shows its word and nothing of the list.
    let items = if available { items } else { Vec::new() };
    let spoken: SharedString = if items.is_empty() {
        text.unavailable.clone().unwrap_or(value_shown.clone())
    } else {
        items.join(" ").into()
    };
    let shown = text.unavailable.clone().unwrap_or(value_shown);
    // Each value whole and in the row's full ink: they are what the row is there to show.
    let list = (!items.is_empty()).then(|| {
        div()
            .debug_selector(part("list"))
            .flex()
            .flex_wrap()
            .gap_x(space(4))
            .pt(space(1))
            .text(theme::BODY)
            .text_color(rgb(theme::INK))
            .children(items.into_iter().enumerate().map(|(i, item)| {
                div()
                    .debug_selector(move || format!("{}-item-{i}", selector(id)))
                    .max_w_full()
                    .child(item)
            }))
    });
    let arrow = |name: &'static str, data: &'static str, live: bool, click: Option<OnClick>| {
        let live = live && available;
        let arrow = div()
            .id(name)
            .debug_selector(part(name))
            .flex_none()
            .rounded(space(1))
            .child(icon(data, theme::INK).opacity(if live {
                1.0
            } else {
                theme::DISABLED_OPACITY
            }));
        match click {
            Some(click) if live => arrow
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::CONTROL_LINE)))
                .on_click(click),
            _ => arrow,
        }
    };
    let value_text = value_text(shown.clone(), available)
        .flex_1()
        .min_w_0()
        .truncate();
    let column = match steps {
        Some((less, more)) => div()
            .child(arrow("less", CHEVRON_LEFT, less, clicks.less))
            .child(value_text.text_center())
            .child(arrow("more", CHEVRON_RIGHT, more, clicks.more)),
        None => div().child(value_text.text_right()),
    };
    let restore = restore.filter(|_| available).map(|label| {
        let pill = div()
            .id("restore")
            .debug_selector(part("restore"))
            .flex_none()
            .flex()
            .items_center()
            .gap(space(1))
            .h(space(6))
            .px(space(2))
            .rounded(theme::radius())
            .border(theme::thin())
            .border_color(rgb(theme::MUTED))
            .text(theme::CAPTION)
            .text_color(rgb(theme::INK))
            .child(icon(ICON_RESTORE, theme::INK).size(space(4)))
            .child(label);
        match clicks.restore {
            Some(click) => pill.cursor_pointer().on_click(click),
            None => pill,
        }
    });
    control(id, focused, format!("{}: {spoken}", text.label).into())
        // Only the arrows and "Przywróć domyślne" take a click.
        .cursor_default()
        .flex()
        .items_center()
        .justify_between()
        .gap(space(6))
        .px(space(5))
        .py(space(3))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    // One label line tall, whatever stands in it.
                    div()
                        .flex()
                        .items_center()
                        .gap(space(3))
                        .h(rems(theme::LABEL.size * theme::LABEL.line))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text(theme::LABEL)
                                .text_color(rgb(name_colour))
                                .child(text.label),
                        )
                        .children(restore),
                )
                .children(text.help.map(|help| {
                    let rich = Rich {
                        text: help.to_string(),
                        tones: text.help_tones,
                    };
                    rich_text(rich, help_colour, available).text(theme::CAPTION)
                }))
                .children(list),
        )
        .child(
            column
                .flex_none()
                .w(rems(OPTION_VALUE_REM))
                .h(space(8))
                .flex()
                .items_center()
                .gap(space(3)),
        )
}

/// Debug selectors of a progress bar's two parts.
pub const PROGRESS_TRACK: &str = "progress-track";
pub const PROGRESS_FILL: &str = "progress-fill";

/// The track and the fill of a progress bar: the same wherever the bar stands, focused or
/// not. The fill is `PROGRESS` (neither the focus coral nor the error red: "this much is
/// done" is not a warning and not the focus), the track `PROGRESS_TRACK`, light enough to
/// read at 3:1 on every fill a bar stands on, so the part still to come is seen too.
pub const fn progress_colours() -> (u32, u32) {
    (theme::PROGRESS_TRACK, theme::PROGRESS)
}

/// The part of a waiting bar that moves ([`progress_waiting`]).
pub const PROGRESS_WAIT: &str = "progress-wait";
/// How much of the track the moving part of a waiting bar covers.
const WAIT_SHARE: f32 = 0.3;
/// One pass of it along the track and back.
const WAIT_SWEEP: std::time::Duration = std::time::Duration::from_millis(1800);

fn progress_track() -> Div {
    div()
        .debug_selector(|| PROGRESS_TRACK.into())
        .w_full()
        .h(space(2))
        .rounded(space(1))
        .bg(rgb(progress_colours().0))
}

/// A progress bar, `fraction` (0 to 1) full.
pub fn progress(fraction: f32) -> Div {
    let fraction = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    progress_track().child(
        div()
            .debug_selector(|| PROGRESS_FILL.into())
            .h_full()
            .w(relative(fraction))
            .rounded(space(1))
            .bg(rgb(progress_colours().1)),
    )
}

/// A bar for work that cannot be measured yet (nothing fetched so far, or a step without
/// files): a short piece of the fill travels along the track, so an empty track is never
/// taken for a launcher that hangs. `still` holds it in the middle (a frozen clock: the
/// rig's shots).
pub fn progress_waiting(still: bool) -> Div {
    use gpui::{Animation, AnimationExt as _, IntoElement as _, pulsating_between};
    let piece = || {
        div()
            .debug_selector(|| PROGRESS_WAIT.into())
            .absolute()
            .top_0()
            .bottom_0()
            .w(relative(WAIT_SHARE))
            .rounded(space(1))
            .bg(rgb(progress_colours().1))
    };
    let middle = (1.0 - WAIT_SHARE) / 2.0;
    let piece = if still {
        piece().left(relative(middle)).into_any_element()
    } else {
        piece()
            .with_animation(
                "progress-waiting",
                Animation::new(WAIT_SWEEP)
                    .repeat()
                    .with_easing(pulsating_between(0.0, 1.0 - WAIT_SHARE)),
                |piece, left| piece.left(relative(left)),
            )
            .into_any_element()
    };
    progress_track().relative().child(piece)
}

/// The debug selectors of a bar of steps ([`progress_steps`]), of its part for the step
/// being worked on, and of the parts of the other steps. The current part's own track, fill
/// and moving piece keep the plain bar's selectors.
pub const PROGRESS_BAR: &str = "progress-bar";
pub const PROGRESS_CURRENT: &str = "progress-current";
pub const PROGRESS_OTHER: &str = "progress-other";

/// A bar for a job of `count` steps, one part per step, so it shows the whole job: the steps
/// done are full, the current one (`current`, from 0) is `fraction` full ([`progress`]) or,
/// with nothing to measure, waiting ([`progress_waiting`]), and the ones to come are empty
/// tracks. A job of one step is a plain bar.
pub fn progress_steps(current: usize, count: usize, fraction: Option<f32>, still: bool) -> Div {
    let count = count.max(1);
    let current = current.min(count - 1);
    // A step done or to come: its track, full or empty.
    let other = |full: bool| {
        let (track, fill) = progress_colours();
        div()
            .debug_selector(|| PROGRESS_OTHER.into())
            .w_full()
            .h(space(2))
            .rounded(space(1))
            .bg(rgb(if full { fill } else { track }))
    };
    div()
        .debug_selector(|| PROGRESS_BAR.into())
        .w_full()
        .flex()
        .gap(space(1))
        .children((0..count).map(|step| {
            let slot = div().flex_1().min_w_0();
            if step != current {
                slot.child(other(step < current))
            } else {
                slot.debug_selector(|| PROGRESS_CURRENT.into())
                    .child(match fraction {
                        Some(fraction) => progress(fraction),
                        None => progress_waiting(still),
                    })
            }
        }))
}

/// What a [`notice`] is about; it picks the icon and its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// Something to know (a hint, a status).
    Info,
    /// Something was left out or needs attention, but things went on.
    Warning,
    /// Something failed (`i18n::failure_text`).
    Error,
    /// Something was done as asked.
    Success,
}

/// The icon of a kind of notice, and its colour.
pub fn notice_icon(kind: Notice) -> (&'static str, u32) {
    match kind {
        Notice::Info => (ICON_INFO, theme::MUTED),
        Notice::Warning => (ICON_WARNING, theme::WARM),
        Notice::Error => (ICON_ERROR, theme::ERROR),
        Notice::Success => (ICON_CHECK, theme::LIVE),
    }
}

/// The colour of a short status text of a kind of notice (a word or a phrase beside its icon, never a sentence of a
/// message): the status text tokens, `plain` for [`Notice::Info`].
pub const fn notice_text(kind: Notice, plain: u32) -> u32 {
    match kind {
        Notice::Info => plain,
        Notice::Warning => theme::TEXT_WARN,
        Notice::Error => theme::TEXT_DANGER,
        Notice::Success => theme::TEXT_OK,
    }
}

/// An icon and a text at body size, with nothing around them: the content of a [`notice`].
pub fn message(kind: Notice, text: impl Into<SharedString>) -> Div {
    let (data, colour) = notice_icon(kind);
    div()
        .flex()
        .items_start()
        .gap(space(3))
        // The icon is 1.5 rem and a body line 1.75: nudged to sit on the first line's middle.
        .child(icon(data, colour).mt(theme::thin()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text(theme::BODY)
                .text_color(rgb(theme::INK))
                .child(text.into()),
        )
}

/// The debug selectors of a [`dialog_lines`]'s heading and text.
pub const DIALOG_TITLE: &str = "dialog-title";
pub const DIALOG_TEXT: &str = "dialog-text";

/// The content of a message over the screen: the icon hangs at the left; the heading (what happened, when the
/// message has one), the text and the answers share one left edge beside it. The text comes as paragraphs, one under
/// the other (a list of what is missing, each with its fix), and the answers in rows: each row of the focus layer on
/// its own line, left-aligned in the order given (the one the focus starts on first), so Left and Right walk what
/// stands side by side and Up and Down go between lines (the pad's order follows the drawn layout).
///
/// The returned element is the dialog's panel itself (the caller gives it its width, padding and look, and a
/// `max_h_full` inside the window's safe area): the heading and the answers keep their height, and only the text
/// gives way – it scrolls in `scroll` (the wheel, the scrollbar `bar`, and the pad's and the keys' Up and Down
/// through the reducer), as the update dialog's notes do. Text that fits is simply shown whole. `compact` (a window
/// narrower than the grid) packs the answers closer under the text, which is left more room.
#[allow(clippy::too_many_arguments)]
pub fn dialog_lines(
    kind: Notice,
    title: Option<SharedString>,
    lines: Vec<SharedString>,
    answers: Vec<Vec<Stateful<Div>>>,
    scroll: &gpui::ScrollHandle,
    bar: Option<Div>,
    strip_rem: f32,
    compact: bool,
) -> Div {
    let (data, colour) = notice_icon(kind);
    // The icon sits on the middle of the first line, whichever style that line has.
    let first = if title.is_some() {
        theme::HEADING
    } else {
        theme::BODY
    };
    let nudge = (first.size * first.line - 1.5) / 2.0;
    let has_text = lines.iter().any(|l| !l.is_empty());
    // The scroll area is a flex item itself (a percentage height of a panel whose height is only a maximum would
    // resolve to the whole text), as the update dialog's notes are.
    let text = div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .pr(rems(if bar.is_some() { strip_rem } else { 0. }))
        .child(
            div()
                .id("dialog-text")
                .debug_selector(|| DIALOG_TEXT.into())
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .text(theme::BODY)
                .text_color(rgb(theme::INK))
                .flex()
                .flex_col()
                .gap(space(2))
                .children(lines.into_iter().map(|line| div().child(line))),
        )
        .children(bar);
    div()
        .flex()
        .items_start()
        .gap(space(3))
        .child(icon(data, colour).flex_none().mt(rems(nudge)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .min_h_0()
                .flex()
                .flex_col()
                .children(title.map(|title| {
                    div()
                        .debug_selector(|| DIALOG_TITLE.into())
                        .flex_none()
                        .pb(space(2))
                        .text(theme::HEADING)
                        .text_color(rgb(theme::INK))
                        .child(title)
                }))
                .children(has_text.then_some(text))
                .child(
                    div()
                        .debug_selector(|| DIALOG_ANSWERS.into())
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(if compact { space(2) } else { space(4) })
                        .pt(if compact { space(3) } else { space(6) })
                        .children(answers.into_iter().map(|row| {
                            let gap = if compact { space(2) } else { space(4) };
                            div().flex().flex_wrap().gap(gap).children(row)
                        })),
                ),
        )
}

/// The debug selector of a [`dialog_lines`]'s answers (all their rows).
pub const DIALOG_ANSWERS: &str = "dialog-answers";

/// The line that says a list goes on beyond what is shown: `text` ("Jeszcze 2 poniżej") and
/// an arrow the way the rest is (`down`, else up). One look wherever rows are left out.
pub fn more_cue(text: impl Into<SharedString>, down: bool) -> Div {
    let icon = if down {
        Icon::ChevronDown
    } else {
        Icon::ChevronUp
    };
    div()
        .flex()
        .items_center()
        .gap(space(2))
        .text(theme::CAPTION)
        .text_color(rgb(theme::MUTED))
        .child(text.into())
        .child(icon_of(icon, theme::MUTED, space(5)))
}

/// The debug selectors of a [`card`]'s heading and text.
pub const CARD_TITLE: &str = "card-title";
pub const CARD_TEXT: &str = "card-text";

/// A screen's one card (a state of the sign-in screen, the signed-in account, why the
/// launcher cannot run): set apart from the page by a quiet outline, never the focus colour.
/// `icon` at the left; the heading and, under it, the text beside it. As wide as the room it
/// is given and as tall as what it says: no empty lower half.
pub fn card(
    icon: AnyElement,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
) -> Div {
    card_toned(icon, title, text, theme::MUTED)
}

/// [`card`] with the second line in `tone` (a status that asks for something is amber).
pub fn card_toned(
    icon: AnyElement,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    tone: u32,
) -> Div {
    card_with(icon, title, text, tone, None, None, None)
}

/// [`card_toned`] with an optional third line (its text and tone) and an element at the card's right (its buttons) or, as `below`, under its text.
pub fn card_with(
    icon: AnyElement,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    tone: u32,
    third: Option<(SharedString, u32)>,
    trailing: Option<AnyElement>,
    below: Option<AnyElement>,
) -> Div {
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(space(5))
        .p(space(6))
        .rounded(theme::radius())
        .border(theme::thin())
        .border_color(rgb(theme::LINE))
        .bg(rgb(theme::SURFACE))
        .child(icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(space(2))
                .child(
                    div()
                        .debug_selector(|| CARD_TITLE.into())
                        .text(theme::HEADING)
                        .text_color(rgb(theme::INK))
                        .child(title.into()),
                )
                .child(
                    div()
                        .debug_selector(|| CARD_TEXT.into())
                        .text(theme::BODY)
                        .text_color(rgb(tone))
                        .child(text.into()),
                )
                .children(
                    third.map(|(text, tone)| {
                        div().text(theme::BODY).text_color(rgb(tone)).child(text)
                    }),
                )
                .children(below),
        )
        .children(trailing)
}

/// A message set apart from the screen: an icon and the text at body size in a quiet panel.
/// Not focusable; put the buttons that answer it next to it.
pub fn notice(kind: Notice, text: impl Into<SharedString>) -> Div {
    message(kind, text)
        .px(space(5))
        .py(space(3))
        .rounded(theme::radius())
        .border(theme::thin())
        .border_color(rgb(theme::LINE))
        .bg(rgb(theme::SURFACE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_host;
    use gpui::{AnyElement, TestAppContext, px, rems, size};

    const TILE: FocusId = FocusId::new("tile");
    const BUTTON: FocusId = FocusId::new("button");
    const STEPPER: FocusId = FocusId::at("row", 0);

    #[test]
    fn a_fields_line_shows_its_selection_or_its_caret_and_the_end_of_a_long_text() {
        use crate::osk::TextEdit;
        let shown = |before: &str, selected: Option<&str>, after: &str| ShownText {
            before: before.into(),
            selected: selected.map(Into::into),
            after: after.into(),
        };
        let mut edit = TextEdit::line(200);
        edit.type_str("sodium");
        assert_eq!(shown_text(&edit, true), shown("sodium", None, ""));
        edit.select_all();
        assert_eq!(shown_text(&edit, true), shown("", Some("sodium"), ""));
        // Without the focus there is no caret and no selection to show.
        assert_eq!(shown_text(&edit, false), shown("sodium", None, ""));
        edit.to_end(true);
        edit.extend(crate::osk::edit::Extend::Left);
        assert_eq!(shown_text(&edit, true), shown("sodiu", Some("m"), ""));
        // A long text shows its end before the caret after „…”, and a selection reaching further
        // back is cut there as well.
        let long = "a".repeat(FIELD_SHOWN + 10);
        let mut edit = TextEdit::line(200);
        edit.type_str(&long);
        let tail = format!("…{}", "a".repeat(FIELD_SHOWN - 1));
        assert_eq!(shown_text(&edit, true), shown(&tail, None, ""));
        edit.select_all();
        let cut = "a".repeat(FIELD_SHOWN - 1);
        assert_eq!(shown_text(&edit, true), shown("…", Some(&cut), ""));
    }
    const TOGGLE: FocusId = FocusId::at("row", 1);
    const CHOICE: FocusId = FocusId::at("row", 2);
    const OFF_TOGGLE: FocusId = FocusId::at("row", 3);
    const NO_TOGGLE: FocusId = FocusId::at("row", 4);
    const NO_STEPPER: FocusId = FocusId::at("row", 5);
    const NO_CHOICE: FocusId = FocusId::at("row", 6);
    const WORKING: FocusId = FocusId::new("working");
    const ALL: [FocusId; 10] = [
        TILE, BUTTON, STEPPER, TOGGLE, CHOICE, OFF_TOGGLE, NO_TOGGLE, NO_STEPPER, NO_CHOICE,
        WORKING,
    ];
    const NAMES: [&str; 12] = [
        "tile-0",
        "button-0",
        "row-0",
        "row-1",
        "row-2",
        "row-3",
        "row-4",
        "row-5",
        "row-6",
        "working-0",
        "working-0-label",
        "working-0-step",
    ];

    /// A working item as a screen builds one: the line with its step, and the bar.
    fn working(
        id: FocusId,
        focused: bool,
        label: &str,
        step: &str,
        fraction: f32,
    ) -> Stateful<Div> {
        control(id, focused, label.to_string().into())
            .flex()
            .flex_col()
            .gap(space(2))
            .p(space(6))
            .child(progress_line(
                id,
                label.to_string().into(),
                Some(step.to_string().into()),
            ))
            .child(progress(fraction))
    }

    fn specimen(focus: Option<FocusId>) -> AnyElement {
        let on = |id| focus == Some(id);
        let help = "Więcej pamięci pomaga dużym paczkom modów, za dużo spowalnia system.";
        let column = || {
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(space(4))
                .p(space(8))
                .w(rems(40.))
        };
        let first = column()
            .child(working(TILE, on(TILE), "Graj", "krok", 0.0))
            .child(button(BUTTON, on(BUTTON), "Spróbuj ponownie"))
            .child(
                stepper(
                    STEPPER,
                    on(STEPPER),
                    RowText::new("Pamięć dla gry").help(help),
                    "8192 MB",
                    false,
                    true,
                )
                .w_full(),
            )
            .child(
                toggle(
                    TOGGLE,
                    on(TOGGLE),
                    RowText::new("GameMode"),
                    true,
                    "włączone",
                )
                .w_full(),
            )
            .child(choice(CHOICE, on(CHOICE), RowText::new("Język"), "Polski").w_full());
        let second = column()
            .child(
                toggle(
                    OFF_TOGGLE,
                    on(OFF_TOGGLE),
                    RowText::new("GameMode"),
                    false,
                    "wyłączone",
                )
                .w_full(),
            )
            .child(
                toggle(
                    NO_TOGGLE,
                    on(NO_TOGGLE),
                    RowText::new("gamescope").unavailable("niedostępne"),
                    true,
                    "włączone",
                )
                .w_full(),
            )
            .child(
                stepper(
                    NO_STEPPER,
                    on(NO_STEPPER),
                    RowText::new("Odświeżanie").unavailable("niedostępne"),
                    "60 Hz",
                    true,
                    true,
                )
                .w_full(),
            )
            .child(
                choice(
                    NO_CHOICE,
                    on(NO_CHOICE),
                    RowText::new("Filtr").unavailable("niedostępne"),
                    "brak",
                )
                .w_full(),
            )
            .child(
                working(
                    WORKING,
                    on(WORKING),
                    "Pobieranie Javy – 12\u{a0}z\u{a0}80",
                    "krok\u{a0}4\u{a0}z\u{a0}5",
                    0.7,
                )
                .w_full(),
            );
        div()
            .flex()
            .text(theme::BODY)
            .font_family(theme::FONT_FAMILY)
            .child(first)
            .child(second)
            .into_any_element()
    }

    /// A row that cannot be changed here does not show the hand: the screen ignores its
    /// activation, and the pointer must not promise otherwise.
    #[test]
    fn unavailable_rows_have_no_pointer_cursor() {
        use gpui::{CursorStyle, Styled as _};
        let id = FocusId::new("row");
        let live = || RowText::new("Steam");
        let dead = || RowText::new("Steam").unavailable("niedostępne");
        let cursor = |mut el: Stateful<Div>| el.style().mouse_cursor;
        let hand = Some(CursorStyle::PointingHand);
        assert_eq!(cursor(link(id, false, live())), hand);
        assert_eq!(cursor(toggle(id, false, live(), true, "włączone")), hand);
        assert_eq!(cursor(choice(id, false, live(), "Polski")), hand);
        assert_eq!(cursor(stepper(id, false, live(), "8", true, true)), hand);
        assert_eq!(cursor(button(id, false, "Wstecz")), hand);
        for el in [
            link(id, true, dead()),
            toggle(id, true, dead(), true, "włączone"),
            choice(id, true, dead(), "Polski"),
            stepper(id, true, dead(), "8", true, true),
        ] {
            assert_eq!(cursor(el), Some(CursorStyle::Arrow));
        }
        assert!(live().is_available() && !dead().is_available());

        // A tuning row takes clicks only on its arrows and on "Przywróć domyślne": the row
        // itself never shows the hand, available or not.
        let steps = || OptionValue::Steps {
            value: "8192 MB".into(),
            less: true,
            more: true,
        };
        let restore = || Some("Przywróć domyślne".into());
        for text in [live(), dead()] {
            let row = option(id, true, text, steps(), restore(), OptionClicks::default());
            assert_eq!(cursor(row), Some(CursorStyle::Arrow));
        }
    }

    #[test]
    fn selector_names_the_item() {
        assert_eq!(selector(FocusId::at("row", 2)), "row-2");
        assert_eq!(
            RowText::new("a").help("b"),
            RowText {
                label: "a".into(),
                help: Some("b".into()),
                unavailable: None,
                locked: false,
                marks: None,
                help_tones: Vec::new(),
                compact: false,
            }
        );
        assert!(RowText::new("a").is_available());
        assert!(!RowText::new("a").unavailable("nie").is_available());
    }

    /// A text in parts keeps each part's own byte range, past Polish letters and no-break spaces, joined by „ · ”;
    /// a plain part has no range, and a plain help drops the tones of an earlier rich one.
    #[test]
    fn rich_text_keeps_each_parts_range() {
        let r = Rich::new()
            .then("Już tu jest", Tone::Ok)
            .then("Minecraft\u{a0}26.3", Tone::Plain)
            .then("15\u{a0}modów", Tone::Meta(theme::META_COUNT))
            .then("", Tone::Danger);
        assert_eq!(
            r.text,
            "Już tu jest · Minecraft\u{a0}26.3 · 15\u{a0}modów · "
        );
        let parts: Vec<(&str, Tone)> = (r.tones.iter())
            .map(|(range, tone)| (&r.text[range.clone()], *tone))
            .collect();
        assert_eq!(
            parts,
            [
                ("Już tu jest", Tone::Ok),
                ("15\u{a0}modów", Tone::Meta(theme::META_COUNT))
            ]
        );
        assert_eq!(r.tone_at(0), Tone::Ok);
        assert_eq!(r.tone_at(r.text.find("Mine").unwrap()), Tone::Plain);
        assert_eq!(Rich::from("x"), Rich::new().push("x", Tone::Plain));
        let row = RowText::new("a").help_rich(r.clone());
        assert_eq!(row.help.as_deref(), Some(r.text.as_str()));
        assert_eq!(row.help_tones, r.tones);
        assert!(
            RowText::new("a")
                .help_rich(r)
                .help("b")
                .help_tones
                .is_empty()
        );
    }

    /// An icon GPUI cannot parse paints nothing: render both, and check they mirror each other.
    #[gpui::test]
    fn chevrons_render(cx: &mut TestAppContext) {
        let alpha = |icon: &str| {
            let image = cx
                .update(|cx| cx.svg_renderer().render_single_frame(icon.as_bytes(), 1.0))
                .unwrap();
            let width = image.size(0).width.0 as usize;
            let alpha: Vec<bool> = image
                .as_bytes(0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[3] > 127)
                .collect();
            (width, alpha)
        };
        let (width, left) = alpha(CHEVRON_LEFT);
        let (_, right) = alpha(CHEVRON_RIGHT);
        assert!(left.iter().filter(|on| **on).count() > width);
        let mirrored: Vec<bool> = left
            .chunks(width)
            .flat_map(|row| row.iter().rev().copied())
            .collect();
        assert_eq!(mirrored, right);
        // Down is up turned over.
        let (_, down) = alpha(CHEVRON_DOWN);
        let (_, up) = alpha(CHEVRON_UP);
        assert!(down.iter().filter(|on| **on).count() > width);
        let flipped: Vec<bool> = down.chunks(width).rev().flatten().copied().collect();
        assert_eq!(flipped, up);
        assert_ne!(down, left);
        // The other icons draw something too, each its own shape.
        let shapes: Vec<Vec<bool>> = [
            ICON_INFO,
            ICON_WARNING,
            ICON_ERROR,
            ICON_PLAY,
            ICON_DOWNLOAD,
            ICON_PERSON,
            ICON_RESTORE,
            ICON_DOTS,
        ]
        .into_iter()
        .map(|icon| alpha(icon).1)
        .collect();
        for (i, shape) in shapes.iter().enumerate() {
            // (The three dots, the last one, are small by nature.)
            let least = if i + 1 == shapes.len() {
                width
            } else {
                4 * width
            };
            assert!(shape.iter().filter(|on| **on).count() > least, "icon {i}");
        }
        for (i, shape) in shapes.iter().enumerate() {
            assert!(!shapes[..i].contains(shape), "icon {i} repeats another");
        }
    }

    /// The focus border is always reserved: moving the focus moves no pixel of layout.
    #[test]
    fn focus_never_moves_anything() {
        test_host::run(|cx| {
            let viewport = size(px(1280.), px(800.));
            let rest: Vec<_> = {
                let cx = test_host::open(cx, viewport, 1.0, || specimen(None));
                NAMES.iter().map(|n| test_host::bounds(cx, n)).collect()
            };
            for focused in ALL {
                let cx = test_host::open(cx, viewport, 1.0, move || specimen(Some(focused)));
                let now: Vec<_> = NAMES.iter().map(|n| test_host::bounds(cx, n)).collect();
                assert_eq!(now, rest, "{focused:?}");
            }
            // Sizes on the grid, at rem 16: a button is at least 10 rem wide and 3.25 rem tall
            // (52 px on the Deck's panel: a comfortable touch target too); rows fill their column.
            let [
                tile,
                button,
                stepper,
                toggle,
                choice,
                off,
                no_toggle,
                no_stepper,
                no_choice,
                ..,
            ] = rest[..]
            else {
                panic!("the widgets");
            };
            // An unavailable row is laid out exactly like an available one.
            for row in [off, no_toggle, no_stepper, no_choice] {
                assert_eq!(row.size, toggle.size);
            }
            assert!(button.size.width >= px(160.));
            assert_eq!(button.size.height, px(52.));
            assert!(tile.size.height > button.size.height);
            for row in [stepper, toggle, choice] {
                assert_eq!(row.size.width, px(40. * 16. - 2. * 32.));
            }
            assert!(stepper.size.height > toggle.size.height, "help adds a line");
            assert_eq!(toggle.size.height, px(64.));
            assert_eq!(choice.size.height, px(64.));
        });
    }

    /// The working tile with four-digit counts, in both languages and at the narrowest width a
    /// working tile gets: the label and the step each stay on one line, the step
    /// is whole, and the label is not cut.
    #[test]
    fn progress_label_and_step_each_fit_one_line() {
        use crate::i18n::{Lang, progress_line_label_only, progress_step};
        use pgl_core::{Phase, Progress};
        test_host::run(|cx| {
            // Real asset counts run to four digits; nines and eights are the widest.
            let longest = Progress {
                phase: Phase::Assets,
                done: 9888,
                total: 9999,
                bytes: 0,
            };
            for lang in [Lang::Pl, Lang::En] {
                let label = progress_line_label_only(lang, &longest);
                let step = progress_step(lang, &longest);
                assert!(!step.contains(' '), "{step:?} can break");
                let (shown_label, shown_step) = (label.clone(), step.clone());
                let cx = test_host::open(cx, size(px(1280.), px(800.)), 1.0, move || {
                    let free = |name: &'static str, text: String| {
                        div()
                            .debug_selector(move || name.into())
                            .flex_none()
                            .whitespace_nowrap()
                            .child(text)
                    };
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .text(theme::BODY)
                        .font_family(theme::FONT_FAMILY)
                        .child(
                            working(WORKING, true, &label, &step, 1.0)
                                .w(rems(TILE_PROGRESS_MIN_REM)),
                        )
                        .child(free("free-label", label.clone()))
                        .child(free("free-step", step.clone()))
                        .into_any_element()
                });
                let line = px(theme::BODY.size * theme::BODY.line * 16.);
                let label = test_host::bounds(cx, "working-0-label");
                let step = test_host::bounds(cx, "working-0-step");
                let what = format!("{lang:?}: {shown_label:?} / {shown_step:?}");
                assert_eq!(label.size.height, line, "{what}");
                assert_eq!(step.size.height, line, "{what}");
                assert_eq!(label.top(), step.top(), "{what}");
                assert!(label.right() < step.left(), "{what}");
                // Each part is as wide as its text wants: nothing cut, nothing wrapped.
                let free_label = test_host::bounds(cx, "free-label").size.width;
                let free_step = test_host::bounds(cx, "free-step").size.width;
                assert!(label.size.width >= free_label, "{what}: label is cut");
                // And a clear rem between the text's end and the step (the reviewer measured
                // the tightest pair at 58 px on the Deck with three-digit counts): narrower
                // than this width, the label ends in an ellipsis, never in the step.
                let clear = (step.left() - label.left() - free_label).as_f32() / 16.0;
                assert!(
                    clear >= 1.0,
                    "{what}: {clear} rem between the text and the step"
                );
                assert!(
                    step.size.width >= free_step - px(0.5),
                    "{what}: step is cut"
                );
            }
        });
    }

    /// A notice keeps its icon on the first line and wraps its text inside its own width.
    /// A button that does nothing now is drawn so: no hand, the quiet outline at rest and,
    /// under the focus, the neutral ring, never the focus colour (which invites a press).
    #[test]
    fn an_inert_button_invites_no_press() {
        use gpui::{CursorStyle, Hsla};
        for focused in [false, true] {
            let mut live = button(BUTTON, focused, "Konto");
            let mut inert = button_inert(BUTTON, focused, "Konto");
            assert_eq!(live.style().mouse_cursor, Some(CursorStyle::PointingHand));
            assert_eq!(inert.style().mouse_cursor, Some(CursorStyle::Arrow));
            let outline = if focused {
                theme::FOCUS_INERT
            } else {
                theme::LINE
            };
            assert_eq!(inert.style().border_color, Some(Hsla::from(rgb(outline))));
            assert_ne!(
                inert.style().border_color,
                Some(Hsla::from(rgb(theme::BRAND_HI)))
            );
            assert_ne!(inert.style().border_color, live.style().border_color);
            assert_eq!(
                inert.style().text.color,
                Some(Hsla::from(rgb(theme::DIMMED)))
            );
        }
    }

    #[test]
    fn notice_wraps_inside_its_width() {
        use crate::i18n::{Lang, Str, t};
        test_host::run(|cx| {
            for (kind, text) in [
                (Notice::Error, Str::ErrNetworkSignIn),
                (Notice::Warning, Str::WarnOptionLeftOut),
                (Notice::Info, Str::Back),
            ] {
                let cx = test_host::open(cx, size(px(1280.), px(800.)), 1.0, move || {
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .font_family(theme::FONT_FAMILY)
                        .child(
                            notice(kind, t(Lang::Pl, text))
                                .debug_selector(|| "notice".into())
                                .w(rems(32.)),
                        )
                        .into_any_element()
                });
                let b = test_host::bounds(cx, "notice");
                assert_eq!(b.size.width, px(32. * 16.));
                // Its padding (0.75 rem above and below) and outline off, in body lines.
                let lines = (b.size.height.as_f32() - 2. * 12. - 4.) / 28.;
                assert!(
                    (lines - lines.round()).abs() < 0.05,
                    "{kind:?}: {lines} lines"
                );
                match text {
                    Str::ErrNetworkSignIn => assert!(lines.round() >= 3.0, "{lines}"),
                    // (At Home's 38 rem the warning is two lines: the shell's own test.)
                    Str::WarnOptionLeftOut => assert!(lines.round() <= 3.0, "{lines}"),
                    _ => assert!(lines.round() <= 1.0, "{lines}"),
                }
            }
        });
    }

    /// Every button label there is stays on one line, in both languages.
    #[test]
    fn button_labels_fit_on_one_line() {
        use crate::backend::NextStep;
        use crate::i18n::{Lang, Str, next_step_label, t};
        test_host::run(|cx| {
            let steps = [
                NextStep::Retry,
                NextStep::SignIn,
                NextStep::NewCode,
                NextStep::OpenAdvanced,
                NextStep::Back,
            ];
            let labels: Vec<&'static str> = [Lang::Pl, Lang::En]
                .into_iter()
                .flat_map(|lang| {
                    steps
                        .into_iter()
                        .map(next_step_label)
                        .chain([Str::Play, Str::RestoreDefault, Str::Select])
                        .map(move |s| t(lang, s))
                })
                .collect();
            let count = labels.len();
            let cx =
                test_host::open(cx, size(px(1280.), px(800.)), 1.0, move || {
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .font_family(theme::FONT_FAMILY)
                        .children(labels.iter().enumerate().map(|(i, label)| {
                            button(FocusId::at("label", i as u32), false, *label)
                        }))
                        .into_any_element()
                });
            for i in 0..count {
                let b = cx.debug_bounds(Box::leak(format!("label-{i}").into_boxed_str()));
                let b = b.unwrap_or_else(|| panic!("label-{i} was not drawn"));
                assert_eq!(b.size.height, px(52.), "label {i}");
                // The widest (Otwórz Zaawansowane) is well inside half a column of the grid.
                assert!(b.size.width < px(30. * 16.), "label {i}: {b:?}");
            }
        });
    }

    /// A waiting bar shows a piece of the fill inside the track, never an empty track.
    #[test]
    fn a_waiting_bar_is_never_empty() {
        test_host::run(|cx| {
            for still in [true, false] {
                let cx = test_host::open(cx, size(px(1280.), px(800.)), 1.0, move || {
                    div()
                        .w(px(400.))
                        .child(progress_waiting(still))
                        .into_any_element()
                });
                let track = test_host::bounds(cx, PROGRESS_TRACK);
                let piece = test_host::bounds(cx, PROGRESS_WAIT);
                assert_eq!(track.size, size(px(400.), px(8.)));
                assert_eq!(piece.size, size(px(120.), px(8.)), "still {still}");
                assert!(piece.left() >= track.left() && piece.right() <= track.right());
                if still {
                    assert_eq!(piece.left() - track.left(), px(140.));
                }
                assert!(cx.debug_bounds(PROGRESS_FILL).is_none());
            }
        });
    }

    /// A focused item's ring is thicker than a resting outline: the ring's inner part lies
    /// just inside the reserved border (so it adds to it, and nothing moves), and a resting
    /// item has none. At rem 16 the border is 4 px, the ring 6 px.
    #[test]
    fn the_focus_ring_is_thicker_than_a_resting_outline() {
        test_host::run(|cx| {
            let viewport = size(px(1280.), px(800.));
            for focused in [false, true] {
                let cx = test_host::open(cx, viewport, 1.0, move || {
                    div()
                        .p(px(40.))
                        .child(button(BUTTON, focused, "Wstecz"))
                        .into_any_element()
                });
                let outer = test_host::bounds(cx, "button-0");
                let ring = cx.debug_bounds(FOCUS_RING);
                if !focused {
                    assert!(ring.is_none());
                    continue;
                }
                let ring = ring.expect("a focused button draws its ring");
                let border = theme::focus_border().0 * 16.0;
                assert_eq!(ring.origin.x - outer.origin.x, px(border));
                assert_eq!(ring.size.width, outer.size.width - px(2.0 * border));
                assert_eq!(theme::focus_ring().0 * 16.0, 6.0);
                assert!(theme::focus_ring().0 * 16.0 >= 1.5 * border);
            }
        });
    }

    #[test]
    fn progress_fills_by_fraction() {
        test_host::run(|cx| {
            let viewport = size(px(1280.), px(800.));
            for (fraction, width) in [
                (0.0, 0.),
                (0.5, 200.),
                (1.0, 400.),
                (7.0, 400.),
                (f32::NAN, 0.),
            ] {
                let cx = test_host::open(cx, viewport, 1.0, move || {
                    div()
                        .w(px(400.))
                        .child(progress(fraction).debug_selector(|| "bar".into()))
                        .into_any_element()
                });
                assert_eq!(test_host::bounds(cx, "bar").size, size(px(400.), px(8.)));
                assert_eq!(test_host::bounds(cx, "progress-fill").size.width, px(width));
            }
        });
    }

    /// The support icons: only those a version has, each in its own column of the list, 1.25 rem square (20 px on
    /// the Deck, the grid they are drawn on), named in the row's accessible name.
    #[test]
    fn a_version_row_shows_only_its_support_icons_in_columns() {
        let names = || -> [SharedString; 3] { ["Pad".into(), "Split".into(), "LAN".into()] };
        let marks = Marks::new(true, false, true, names());
        assert_eq!(marks.names(), ["Pad", "LAN"]);
        test_host::run(move |cx| {
            let cx = test_host::open(cx, size(px(1280.), px(800.)), 1.0, move || {
                div()
                    .w(rems(60.))
                    .flex()
                    .flex_col()
                    .child(item(
                        FocusId::at("ver", 0),
                        false,
                        RowText::new("1.12.2").marks(Marks::new(true, false, true, names())),
                        Some("obecna".into()),
                    ))
                    .child(item(
                        FocusId::at("ver", 1),
                        true,
                        RowText::new("26.3").marks(Marks::new(true, true, true, names())),
                        None,
                    ))
                    .child(item(
                        FocusId::at("ver", 2),
                        false,
                        RowText::new("13w47a").marks(Marks::new(false, false, false, names())),
                        None,
                    ))
                    .into_any_element()
            });
            let at = |cx: &mut gpui::VisualTestContext, row: u32, kind: &str| {
                let s: &'static str = Box::leak(format!("ver-{row}-mark-{kind}").into_boxed_str());
                test_host::try_bounds(cx, s)
            };
            assert!(
                at(cx, 0, "split").is_none(),
                "1.12.2 has no split: no icon, not a grey one"
            );
            assert!(at(cx, 2, "pad").is_none() && at(cx, 2, "lan").is_none());
            for kind in MARK_KINDS {
                let b = at(cx, 1, kind).unwrap_or_else(|| panic!("26.3 lacks {kind}"));
                assert_eq!(b.size.width, px(20.), "{kind}");
                assert_eq!(b.size.height, px(20.), "{kind}");
            }
            // The columns line up whatever the row's value says („obecna” or nothing).
            for kind in ["pad", "lan"] {
                assert_eq!(
                    at(cx, 0, kind).unwrap().left(),
                    at(cx, 1, kind).unwrap().left(),
                    "{kind}"
                );
            }
        });
    }
}
