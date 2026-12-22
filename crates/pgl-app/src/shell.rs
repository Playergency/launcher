//! The launcher's one view: it draws [`AppState`] and feeds it every input.
//!
//! The pad thread, the keyboard (GPUI actions), the mouse and the backend's events all end in
//! [`Shell::dispatch`], which runs the pure reducer and sends the commands it returns. Nothing
//! here decides what an input means; that is `state`'s job, so pad, keyboard and mouse cannot
//! drift apart.
//!
//! GPUI's own focus stays on the root element for the window's whole life (re-taken on every
//! frame if something stole it); which item is "focused" is the state's [`FocusId`], drawn by
//! the widgets.

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, Pixels, Render, RenderImage, ScrollEvent, ScrollHandle,
    SharedString, Size, Stateful, StatefulInteractiveElement as _, Styled as _, Window, actions,
    black, div, px, rems, rgb, size,
};
use pgl_core::{HostInfo, Layout};

use crate::backend::{Backend, BackendEvent, Cmd};
use crate::diag::{self, DiagFacts, FrameStats};
use crate::focus::FocusId;
use crate::i18n::{self, Lang, Str, t};
use crate::input::{Dir, NavInput, PadEvent};
use crate::signals::Shutdown;
use crate::state::{AppState, GRID_COLS, GRID_ROWS, Modal, Msg, Screen, Stopped, ToastKind, ids};
use crate::theme::{self, TextStyleExt as _, Tone, space};
use crate::ui::screens::{about, account, advanced, diagnostics, home, login, settings, steam};
use crate::ui::widgets::{self, Icon, Notice, OnClick, OptionClicks, RowText};
use crate::ui::{brand, chrome};

actions!(
    pgl,
    [
        NavUp, NavDown, NavLeft, NavRight, Accept, Back, PrevTab, NextTab, Options, TabNext,
        TabPrev, JumpFirst, JumpLast
    ]
);

mod library_ui;
mod osk_ui;
pub mod pad_ui;
mod split_ui;

/// Key context of the launcher's bindings.
pub const KEY_CONTEXT: &str = "Launcher";

/// The least width of Home's Konto, Ustawienia and Wyjdź, in quarter-rems (other buttons: 40).
const HOME_BUTTON_MIN: u8 = 32;

/// Debug selectors of the parts drawn over a screen.
pub const MODAL: &str = "shell-modal";
/// The dimmed page behind an open message.
pub const SCRIM: &str = "shell-scrim";
/// The hints' line under „Wybierz wersję”'s panel, in rem (the panel stands above it).
const VERSION_PICK_HINTS_REM: f32 = 2.5;
/// The debug selectors of the update dialog's notes (the scrolled part) and of one line of them.
pub const UPDATE_NOTES: &str = "update-notes";
pub const UPDATE_NOTE: &str = "update-note";
/// How much of the notes' window one Up or Down moves them by.
const NOTES_STEP: f32 = 0.6;
/// The window height, in rem, under which a dialog gives up its usual room (`Shell::cramped`): 640×360 at scale 1
/// is under 26, 800×480 over 34.
const CRAMPED_ROWS_REM: f32 = 30.0;
/// From how many characters an update's notes take the wide dialog.
const NOTES_WIDE_FROM: usize = 240;
/// „Wybierz wersję”'s list inside its panel.
pub const VERSION_PICK_LIST: &str = "version-pick-list";
/// „Wybierz wersję”'s Anuluj under the list (audit item 22): for the mouse and touch, as B or Esc; not a focus item
/// (B and Esc are one press from any row, and the bar says so).
pub const VERSION_PICK_CANCEL: FocusId = FocusId::new("version-pick-cancel");
/// What the pad buttons do in the open message, drawn over the dimmed page.
pub const MODAL_HINTS: &str = "shell-modal-hints";
/// A card's menu: the hairline over its last line (with „Anuluj” and the item that removes the game).
pub const CARD_MENU_RULE: &str = "card-menu-rule";
/// How dark the page goes under a message.
pub const SCRIM_OPACITY: f32 = 0.88;
pub const TOAST: &str = "shell-toast";
/// How many pad events the diagnostics screen lists while its notice stands under them.
const DIAG_EVENTS_WITH_STATUS: usize = 6;
/// The line of the diagnostics screen that says what its last action did.
pub const DIAG_STATUS: &str = "shell-diag-status";
/// Aktualizacje's line of what the updater last said.
pub const UPDATE_STATUS: &str = "shell-update-status";

/// The words of an update mode.
fn update_mode_label(mode: pgl_update::Mode) -> Str {
    match mode {
        pgl_update::Mode::Ask => Str::UpdateModeAsk,
        pgl_update::Mode::Auto => Str::UpdateModeAuto,
        pgl_update::Mode::Manual => Str::UpdateModeManual,
    }
}
/// The lines of the game log's view.
pub const GAME_LOG: &str = "shell-game-log";
/// The cause line over a crash file's lines (Zaawansowane's „Dzienniki i awarie”).
pub const LOG_CAUSE: &str = "shell-log-cause";
/// What the game log's view has besides its lines, in rem: the way back's row, the
/// position line under the lines and the gaps between them.
const LOG_VIEW_AROUND_REM: f32 = 7.0;
/// The least width of the game log's caption beside its buttons, in rem; with less it goes under them.
const LOG_CAPTION_MIN_REM: f32 = 16.0;
/// The card of the screen shown when the launcher cannot run.
pub const BUSY: &str = "shell-busy";
/// The card of the first start's setup's step.
pub const FIRST_START_CARD: &str = "shell-first-start";
/// The first start's setup's column, in rem: as wide as the sign-in's code beside its QR code (its account step shows
/// it), so the steps' cards and answers stand alike and the four answers of the Steam step fit one line.
const FIRST_START_REM: f32 = login::CODE_REM;
/// The header's room (rem, the window less the badge) from which the setup's title stands whole beside its step:
/// „Pierwsze uruchomienie” is about 20 rem in the title's letters, "First start" 11, and the mark, the step, the dots
/// and the margins take 23 more.
fn first_start_header_rem(lang: Lang) -> f32 {
    match lang {
        Lang::Pl => 44.0,
        Lang::En => 35.0,
    }
}

/// How often the clock ticks while something on screen needs it.
const TICK: Duration = Duration::from_secs(1);
/// Idle CPU is measured over this long.
const CPU_WINDOW: Duration = Duration::from_secs(10);
/// The width of a column of rows or buttons, in rem: comfortable to read, and narrow enough to
/// leave the grid's right third free.
const COLUMN_REM: f32 = 44.0;

/// Arrows move, Enter and Space accept, Escape and Backspace go back: the same as the pad.
/// In a text field Up, Down, Enter, Escape and Page Up/Down keep their work; the rest goes to
/// the field (`Shell::on_key`).
pub fn bind_keys(cx: &mut App) {
    let ctx = Some(KEY_CONTEXT);
    let off_field = Some("Launcher && !field");
    cx.bind_keys([
        KeyBinding::new("up", NavUp, ctx),
        // Tab and Shift+Tab: the next or the previous item in reading order, also out of a text field (audit item 1).
        KeyBinding::new("tab", TabNext, ctx),
        KeyBinding::new("shift-tab", TabPrev, ctx),
        // Home and End outside a text field: the first or the last row, the log's ends (audit items 9, 31).
        KeyBinding::new("home", JumpFirst, off_field),
        KeyBinding::new("end", JumpLast, off_field),
        KeyBinding::new("down", NavDown, ctx),
        KeyBinding::new("left", NavLeft, off_field),
        KeyBinding::new("right", NavRight, off_field),
        KeyBinding::new("enter", Accept, ctx),
        KeyBinding::new("space", Accept, off_field),
        KeyBinding::new("escape", Back, ctx),
        KeyBinding::new("backspace", Back, off_field),
        // LB and RB: the tabs of a screen that has them. Q and E are what the key caps show
        // (`input::glyph_label`); Page Up and Page Down do the same, also in a text field,
        // where Q and E are letters.
        KeyBinding::new("q", PrevTab, off_field),
        // A card's menu (notes 16, 19), as Y on the pad.
        KeyBinding::new("delete", Options, off_field),
        KeyBinding::new("e", NextTab, off_field),
        KeyBinding::new("pageup", PrevTab, ctx),
        KeyBinding::new("pagedown", NextTab, ctx),
    ]);
}

/// What the shell needs from the start-up code besides the state and the backend.
pub struct ShellInit {
    pub host: HostInfo,
    /// Where the diagnostics report is written (the data folder the backend works in).
    pub layout: Layout,
    /// The display server the environment asks for (`backend_name`).
    pub display: &'static str,
    /// What GPUI reports (`App::compositor_name`).
    pub compositor: &'static str,
    /// Whether the embedded font is really in use.
    pub font: theme::FontStatus,
    /// Set by the backend while a game has the screen: the pad thread sends no navigation (whichever window is
    /// active), and the keyboard is ignored unless the launcher's window is the active one.
    pub pad_paused: Arc<AtomicBool>,
    /// Kept by the shell: whether its window is the active one (for the `game input:` log lines; the keyboard's
    /// gate reads the window itself).
    pub window_active: Arc<AtomicBool>,
    /// Set while the diagnostics screen is open: the pad thread also sends raw events.
    pub raw_pad: Arc<AtomicBool>,
    /// Set while the on-screen keyboard is open: the pad thread sends its controls
    /// (`PadEvent::Osk`) with its repeat timings instead of navigation.
    pub osk_pad: Arc<AtomicBool>,
    /// Stops the backend and waits for it; run off the UI thread before quitting.
    pub shutdown: Shutdown,
    /// The shell screens' services; `None`: the samples (tests, shots, a demo).
    pub library: Option<crate::library::Services>,
    /// The updates worker (`crate::update`); `None` in a demo, the dev build, tests and shots.
    pub updates: Option<crate::update::Handle>,
    /// Discord Rich Presence (`crate::discord`); `None` where the updates worker is (a demo, the dev build, a
    /// scenario, tests and shots): those never reach the player's Discord.
    pub discord: Option<crate::discord::Handle>,
}

/// The debug selector of the body's scroll area (the any-size net).
pub const BODY_NET: &str = "body-net";
/// "Więcej poniżej" at the body's bottom edge while the body scrolls on below.
pub const BODY_MORE: &str = "body-more";
/// How long the hint bar keeps A after the pointer left the item it focused (`Shell::pointer_left_at`).
const HINT_SETTLE: std::time::Duration = std::time::Duration::from_millis(300);

/// Whether a scroll area at `offset` (0 at the top, negative further down) with `max` to scroll still has content
/// below. The offset is read as the area will be drawn: GPUI moves it by the whole wheel step at once and clamps it
/// to the content only at the next layout, so a wheel turned up at the top (or over a page that does not scroll)
/// hands the render a positive offset, which once read as „Więcej poniżej” and stayed until the next redraw.
fn more_below(offset: f32, max: f32) -> bool {
    let max = max.max(0.0);
    max + offset.clamp(-max, 0.0) > 1.0
}
/// The narrowest body every screen is laid out for, in rem: the smallest window's (`theme::MIN_WINDOW_LOGICAL`, 640
/// px, at the smallest rem, 14 px) less the safe margins and the scrollbar's strip (a body that scrolls down at 640 px
/// must not scroll sideways too). Narrower, the body scrolls sideways.
pub const BODY_MIN_WIDE_REM: f32 = 640.0 / 14.0 - 2.0 * theme::SAFE_X - SCROLL_STRIP_REM;
/// The height of the body's „Więcej poniżej” cue, in rem (a caption line and its breath): the reveal keeps the focus
/// above it.
const MORE_CUE_REM: f32 = 1.5;
/// The strip the body's scrollbar stands in, in rem (`fit_body`).
const SCROLL_STRIP_REM: f32 = 1.25;
/// The lowest body a list screen is laid out in, in rem (its list scrolls by itself below that).
pub const BODY_MIN_HIGH_REM: f32 = 16.0;
/// The lowest body Biblioteka is laid out in, in rem: one whole row of tiles under its heading (the page scrolls as one
/// list, Polecamy included).
pub const LIBRARY_MIN_HIGH_REM: f32 = 18.0;
/// O launcherze's column (the name, the author, the licences, the disclaimer and Wstecz), centred in the body: the
/// lowest body it is laid out in, in rem (the disclaimer wraps to more lines in a narrow window).
pub const ABOUT_MIN_HIGH_REM: f32 = 32.0;
/// Aktualizacje: its choices, the status and the buttons, in rem.
pub const UPDATES_MIN_HIGH_REM: f32 = 20.0;

/// The launcher's window content.
pub struct Shell {
    state: AppState,
    backend: Rc<dyn Backend>,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    /// The body's own scroll (the any-size net, `fit_body`): a window too small for a screen's layout scrolls it
    /// instead of cutting anything off.
    body_scroll: ScrollHandle,
    /// „Wybierz wersję”'s list (a modal's own scroll).
    pick_scroll: ScrollHandle,
    /// The open dialog's text: the update dialog's notes, any other dialog's lines (one dialog at a time; Up and
    /// Down move it, `AppState::notes_step`).
    notes_scroll: ScrollHandle,
    /// Frames still to draw after a dialog opened: its scrollbar and its „Przewiń” hint read the text's size as the
    /// frame before laid it out, and a screen that is not animated draws no second frame by itself.
    notes_frames: Rc<std::cell::Cell<u8>>,
    /// Where the focused item and the body's visible box were drawn last frame, and whether the body is still to be
    /// scrolled to show the focus (frames left: a list's own scroll moves its row first).
    focus_mark: Rc<std::cell::Cell<Option<gpui::Bounds<Pixels>>>>,
    body_mark: Rc<std::cell::Cell<Option<gpui::Bounds<Pixels>>>>,
    reveal_due: Rc<std::cell::Cell<u8>>,
    /// Whether the focus is in the screen's scrolled list (`scroll`): an entry taller than the list's strip (its buttons
    /// over more lines in a narrow window) is scrolled within it until the focused button shows.
    focus_in_list: Rc<std::cell::Cell<bool>>,
    /// Whether the focus is on the page's last focus row: the list then goes to its very end, so what is drawn under
    /// that row (lines no focus goes to) is shown too.
    focus_last: Rc<std::cell::Cell<bool>>,
    /// Whether a library list tracking `scroll` was drawn this frame ([`Shell::list_mark`]): `scroll`'s strip is
    /// stale otherwise (the last screen's).
    list_drawn: Rc<std::cell::Cell<bool>>,
    /// Where the list of Zaawansowane stands (it shows whole rows, not a scrolled strip).
    advanced_list: Rc<advanced::ListView>,
    init: ShellInit,
    frames: FrameStats,
    last_frame: Option<Instant>,
    cpu_samples: VecDeque<(Instant, (u64, u64))>,
    cpu_idle: Option<f32>,
    viewport: Size<Pixels>,
    scale_factor: f32,
    /// The window's size and rem at the last frame: when either changes, a list's scroll
    /// position (kept in pixels) no longer shows what it showed.
    laid_out: Option<(Size<Pixels>, f32)>,
    /// The castle on Home, enlarged for this window: the whole number it was enlarged by and
    /// the picture. Made again only when that number changes.
    art: Option<(u32, Arc<RenderImage>)>,
    /// The one-second clock runs (only while the state needs it).
    ticking: bool,
    /// Where the pointer was last seen over the window: a move to another place is the mouse
    /// in use (`Msg::PointerMoved`).
    pointer: Option<gpui::Point<Pixels>>,
    /// The item under the pointer, by the hover events: a real move after the keys put the pointer to rest focuses it
    /// (GPUI reports a hover only on entering an item, so the one under a resting pointer is replayed; audit item 4).
    hovered: Option<FocusId>,
    /// When the pointer last left the item it focused: the hint bar keeps that item's A for [`HINT_SETTLE`], so a
    /// mouse swept across a row (through the gaps between its buttons) does not flicker Enter / Nawigacja.
    pointer_left_at: Option<Instant>,
    /// The wheel's travel over the packs slider not yet turned into a step (audit item 11).
    slider_wheel: f32,
    /// The mouse moved the page itself (the wheel, a touchpad, the scrollbar, or the pointer moved the focus): the
    /// page stays where it was put, as a web page does, and nothing scrolls it to the focus (else a
    /// clock tick or the row the pointer left pulled the Library back from its end). The keys and the pad take it back ([`Shell::follows_keys`]).
    page_free: Rc<std::cell::Cell<bool>>,
    /// The first card Home's packs slider shows, kept between frames: the pointer hovering a card never slides it.
    slider_first: Rc<std::cell::Cell<Option<usize>>>,
    /// The slider is to bring its current card in on its next frame (a key, the pad, an arrow or the wheel moved it).
    slider_follow: Rc<std::cell::Cell<bool>>,
    /// The skin preview's picture and what it shows: drawn again only when that changes.
    skin_picture: Option<(crate::library::skin3d::PictureKey, Arc<RenderImage>)>,
    /// Mody's search icons as GPU pictures, by address (made when first drawn).
    icon_images: std::cell::RefCell<std::collections::HashMap<String, Arc<RenderImage>>>,
    /// The packs' clips on their cards (`crate::video`).
    clips: std::cell::RefCell<crate::video::Clips>,
    /// How long the last skin picture took to draw (CPU), and the most it took.
    skin_draw: (Duration, Duration),
    /// The skin preview's frame clock runs (only while Skórka is open).
    skin_frames: bool,
    /// Where a drag of the skin preview was last seen (the left button held on it).
    skin_drag: Option<gpui::Point<Pixels>>,
    /// Shutting down; the window is about to go.
    closing: bool,
    /// The first frame was drawn (the updates worker was told the shell is up).
    drawn: bool,
    /// What the last start command started (`crate::discord::Started`), until its game starts; then the game that
    /// runs and when it started (Unix milliseconds), until it exits: what Discord shows.
    presence_next: Option<crate::discord::Started>,
    presence_game: Option<(crate::discord::Started, u64)>,
    /// The screen, Home's tab and the focus drawn last, and whether the mouse moved the focus since: a new screen
    /// starts its body from the top, and a focus that changed other than by the mouse (a key, the pad, a backend
    /// event, the rig's scenario switch) is brought into view, whichever path changed it.
    last_view: Option<(Screen, crate::state::HomeTab, FocusId)>,
    pointer_focus: bool,
    /// The test rig's state probe (`PGL_RIG_STATE`); `None` everywhere else.
    rig: Option<crate::rig_probe::Hook>,
    /// What the shell screens of the features to come read (sample data today).
    library: crate::library::Services,
    /// The scale layout tests pretend the window has (the test platform's own is fixed).
    #[cfg(test)]
    scale_override: Option<f32>,
}

impl Shell {
    /// Builds the view, takes GPUI's focus and asks the backend where things stand. Starts no
    /// thread (see `drain_*`), so tests can build it without udev or a backend thread.
    pub fn new(
        state: AppState,
        backend: Rc<dyn Backend>,
        init: ShellInit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        home::forget_column_high();
        backend.send(Cmd::Refresh);
        let active = window.is_window_active();
        init.window_active.store(active, Ordering::SeqCst);
        cx.observe_window_activation(window, |shell: &mut Self, window, cx| {
            let active = window.is_window_active();
            let was = shell.init.window_active.swap(active, Ordering::SeqCst);
            if was != active && shell.state.game_running {
                shell.game_input_log(&format!("launcher window active={active}"));
            }
            shell.dispatch(Msg::WindowActive { active }, window, cx);
            // The clips stop and start with the window's focus: a frame to do it in.
            cx.notify();
        })
        .detach();
        let library = (init.library.clone()).unwrap_or_else(crate::library::Services::fake);
        // The packs' clips come from the launcher's own media folder (video::media_dir), only with the real services: tests, shots and a demo keep
        // today's cards.
        let clip_dir = (init.library.is_some()).then(|| init.layout.clone());
        let mut shell = Self {
            state,
            backend,
            focus_handle,
            scroll: ScrollHandle::new(),
            body_scroll: ScrollHandle::new(),
            pick_scroll: ScrollHandle::new(),
            notes_scroll: ScrollHandle::new(),
            notes_frames: Rc::new(std::cell::Cell::new(2)),
            focus_mark: Rc::default(),
            body_mark: Rc::default(),
            reveal_due: Rc::default(),
            focus_in_list: Rc::default(),
            focus_last: Rc::default(),
            list_drawn: Rc::default(),
            advanced_list: Rc::default(),
            init,
            frames: FrameStats::default(),
            last_frame: None,
            cpu_samples: VecDeque::new(),
            cpu_idle: None,
            viewport: window.viewport_size(),
            scale_factor: window.scale_factor(),
            laid_out: None,
            art: None,
            ticking: false,
            pointer: None,
            hovered: None,
            pointer_left_at: None,
            slider_wheel: 0.0,
            page_free: Rc::default(),
            slider_first: Rc::default(),
            slider_follow: Rc::default(),
            skin_picture: None,
            icon_images: Default::default(),
            clips: std::cell::RefCell::new(crate::video::Clips::new(clip_dir)),
            skin_draw: (Duration::ZERO, Duration::ZERO),
            skin_frames: false,
            skin_drag: None,
            closing: false,
            drawn: false,
            presence_next: None,
            presence_game: None,
            last_view: None,
            pointer_focus: false,
            rig: crate::rig_probe::Hook::from_env(),
            library,
            #[cfg(test)]
            scale_override: None,
        };
        shell.state.library.open_folders = shell.library.worlds.can_open_folders();
        shell.state.library.import_dirs = shell.library.import_dirs.clone();
        // Home's tile shows the chosen skin from the start, and our server goes on the game's
        // list (once per game folder) before any Play. (A launcher that opens elsewhere – a
        // scenario, a shot – puts it there when Serwery opens.)
        if shell.state.screen() == Screen::Home {
            shell.state.library.ask_skins();
            shell.state.library.seed_servers();
            // Home's tile names the instance it starts; the Library's chooser steps through them.
            shell.state.library.ask_instances();
            // Signed out, Home's slider shows every ready pack too.
            shell.state.library.ask_packs();
            // A game's Modrinth pack may have a newer version (its card offers it).
            shell.state.library.ask_pack_updates();
        }
        // A launcher that opens on a screen with its focus further down a list (the start-up
        // choice, a shot of one state) shows that row from its first frame.
        shell.keep_focus_in_view();
        shell.after_update(window, cx);
        shell
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Feeds the backend's events into the state until the channel closes.
    pub fn drain_backend(
        &mut self,
        events: async_channel::Receiver<BackendEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let fed = this.update_in(cx, |shell, window, cx| {
                    shell.dispatch(Msg::Backend(event), window, cx);
                });
                if fed.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Answers the signal thread's "about to end" (SIGTERM and the like): what Zaawansowane
    /// holds is handed to the backend, then the asker is told, so the shutdown that follows
    /// applies the save before it ends.
    pub fn drain_terminations(
        &mut self,
        asks: async_channel::Receiver<std::sync::mpsc::SyncSender<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(done) = asks.recv().await {
                let fed = this.update_in(cx, |shell, window, cx| {
                    shell.dispatch(Msg::Terminating, window, cx);
                });
                let _ = done.try_send(());
                if fed.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Feeds the pad thread's events into the state until the channel closes.
    pub fn drain_pads(
        &mut self,
        pads: async_channel::Receiver<PadEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = pads.recv().await {
                let fed = this.update_in(cx, |shell, window, cx| {
                    shell.dispatch(Msg::Pad(event), window, cx);
                });
                if fed.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// One navigation input from the keyboard. While a game has the screen it is dropped, as
    /// the pad's is.
    pub fn on_input(&mut self, input: NavInput, window: &mut Window, cx: &mut Context<Self>) {
        let game = self.init.pad_paused.load(Ordering::SeqCst) || self.state.game_running;
        if !crate::input::keys_take_input(game, window.is_window_active()) {
            return;
        }
        self.dispatch(Msg::Nav(input), window, cx);
    }

    /// What a click on a hint does: its input, as the mouse ([`Msg::Hint`]; audit item 3).
    fn hint_click(&self, cx: &mut Context<Self>) -> chrome::HintClick {
        let shell = cx.entity().downgrade();
        Rc::new(move |input, window, cx| {
            shell
                .update(cx, |shell, cx| shell.dispatch(Msg::Hint(input), window, cx))
                .ok();
        })
    }

    /// Home or End, through the same gate as the other keys.
    pub fn on_jump(&mut self, end: bool, window: &mut Window, cx: &mut Context<Self>) {
        let game = self.init.pad_paused.load(Ordering::SeqCst) || self.state.game_running;
        if !crate::input::keys_take_input(game, window.is_window_active()) {
            return;
        }
        self.dispatch(Msg::Jump { end }, window, cx);
    }

    /// Tab or Shift+Tab, through the same gate as the other keys.
    pub fn on_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let game = self.init.pad_paused.load(Ordering::SeqCst) || self.state.game_running;
        if !crate::input::keys_take_input(game, window.is_window_active()) {
            return;
        }
        self.dispatch(Msg::TabStep { forward }, window, cx);
    }

    /// The window was asked to close (the title bar, the compositor). Refused while a game
    /// runs; otherwise the backend is shut down first and the app quits after it.
    pub fn close_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let game_running = self.backend.game_running();
        self.dispatch(Msg::CloseRequested { game_running }, window, cx);
    }

    /// A command to its place: the updates worker's to the worker (a restart is the shell's own: it quits,
    /// and `main` starts the new binary in this process's place), every other to the backend.
    fn send_cmd(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        if let Some(started) = crate::discord::Started::of(&cmd) {
            self.presence_next = Some(started);
        }
        let Cmd::Update(req) = cmd else {
            self.backend.send(cmd);
            return;
        };
        let Some(updates) = &self.init.updates else {
            return;
        };
        if req == crate::update::Request::Restart {
            if self.backend.game_running() || self.state.game_running {
                return;
            }
            if let Some(exe) = updates.restart_exe() {
                crate::update::request_restart(exe);
                self.quit(cx);
            }
            return;
        }
        updates.send(req);
    }

    /// Feeds the updates worker's events into the state until the channel closes.
    pub fn drain_updates(
        &mut self,
        events: async_channel::Receiver<crate::update::Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let fed = this.update_in(cx, |shell, window, cx| {
                    shell.dispatch(Msg::Update(event), window, cx);
                });
                if fed.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The one way anything changes the state.
    pub fn dispatch(&mut self, msg: Msg, window: &mut Window, cx: &mut Context<Self>) {
        let game_exited = matches!(msg, Msg::Backend(BackendEvent::GameExited { .. }));
        // Every pad the launcher takes or drops, for a check from outside (W7: the Big Picture run's DualShock 4 under
        // Steam Input reached the launcher and was dropped by its own filter; nothing in the log said so).
        if let (Some(rig), Msg::Pad(ev)) = (&self.rig, &msg)
            && !matches!(ev, PadEvent::Look(_) | PadEvent::Raw(_))
        {
            rig.pad(ev);
        }
        if let Msg::Pad(PadEvent::Connected(info, accepted)) = &msg {
            let word = if *accepted { "used" } else { "ignored" };
            diag::launcher_log_line(&self.init.layout, &format!("pad: {} {word}", info.label()));
        }
        // Nothing of the updates downloads or installs while a game runs.
        if let Some(updates) = &self.init.updates {
            match msg {
                Msg::Backend(BackendEvent::GameStarted) => updates.game_running(true),
                Msg::Backend(BackendEvent::GameExited { .. }) => updates.game_running(false),
                _ => {}
            }
        }
        // The mouse, and the skin preview turning: neither scrolls the list to the focus.
        let by_pointer = matches!(
            msg,
            Msg::Pointer { .. }
                | Msg::PointerLeft { .. }
                | Msg::Adjust { .. }
                | Msg::PointerMoved
                | Msg::SkinDrag { .. }
                | Msg::WindowActive { .. }
                | Msg::Pad(PadEvent::Look(_))
                | Msg::OskKey { .. }
                | Msg::ListEnd
        );
        if matches!(msg, Msg::Backend(BackendEvent::DeviceCode { .. })) {
            // The countdown is counted from the state's clock: it reads this moment when
            // the code comes in, not the last tick's (a clock held still stays where it is).
            self.state.update(Msg::Tick(Instant::now()));
        }
        // While a game runs, what reached the stop question and the stop is logged with where it came from: the game ended "by itself" while he crafted.
        let source = match &msg {
            Msg::Nav(_) | Msg::TabStep { .. } | Msg::Jump { .. } => Some("keyboard"),
            Msg::Pad(_) => Some("pad"),
            Msg::Pointer { .. } | Msg::Hint(_) => Some("mouse"),
            _ => None,
        };
        match &msg {
            Msg::Backend(BackendEvent::GameStarted) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                self.presence_game = self.presence_next.take().map(|s| (s, now));
            }
            Msg::Backend(BackendEvent::GameExited { .. }) => self.presence_game = None,
            _ => {}
        }
        if matches!(msg, Msg::Backend(BackendEvent::GameStarted)) {
            // The flag may be (wrongly) set from the start and never change: its value then is logged too.
            let active = self.init.window_active.load(Ordering::SeqCst);
            self.game_input_log(&format!("game started, launcher window active={active}"));
            // The pad thread's gate (`pad::spawn`), told once per game.
            self.game_input_log("pad ignored while the game runs");
        }
        if let Msg::Backend(BackendEvent::GameExited { code, .. }) = &msg {
            // When the launcher learnt the game's process had ended (its tile rests from here), for a check from
            // outside against the process itself (the tile once said ready seconds before a java was gone).
            let code = code.map_or_else(|| "none (a signal)".to_string(), |c| c.to_string());
            self.game_input_log(&format!("game exited, code {code}"));
        }
        let asked_before = matches!(self.state.modal(), Some(Modal::ConfirmStopGame));
        // The keys and the pad take the page back from the mouse: the focus is brought into view again. Their first
        // move after the wheel left the focused row out of view picks the nearest row in view instead (it does not
        // jump back to where the page was).
        let keys = Self::follows_keys(&msg);
        if keys {
            if let Some(dir) = Self::move_of(&msg)
                && self.page_free.get()
                && let Some(id) = self.nearest_in_view(dir)
            {
                self.page_free.set(false);
                self.state.focus_seen(id, &msg);
                self.keep_focus_in_view();
                self.after_update(window, cx);
                cx.notify();
                return;
            }
            self.page_free.set(false);
            self.slider_follow.set(true);
        }
        let pointer = matches!(
            msg,
            Msg::Pointer { .. } | Msg::PointerLeft { .. } | Msg::PointerMoved | Msg::Adjust { .. }
        );
        let osk_before = self.state.osk_open();
        let cmds = self.state.update(msg);
        // Only a pointer in use takes the page: rows sliding under a pointer parked while the keys walk (its hovers
        // are dropped then) leave the page to the keys.
        if pointer && self.state.pointer_live {
            self.page_free.set(true);
            // Zaawansowane's whole-row list stays where it is under the pointer too (it followed a hovered Wstecz to
            // its end).
            self.advanced_list.stay();
        }
        if !osk_before && self.state.osk_open() {
            // The on-screen keyboard opened (a tap on a field too): its field goes to the list's top (UI polish 14).
            self.page_free.set(false);
        }
        // The keyboards thread reads every keyboard and mouse only while the setup with several keyboards is open.
        #[cfg(target_os = "linux")]
        crate::input::kbm::OPEN.store(
            self.state.split_routes() && self.state.split_setup.as_ref().is_some_and(|s| s.seats()),
            Ordering::Relaxed,
        );
        for cmd in cmds {
            if matches!(cmd, Cmd::StopGame) {
                self.game_input_log(&format!("StopGame sent by {}", source.unwrap_or("other")));
            }
            self.send_cmd(cmd, cx);
        }
        if !asked_before && matches!(self.state.modal(), Some(Modal::ConfirmStopGame)) {
            self.game_input_log(&format!(
                "stop question opened by {}",
                source.unwrap_or("other")
            ));
        }
        if game_exited {
            // The game gave the screen back: take it.
            window.activate_window();
        }
        if self.state.screen() != Screen::Advanced {
            // Zaawansowane's list starts from its top whenever the screen is opened.
            self.advanced_list.reset();
        }
        if !by_pointer && self.state.modal().is_none() {
            // Not for the mouse: what it points at is in view already, and scrolling under a
            // resting pointer would move the focus again.
            self.keep_focus_in_view();
        }
        self.pointer_focus = by_pointer;
        self.show_presence();
        self.after_update(window, cx);
        cx.notify();
    }

    /// What Discord is to show after this update: the game that runs (or the launcher), nothing with „Status na
    /// Discordzie” off. The worker sends only a change.
    fn show_presence(&self) {
        let Some(discord) = &self.init.discord else {
            return;
        };
        discord.show(self.presence());
    }

    /// [`Self::show_presence`]'s activity.
    fn presence(&self) -> Option<pgl_core::discord::Activity> {
        let game = (self.presence_game.as_ref())
            .and_then(|(started, at)| crate::discord::game_of(&self.state, started, *at));
        crate::discord::wanted(&self.state, game.as_ref())
    }

    /// „Wgraj własną ikonę”: the desktop's file chooser for a picture (the portal, as for Importuj); its answer comes
    /// back as `Event::LogoPicked`, and a chooser that cannot open says why.
    fn pick_logo(&mut self, cx: &mut Context<Self>) {
        let lang = self.state.lang;
        let asked = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(lang, Str::LibIconUpload).into()),
        });
        cx.spawn(async move |this, cx| {
            let event = match asked.await {
                Ok(Ok(paths)) => {
                    crate::library::Event::LogoPicked(paths.and_then(|p| p.into_iter().next()))
                }
                Ok(Err(e)) => crate::library::Event::PickFailed(e.to_string()),
                Err(_) => crate::library::Event::LogoPicked(None),
            };
            let _ = this.update(cx, |shell, cx| {
                for cmd in shell.state.update(Msg::Library(event)) {
                    shell.send_cmd(cmd, cx);
                }
                shell.serve_library(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// „Dodaj plik moda”: the desktop's file chooser (the portal, as for Importuj); its answer comes back as
    /// `Event::ModFilePicked`, and a chooser that cannot open says why.
    fn pick_mod_file(&mut self, cx: &mut Context<Self>) {
        let lang = self.state.lang;
        let asked = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(lang, Str::LibAddModFile).into()),
        });
        cx.spawn(async move |this, cx| {
            let event = match asked.await {
                Ok(Ok(paths)) => {
                    crate::library::Event::ModFilePicked(paths.and_then(|p| p.into_iter().next()))
                }
                Ok(Err(e)) => crate::library::Event::PickFailed(e.to_string()),
                Err(_) => crate::library::Event::ModFilePicked(None),
            };
            let _ = this.update(cx, |shell, cx| {
                for cmd in shell.state.update(Msg::Library(event)) {
                    shell.send_cmd(cmd, cx);
                }
                shell.serve_library(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// „Importuj plik” / „Importuj folder”: the desktop's file chooser (the portal, so it works from the Flatpak
    /// too); its answer comes back as `Event::Picked`, and a chooser that cannot open says why.
    fn pick_import(&mut self, folder: bool, cx: &mut Context<Self>) {
        let lang = self.state.lang;
        let asked = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some(t(lang, Str::LibImport).into()),
        });
        cx.spawn(async move |this, cx| {
            let event = match asked.await {
                Ok(Ok(paths)) => {
                    crate::library::Event::Picked(paths.and_then(|p| p.into_iter().next()))
                }
                Ok(Err(e)) => crate::library::Event::PickFailed(e.to_string()),
                Err(_) => crate::library::Event::Picked(None),
            };
            let _ = this.update(cx, |shell, cx| {
                for cmd in shell.state.update(Msg::Library(event)) {
                    shell.send_cmd(cmd, cx);
                }
                shell.serve_library(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// One `game input:` line in `launcher.log`.
    fn game_input_log(&self, text: &str) {
        diag::launcher_log_line(&self.init.layout, &format!("game input: {text}"));
    }

    /// Whether `msg` is the keys or the pad moving about (they scroll the page to the focus, the mouse does not).
    fn follows_keys(msg: &Msg) -> bool {
        matches!(
            msg,
            Msg::Nav(_)
                | Msg::TabStep { .. }
                | Msg::Jump { .. }
                | Msg::Field(_)
                | Msg::Pad(PadEvent::Nav(_) | PadEvent::NavOf(..) | PadEvent::Osk(_))
        )
    }

    /// The direction of a key's or the pad's move.
    fn move_of(msg: &Msg) -> Option<Dir> {
        match msg {
            Msg::Nav(NavInput::Move(d))
            | Msg::Pad(PadEvent::Nav(NavInput::Move(d)) | PadEvent::NavOf(_, NavInput::Move(d))) => {
                Some(*d)
            }
            _ => None,
        }
    }

    /// Focus rows above the screen's scrolled list (`scroll`): the way back over the grid, Home's tab bar.
    fn rows_above_list(&self) -> usize {
        let home = self.state.screen() == Screen::Home;
        let tab = self.state.home_tab;
        usize::from(
            self.state.grid
                || (home
                    && tab != crate::state::HomeTab::Play
                    && tab != crate::state::HomeTab::Profile),
        )
    }

    /// After the mouse moved the page: when the focused row of the screen's scrolled list is not whole in view, the
    /// focus row nearest to it that is (the first whole one going down, the last going up). `None` when the focused
    /// row is in view, not in the list, or no list is drawn.
    fn nearest_in_view(&self, dir: Dir) -> Option<FocusId> {
        // Not while a game runs or the split setup routes the keys (the press is theirs), nor in a modal.
        if self.state.modal().is_some()
            || !self.list_drawn.get()
            || self.state.osk_open()
            || self.state.game_running
            || self.state.split_routes()
        {
            return None;
        }
        let root = self.state.focus.root();
        let above = self.rows_above_list();
        let at = root.row_of_current();
        let strip = self.scroll.bounds();
        let dy = self.scroll.offset().y;
        // Out of view: no part of the row in the strip (a row cut by the strip's edge, or taller than it, is moved
        // into view by the press as before).
        let seen = |i: usize| {
            self.scroll.bounds_for_item(i).map(|b| {
                b.bottom() + dy > strip.top() + px(0.5) && b.top() + dy < strip.bottom() - px(0.5)
            })
        };
        let whole = |i: usize| {
            self.scroll.bounds_for_item(i).map(|b| {
                b.top() + dy >= strip.top() - px(0.5) && b.bottom() + dy <= strip.bottom() + px(0.5)
            })
        };
        if strip.size.height <= px(0.) {
            return None;
        }
        // The focus over the list (Home's tabs): going down, into the first row in view; the list's first row in
        // view already is where the keys go anyway.
        let row = match at.checked_sub(above) {
            Some(row) => row,
            None if matches!(dir, Dir::Down) => 0,
            None => return None,
        };
        if seen(row)? {
            return None;
        }
        let rows = root.rows();
        let shown: Vec<usize> = (0..)
            .map_while(|i| whole(i).map(|w| (i, w)))
            .filter(|(i, w)| *w && i + above < rows.len())
            .map(|(i, _)| i)
            .collect();
        let pick = match dir {
            Dir::Up | Dir::Left => shown.last(),
            Dir::Down | Dir::Right => shown.first(),
        }?;
        rows[pick + above].first().copied()
    }

    /// Scrolls the screen's list so that its focused row is in view. (The grid's first focus
    /// row is its "Wstecz", which is not in the scrolled list.) Not while the mouse has the page
    /// (`page_free`): what the wheel, the scrollbar or the pointer put in view stays.
    fn keep_focus_in_view(&self) {
        if self.page_free.get() {
            return;
        }
        // Home's slider brings its focused card in too.
        self.slider_follow.set(true);
        let row = self.state.focus.root().row_of_current();
        let above = self.rows_above_list();
        // Biblioteka's Polecamy row is its list's first child: the whole page scrolls. While the on-screen keyboard
        // is up, its field goes to the list's top, so what the search finds shows under it above the keyboard
        // (UI polish item 14: the tabs and the field took the room and the results were under the keys).
        if self.state.osk_open() {
            self.scroll.scroll_to_top_of_item(row.saturating_sub(above));
        } else {
            self.scroll.scroll_to_item(row.saturating_sub(above));
        }
        self.focus_in_list.set(row >= above);
        self.focus_last
            .set(row + 1 == self.state.focus.root().rows().len());
        self.advanced_list.follow();
        // Then the body, when the window is too small for the screen: over the next frames (a list's own scroll
        // has moved its row by then).
        self.reveal_due.set(4);
    }

    /// The smallest body (rem) `screen` is laid out in: a body smaller than that scrolls (`fit_body`). Home's stage
    /// and the screens built like it need their column's height (`home::COLUMN_HIGH_REM`; a shorter body scrolls to
    /// its foot); a list scrolls by itself and needs only a few of its rows. Width: the smallest
    /// window's body (`theme::MIN_WINDOW_LOGICAL` at the smallest rem): every screen adapts its width down to it.
    fn body_min_rem(&self, screen: Screen) -> (f32, f32) {
        use crate::state::HomeTab;
        // Profil's card and its two buttons fit the plain minimum: its stage starts at the body's top when short.
        let stage = match screen {
            Screen::Home => self.state.home_tab == HomeTab::Play,
            Screen::Login | Screen::Account | Screen::Busy | Screen::FirstStart => true,
            _ => false,
        };
        // A page whose preview went under its list: the list's few rows and the whole preview.
        let stacked = match self.state.library_page() {
            Some(page) if self.beside_layout(page).2 => Some(page),
            _ => None,
        };
        // Biblioteka: one whole row of tiles under its heading (the page scrolls as one list, Polecamy too).
        let hub = screen == Screen::Home && self.state.home_tab == HomeTab::Library;
        // The stage's column as drawn (`home::column_high_px`), when it is taller than the body is laid out for:
        // Konto with more accounts, the sign-in code with its buttons, Steam's card with its buttons.
        let column = home::column_high_px() / self.rem();
        let at_least = |h: f32| if column > h + 0.25 { column } else { h };
        let h = if matches!(
            screen,
            Screen::FirstStart | Screen::Login | Screen::Account | Screen::Busy
        ) && column > 0.0
        {
            // Its own column and no more (it is not Home's): a window that holds it does not scroll. One card and
            // its buttons are shorter than Home's column, and the body laid out for Home's scrolled on past them,
            // with „Więcej poniżej” over nothing (640×360: the sign-in's states, Konto, „Launcher jest już otwarty”).
            column
        } else if screen == Screen::FirstStart {
            column
        } else if screen == Screen::Steam
            || (screen == Screen::Home && self.state.home_tab == HomeTab::Profile)
        {
            at_least(BODY_MIN_HIGH_REM)
        } else if stage {
            at_least(home::COLUMN_HIGH_REM)
        } else if screen == Screen::About {
            ABOUT_MIN_HIGH_REM
        } else if screen == Screen::Updates {
            // Its two choices and the status line stand whole (they are not a list that scrolls), Wstecz under them.
            UPDATES_MIN_HIGH_REM
        } else if hub {
            LIBRARY_MIN_HIGH_REM
        } else if let Some(page) = stacked {
            let preview = match page {
                crate::library::Page::Split => 24.0 * 9.0 / 16.0 + 4.0,
                _ => 22.0,
            };
            (library_ui::STACKED_LIST_MIN_REM + 2.0 + preview).max(BODY_MIN_HIGH_REM)
        } else {
            BODY_MIN_HIGH_REM
        };
        // A list page in a body lower than its least height (a window under the grid's minimum, 640×360 at scale 1):
        // the list takes the body it has and scrolls by itself, instead of the body scrolling around a list that
        // scrolls too (two scrollbars side by side). A page whose preview went under its list keeps its height: the
        // body scrolls to the preview there. So does a page with a line over its list: the line takes the list's
        // room, and a row taller than what is left (Nowa gra's loader) could never be seen whole. Only a page drawn
        // as `library_page`'s scrolled list: the pad picture and the split setup have none, the body scrolls them.
        let page = match screen {
            Screen::Library(page) => Some(page),
            Screen::Home => self.state.home_tab.page(),
            _ => None,
        };
        let own_list = |p: crate::library::Page| {
            !pad_ui::draws(p)
                && !(p == crate::library::Page::Split && self.state.split_setup.is_some())
                && self.page_note(p).is_none()
        };
        let list_page = hub || (stacked.is_none() && page.is_some_and(own_list));
        // The pad page: its parts as tall as they were drawn (a picture, its tabs and its how-to line do not scroll
        // by themselves; in a window under the grid's minimum they are taller than the least body).
        let h = if page.is_some_and(pad_ui::draws) {
            h.max(pad_ui::high_rem(self.viewport, self.rem()))
        } else {
            h
        };
        let h = if list_page {
            let body = self.viewport.height.as_f32() / self.rem() - chrome::AROUND_BODY_REM;
            h.min(body.max(0.0))
        } else {
            h
        };
        // The first start's setup takes any width: its column and its answers give way (the answers to a next
        // line), so even a window under the desktop minimum (a forced 614×384) never scrolls it sideways.
        let w = if screen == Screen::FirstStart {
            0.0
        } else {
            BODY_MIN_WIDE_REM
        };
        (w, h)
    }

    /// The any-size net („w każdym rozmiarze ma być używalny … niech pojawia się scroll”): the
    /// body is a scroll area whose content is the body's size, never less than `body_min_rem`, so the layout inside
    /// stays what it is at the design size and a smaller window scrolls to every part of it; the focus is scrolled
    /// into view (`reveal`).
    fn fit_body(&self, screen: Screen, body: AnyElement) -> AnyElement {
        let (w, h) = self.body_min_rem(screen);
        let mark = self.body_mark.clone();
        // Taller than the body: the scrollbar says so, in a strip of its own at the right (read off last frame's
        // layout, as every scrollbar here).
        let bar = widgets::scrollbar(&self.body_scroll, &self.page_free);
        let net = div()
            .id("body-net")
            .debug_selector(|| BODY_NET.into())
            .size_full()
            .overflow_scroll()
            .track_scroll(&self.body_scroll)
            .child(
                gpui::canvas(move |b, _, _| mark.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(
                div()
                    .size_full()
                    .min_w(rems(w))
                    .min_h(rems(h))
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().w_full().child(body)),
            );
        // The body goes on below (a short window: Home's pack cards at 960x540 and 1920x540): said in words at its
        // bottom edge, as Zaawansowane says it, not only by the thin bar (UI polish item 16).
        let more = {
            let (offset, max) = (self.body_scroll.offset().y, self.body_scroll.max_offset().y);
            more_below(offset.as_f32(), max.as_f32()).then(|| {
                div()
                    .debug_selector(|| BODY_MORE.into())
                    .absolute()
                    .bottom_0()
                    .right(rems(if bar.is_some() { SCROLL_STRIP_REM } else { 0. }))
                    .px(space(2))
                    .rounded(theme::radius())
                    .bg(rgb(theme::BG))
                    .child(widgets::more_cue(t(self.state.lang, Str::MoreBelow), true))
            })
        };
        div()
            .relative()
            .size_full()
            .pr(if bar.is_some() {
                rems(SCROLL_STRIP_REM)
            } else {
                rems(0.)
            })
            .child(net)
            .children(bar)
            .children(more)
            .into_any_element()
    }

    /// The window's last child: once the frame is laid out, scrolls the body so the focused item is in full view
    /// (its top first when it is taller than the body), while a reveal is due.
    /// Drawn in a library list that tracks `scroll`: says, this frame, that its strip is where [`Shell::reveal`]
    /// looks.
    pub(crate) fn list_mark(&self) -> impl IntoElement + use<> {
        let drawn = self.list_drawn.clone();
        gpui::canvas(move |_, _, _| drawn.set(true), |_, _, _, _| {})
            .absolute()
            .size_0()
    }

    fn reveal(&self) -> impl IntoElement + use<> {
        // Asked from inside a frame, `refresh` is dropped (GPUI ignores it while drawing): the next frame is
        // scheduled instead.
        fn next_frame(window: &mut Window) {
            window.on_next_frame(|window, _| window.refresh());
        }
        let (focus, body, due, scroll) = (
            self.focus_mark.clone(),
            self.body_mark.clone(),
            self.reveal_due.clone(),
            self.body_scroll.clone(),
        );
        let (list, in_list, drawn, last) = (
            self.scroll.clone(),
            self.focus_in_list.clone(),
            self.list_drawn.clone(),
            self.focus_last.clone(),
        );
        // „Więcej poniżej” stands over the body's foot while more is below: the focused item stops above it (at the
        // body's end, where the cue is gone, the clamp lets it reach the foot).
        let cue = px(MORE_CUE_REM * self.rem());
        focus.set(None);
        drawn.set(false);
        gpui::canvas(
            move |_, window, _| {
                let left = due.get();
                if left == 0 {
                    return;
                }
                due.set(left - 1);
                let (Some(f), Some(b)) = (focus.get(), body.get()) else {
                    // Nothing to place yet (the screen's first frame): the next frame tries again.
                    if left > 1 {
                        next_frame(window);
                    }
                    return;
                };
                let offset = scroll.offset();
                let max = scroll.max_offset();
                // The mark lies inside the item's border; its focus ring is drawn around it: room for both.
                let ring = px(6.);
                let f = gpui::Bounds {
                    origin: f.origin - gpui::point(ring, ring),
                    size: gpui::size(f.size.width + ring * 2., f.size.height + ring * 2.),
                };
                // First the list's own scroll: its row is at its top, but a row taller than the strip may hide the
                // focused button under its foot.
                let strip = list.bounds();
                if in_list.get() && drawn.get() && strip.size.height > px(0.) {
                    let o = list.offset();
                    let m = list.max_offset();
                    let y = if f.bottom() > strip.bottom() && f.size.height <= strip.size.height {
                        (o.y - (f.bottom() - strip.bottom())).max(-m.y)
                    } else if f.top() < strip.top() {
                        (o.y + (strip.top() - f.top())).min(px(0.))
                    } else if last.get() {
                        // The page's last focus row brings with it what is drawn under it (Światy's games without
                        // worlds, a note under a list): the list goes to its end, as far as the row stays in view.
                        // Nothing else could show it to a pad (the fold rule).
                        (o.y - (f.top() - strip.top()).max(px(0.))).max(-m.y)
                    } else {
                        o.y
                    };
                    if y != o.y {
                        list.set_offset(gpui::point(o.x, y));
                        next_frame(window);
                        return;
                    }
                }
                // The body's mark is drawn inside the scrolled content, so it moved with it: where the body is.
                let b = gpui::Bounds {
                    origin: b.origin - offset,
                    size: b.size,
                };
                let along =
                    |o: Pixels, lo: Pixels, hi: Pixels, flo: Pixels, fhi: Pixels, m: Pixels| {
                        let o = if fhi - flo > hi - lo || flo < lo {
                            o + (lo - flo)
                        } else if fhi > hi {
                            o - (fhi - hi)
                        } else {
                            o
                        };
                        o.min(px(0.)).max(-m)
                    };
                let next = gpui::point(
                    along(offset.x, b.left(), b.right(), f.left(), f.right(), max.x),
                    along(
                        offset.y,
                        b.top(),
                        b.bottom() - cue,
                        f.top(),
                        f.bottom(),
                        max.y,
                    ),
                );
                if next != offset {
                    scroll.set_offset(next);
                    next_frame(window);
                } else if left > 1 {
                    next_frame(window);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// What the reducer leaves to the window: the report, quitting, the raw pad echo, the
    /// clock.
    fn after_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The update dialog's notes: at their top when it opens, then a good part of what shows per press, so a
        // line read at the foot is still there at the head.
        if std::mem::take(&mut self.state.notes_top) {
            self.notes_scroll.set_offset(gpui::Point::default());
            self.notes_frames.set(2);
        }
        let step = std::mem::take(&mut self.state.notes_step);
        if step != 0 {
            let (o, max) = (self.notes_scroll.offset(), self.notes_scroll.max_offset().y);
            let page = self.notes_scroll.bounds().size.height * NOTES_STEP;
            let y = (o.y - page * step as f32).max(-max).min(px(0.));
            self.notes_scroll.set_offset(gpui::point(o.x, y));
            cx.notify();
        }
        if let Some(folder) = self.state.library.pick.take() {
            self.pick_import(folder, cx);
        }
        if std::mem::take(&mut self.state.library.pick_logo) {
            self.pick_logo(cx);
        }
        if std::mem::take(&mut self.state.library.pick_mod) {
            self.pick_mod_file(cx);
        }
        self.serve_library(cx);
        self.ensure_skin_frames(window, cx);
        if self.state.take_report() {
            self.save_report(cx);
        }
        if let Some(text) = self.state.take_copy_text() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        // The sign-in page in the system's browser (xdg-open or the OpenURI portal; Windows' shell). Never from a
        // demo or the rig: a scenario's code is not a real one, and a test host gets no browser window.
        if let Some(url) = self.state.take_open_url()
            && !self.state.demo
            && self.rig.is_none()
        {
            cx.open_url(&url);
        }
        if self.state.take_log_list() {
            // „Dzienniki i awarie”: the files of the game Zaawansowane is about, crashes first.
            let name = (self.state.instance.as_ref()).map(|(c, ..)| c.name.clone());
            let files = name
                .map(|n| pgl_core::runlogs::list(&self.init.layout, &n))
                .unwrap_or_default();
            let entries = files
                .into_iter()
                .map(|f| crate::state::LogEntry {
                    cause: pgl_core::runlogs::cause(f.kind, &f.path).map(|c| {
                        diag::shareable(vec![c], Self::home_folder().as_deref(), &self.players())
                            .concat()
                    }),
                    kind: f.kind,
                    name: f.name,
                    path: f.path,
                })
                .collect();
            self.state.update(Msg::LogsListed(entries));
        }
        if self.state.take_log_read() {
            let (path, from_top) = match self.state.shown_log() {
                Some(entry) => (Some(entry.path.clone()), entry.kind.opens_at_top()),
                None => (self.state.game_log.clone(), false),
            };
            // Made fit to share, and never a token on the screen, whichever file it came from.
            let lines = path.as_deref().and_then(|path| {
                diag::view_lines(
                    path,
                    from_top,
                    Self::home_folder().as_deref(),
                    &self.players(),
                )
            });
            let shown = self.log_lines_shown();
            if self.state.shown_log().is_some() {
                self.state.update(Msg::LogLines { lines, shown });
            } else {
                self.state.game_log_read(lines, shown);
            }
        }
        if self.state.take_open_log_folder()
            && let Some(dir) = (self.state.shown_log())
                .and_then(|e| e.path.parent().map(std::path::Path::to_path_buf))
            && pgl_core::os::open::folder(&dir).is_err()
        {
            self.state
                .show_toast(t(self.state.lang, Str::LogFolderFailed));
        }
        if let Some(dir) = self.state.take_open_report_folder()
            && let crate::library::Outcome::Failed(_) = crate::library::worlds::open_dir(&dir)
        {
            self.state
                .show_toast(t(self.state.lang, Str::LogFolderFailed));
        }
        if self.state.take_quit() {
            // The backend knows best whether a game runs (the state's own flag follows its
            // events): asked to quit meanwhile, the launcher says why not instead.
            if self.backend.game_running() {
                self.state
                    .show_toast(t(self.state.lang, Str::CloseGameFirst));
            } else {
                self.quit(cx);
            }
        }
        let on_diagnostics = self.state.screen() == Screen::Diagnostics;
        self.init.raw_pad.store(on_diagnostics, Ordering::SeqCst);
        self.init
            .osk_pad
            .store(self.state.osk_open(), Ordering::SeqCst);
        if !self.state.grid {
            // Frame times are the grid's; outside it nothing animates.
            self.last_frame = None;
        }
        self.ensure_clock(window, cx);
    }

    /// Answers what the shell screens asked for (`library::Services::serve`) and hands the
    /// answers to the reducer. The sample services answer at once; an answer may queue more
    /// (a list read again after a change), so this runs until nothing is left, a few rounds
    /// at most.
    fn serve_library(&mut self, cx: &mut Context<Self>) {
        let mut served = false;
        self.library.lang.set(self.state.lang);
        for _ in 0..8 {
            let requests = self.state.take_library_requests();
            if requests.is_empty() {
                break;
            }
            for request in requests {
                // The game changes the same files: no write while it runs.
                // A Play on its way counts: the game may start any moment. The backend knows
                // best whether one runs (the state's flag follows its events).
                // A repair, a Java update or a versions reset of the backend keeps a game from
                // being removed under it.
                let writes = matches!(&request, crate::library::Request::Act(act) if act.writes_game_files());
                if writes {
                    // Answered either way (below, or by the services): Play waits until then.
                    self.state.library_write_started();
                }
                if let crate::library::Request::Act(act) = &request
                    && let Some(why) = self
                        .state
                        .library_write_refused(act, self.backend.game_running())
                {
                    let event = crate::library::Event::Answer(
                        act.clone(),
                        crate::library::Outcome::Failed(t(self.state.lang, why).into()),
                    );
                    for cmd in self.state.update(Msg::Library(event)) {
                        self.send_cmd(cmd, cx);
                    }
                    continue;
                }
                // The network, a walk of a world's files, a zip: off the UI thread, answered
                // later as the same message.
                if self.library.background && crate::library::Services::slow(&request) {
                    // Answered as they come (an install's progress before its end) through a
                    // channel from the background task.
                    let services = self.library.clone();
                    let (tx, rx) = async_channel::unbounded();
                    cx.background_executor()
                        .spawn(async move {
                            services.serve_into(request, &mut |e| {
                                let _ = tx.send_blocking(e);
                            });
                        })
                        .detach();
                    cx.spawn(async move |this, cx| {
                        while let Ok(event) = rx.recv().await {
                            let alive = this.update(cx, |shell, cx| {
                                for cmd in shell.state.update(Msg::Library(event)) {
                                    shell.send_cmd(cmd, cx);
                                }
                                shell.serve_library(cx);
                                if shell.state.modal().is_none() {
                                    shell.keep_focus_in_view();
                                }
                                cx.notify();
                            });
                            if alive.is_err() {
                                break;
                            }
                        }
                    })
                    .detach();
                    continue;
                }
                // Our server put on the list moves nothing on screen (asked at the start, on
                // whatever screen that is).
                let quiet = matches!(
                    &request,
                    crate::library::Request::Act(crate::library::Act::SeedServer { .. })
                );
                for event in self.library.serve(request) {
                    served |= !quiet;
                    for cmd in self.state.update(Msg::Library(event)) {
                        self.send_cmd(cmd, cx);
                    }
                }
            }
        }
        if served && self.state.modal().is_none() {
            self.keep_focus_in_view();
        }
    }

    /// Shuts the backend down off the UI thread (it may wait for a game to close), then quits.
    fn quit(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.closing, true) {
            return;
        }
        let shutdown = self.init.shutdown.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .spawn(async move { shutdown() })
                .await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    /// Starts the one-second clock when the state needs it; it stops itself when not.
    fn ensure_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ticking || !self.state.needs_tick() {
            return;
        }
        self.ticking = true;
        // The clock's first tick is now, not a second from now: what is counted from it (the
        // sign-in countdown) is right in the first frame.
        self.state.update(Msg::Tick(Instant::now()));
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let go_on = this.update_in(cx, |shell, window, cx| {
                    shell.tick(Instant::now(), window, cx);
                    shell.ticking = shell.state.needs_tick();
                    shell.ticking
                });
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn tick(&mut self, now: Instant, window: &mut Window, cx: &mut Context<Self>) {
        self.sample_cpu(now);
        self.dispatch(Msg::Tick(now), window, cx);
    }

    /// Idle CPU of this process over the last [`CPU_WINDOW`], measured only while the
    /// diagnostics screen rests (the grid animates every frame, a game is not ours).
    fn sample_cpu(&mut self, now: Instant) {
        let resting = self.state.screen() == Screen::Diagnostics
            && !self.state.grid
            && !self.state.game_running;
        if !resting {
            self.cpu_samples.clear();
            self.cpu_idle = None;
            return;
        }
        let Ok(ticks) = diag::read_self_ticks() else {
            return;
        };
        self.cpu_samples.push_back((now, ticks));
        while self.cpu_samples.len() > 1
            && self
                .cpu_samples
                .get(1)
                .is_some_and(|(t, _)| now.duration_since(*t) >= CPU_WINDOW)
        {
            self.cpu_samples.pop_front();
        }
        if let Some((t0, first)) = self.cpu_samples.front() {
            let elapsed = now.duration_since(*t0);
            if elapsed >= CPU_WINDOW {
                self.cpu_idle = Some(diag::cpu_percent(*first, ticks, elapsed));
            }
        }
    }

    fn scale(&self) -> f32 {
        #[cfg(test)]
        if let Some(scale) = self.scale_override {
            return scale;
        }
        self.scale_factor
    }

    fn rem(&self) -> f32 {
        theme::rem_for_window(self.viewport, self.scale())
    }

    /// A window narrower than the grid (under its minimum: a compositor that ignores the minimum size, a small
    /// display taken for a scaled one), where a line of buttons drawn at their usual width runs off the side.
    fn narrow(&self) -> bool {
        self.viewport.width.as_f32() / self.rem() < theme::GRID_COLS - 0.5
    }

    /// A window lower than [`CRAMPED_ROWS_REM`] (640×360 at scale 1), where a dialog drawn as usual leaves its text a
    /// sliver: its answers, padding and the band above it give way there.
    fn cramped(&self) -> bool {
        self.viewport.height.as_f32() / self.rem() < CRAMPED_ROWS_REM
    }

    /// A dialog's answer: in a [`Self::cramped`] window as wide as its word (at their usual width they took a line
    /// each); elsewhere as it is.
    fn answer_fit(&self, button: Stateful<Div>) -> Stateful<Div> {
        if self.cramped() {
            button.min_w(px(0.)).px(space(3))
        } else {
            button
        }
    }

    /// A button of a line of them, in a [`Self::narrow`] window: as wide as its word and a little room, not the
    /// buttons' usual least width, so the line fits across; elsewhere as it is.
    fn squeeze(&self, button: Stateful<Div>) -> Stateful<Div> {
        if self.narrow() {
            button.min_w(px(0.)).px(space(3))
        } else {
            button
        }
    }

    /// The room above a dialog: as much as the hints' line takes under it, so the dialog stands in the middle;
    /// in a [`Self::cramped`] window only the safe margin, its text left the room.
    fn dialog_top_rem(&self) -> f32 {
        if self.cramped() {
            theme::SAFE_Y
        } else {
            theme::SAFE_Y + VERSION_PICK_HINTS_REM
        }
    }

    /// A row of two columns in a [`Self::narrow`] window (Ustawienia): less room between its name and its value and
    /// at its sides, so the name is not cut („Jęz…”, „Podzielony ek…”). Elsewhere the row as it is.
    fn tighten(&self, row: Stateful<Div>) -> Stateful<Div> {
        if self.narrow() {
            row.gap(space(2)).px(space(3))
        } else {
            row
        }
    }

    /// A dialog's padding: less in a [`Self::cramped`] window, whose text would be left too little room.
    fn dialog_pad(&self) -> gpui::Rems {
        if self.cramped() { space(4) } else { space(8) }
    }

    /// How much of `want` rem across fits `room_rem` (the rem the window leaves beside it): 1 where it fits, which
    /// is every window that holds the whole grid (80 rem), less in one narrower than that (a desktop window under the
    /// grid's minimum: a compositor that ignores the minimum size, a small display taken for a scaled one). A
    /// picture or a keyboard drawn at that scale shrinks as one, its words with it.
    fn fit_across(&self, want: f32, room_rem: f32) -> f32 {
        let room = self.viewport.width.as_f32() / self.rem() - room_rem;
        if want <= 0.0 || room >= want {
            1.0
        } else {
            (room / want).max(0.1)
        }
    }

    fn window_text(&self) -> String {
        format!(
            "{}×{}, {} {:.2}, rem {}",
            self.viewport.width.as_f32(),
            self.viewport.height.as_f32(),
            match self.state.lang {
                Lang::Pl => "skala",
                Lang::En => "scale",
            },
            self.scale(),
            self.rem()
        )
    }

    fn display_text(&self) -> String {
        format!("{} / gpui: {}", self.init.display, self.init.compositor)
    }

    fn home_folder() -> Option<String> {
        std::env::var("HOME").ok()
    }

    /// Who is signed in, as the game log names them (taken out of what is shared).
    fn players(&self) -> Vec<diag::Player> {
        self.state
            .accounts
            .iter()
            .map(|a| diag::Player {
                name: a.name.clone(),
                uuid: a.uuid.clone(),
            })
            .collect()
    }

    /// How many lines of the game log's view fit the body (a wrapped line takes more).
    fn log_lines_shown(&self) -> usize {
        let body_rem = self.viewport.height.as_f32() / self.rem() - chrome::AROUND_BODY_REM;
        let rows = (body_rem - LOG_VIEW_AROUND_REM) / (theme::CAPTION.size * theme::CAPTION.line);
        (rows.floor() as usize).max(3)
    }

    fn save_report(&mut self, cx: &mut Context<Self>) {
        let facts = DiagFacts {
            version: crate::version_line(),
            env_names: std::env::vars_os()
                .filter_map(|(k, _)| k.into_string().ok())
                .collect(),
            pads: self.state.pads.iter().map(|(pad, _)| pad.label()).collect(),
            backend: self.init.display.to_string(),
            compositor: self.init.compositor.to_string(),
            font: self.init.font.text(),
            viewport: format!(
                "{}×{}",
                self.viewport.width.as_f32(),
                self.viewport.height.as_f32()
            ),
            scale_factor: self.scale(),
            rem: self.rem(),
            host: i18n::host_line(Lang::Pl, &self.init.host),
            frames: self.frames.clone(),
            cpu_idle: self.cpu_idle,
            steam_log: diag::steam_log_lines(&self.init.layout, Self::home_folder().as_deref()),
            missing: self
                .state
                .missing
                .iter()
                .map(|&c| i18n::component(Lang::Pl, c).0.to_string())
                .collect(),
            game_log: self.state.game_log.as_deref().map(|path| {
                diag::game_log_for_report(path, Self::home_folder().as_deref(), &self.players())
            }),
        };
        let text = diag::report(|k| std::env::var(k).ok(), &facts);
        let copy = self.state.take_copy_report();
        // The file always: it is the one way that works everywhere. The clipboard too, but not in Steam's gaming
        // mode: gamescope's clipboard is unproven there and nothing on the Deck can paste it.
        let copied = copy && !self.init.host.gaming_mode;
        if copied {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
        }
        match diag::write_report(&self.init.layout, &text) {
            Ok(path) => self.state.report_done(Ok(&path), copied, copy),
            Err(_) => self.state.report_done(Err(()), false, copy),
        }
    }

    // ---- drawing ----

    fn focused(&self, id: FocusId) -> bool {
        self.state.shows_focus(id)
    }

    /// Hovering focuses, a click activates: the mouse's way into the same reducer.
    fn wired(&self, el: Stateful<Div>, id: FocusId, cx: &mut Context<Self>) -> Stateful<Div> {
        self.hovered(el, id, cx)
            .on_click(cx.listener(move |shell, e: &ClickEvent, window, cx| {
                // On a choice row's arrow: one step that way (and the row focused); elsewhere what A does.
                let msg = match widgets::arrow_at(id, e.position()) {
                    Some(more) => Msg::Adjust { id, more },
                    None => Msg::Pointer { id, click: true },
                };
                shell.dispatch(msg, window, cx);
            }))
            // A right click: the item's menu where it has one (a slider card, notes 16, 19).
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |shell, _, window, cx| {
                    shell.dispatch(Msg::PointerMenu { id }, window, cx);
                }),
            )
    }

    /// The mark of where the focus is drawn (`reveal`) for the sign-in's resting place (`ids::LOGIN_REST`: the code
    /// or the waiting card, which are not controls of the shell), while the focus rests there.
    fn rest_mark(&self) -> Option<gpui::AnyElement> {
        (self.state.focus.current() == ids::LOGIN_REST).then(|| {
            let mark = self.focus_mark.clone();
            gpui::canvas(move |b, _, _| mark.set(Some(b)), |_, _, _, _| {})
                .absolute()
                .inset_0()
                .into_any_element()
        })
    }

    /// Hovering focuses and no more: for an item whose own parts take the clicks.
    fn hovered(&self, el: Stateful<Div>, id: FocusId, cx: &mut Context<Self>) -> Stateful<Div> {
        let focused = self.state.focus.current() == id;
        let el = match &self.rig {
            Some(rig) if focused => rig.mark(el),
            _ => el,
        };
        // Where the focus is drawn: the body's net scrolls it into view (`reveal`).
        let el = if focused {
            let mark = self.focus_mark.clone();
            el.child(
                gpui::canvas(move |b, _, _| mark.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
        } else {
            el
        };
        el.on_hover(cx.listener(move |shell, hovered: &bool, window, cx| {
            let msg = if *hovered {
                shell.hovered = Some(id);
                Msg::Pointer { id, click: false }
            } else {
                if shell.hovered == Some(id) {
                    shell.hovered = None;
                }
                shell.pointer_left_at = Some(Instant::now());
                // Once the pointer has stayed off the item that long, the bar says what it says now.
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(HINT_SETTLE).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
                Msg::PointerLeft { id }
            };
            shell.dispatch(msg, window, cx);
        }))
    }

    /// The pointer moved anywhere in the window. On the root and on every scrim: a scrim occludes the root, whose
    /// listener would never hear a move over a dialog, and a dialog shown before the mouse moved (the Steam offer
    /// at start) would keep its buttons deaf to hovering.
    fn mouse_moved(
        &mut self,
        ev: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only a pointer that really moved counts as the mouse being used: GPUI also
        // reports one at a resting pointer (a window entered, a new screen under it).
        let before = self.pointer.replace(ev.position);
        let moved = before.is_some_and(|p| p != ev.position);
        if self.skin_drag.is_some() {
            self.drag_skin(ev.position, ev.pressed_button, window, cx);
        } else if moved && self.state.pointer_counts() {
            let resting = !self.state.pointer_live;
            self.dispatch(Msg::PointerMoved, window, cx);
            // Woken from rest: the item under it takes the focus now, as a hover would have.
            if resting && let Some(id) = self.hovered {
                self.dispatch(Msg::Pointer { id, click: false }, window, cx);
            }
        }
    }

    /// „Wyjdź” on Home and in Ustawienia: quieter than the actions beside it (review item 20).
    fn quit_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = ids::QUIT;
        let el = widgets::button_quiet(id, self.focused(id), t(self.state.lang, Str::Quit));
        self.wired(el, id, cx)
    }

    fn button(&self, id: FocusId, label: Str, cx: &mut Context<Self>) -> Stateful<Div> {
        let label = t(self.state.lang, label);
        let el = widgets::button(id, self.focused(id), label);
        // Waiting for a sign-in: the label dimmed; the ring stays the focus colour (A signs in).
        let el = if self.state.locked(id) {
            el.text_color(rgb(theme::DIMMED))
        } else {
            el
        };
        self.wired(el, id, cx)
    }

    /// A row that opens a screen, with how things stand behind it when the row has that to
    /// say (`state`). One that is not available says so and why.
    fn link(
        &self,
        id: FocusId,
        label: Str,
        why_not: Str,
        state: Option<widgets::Rich>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let lang = self.state.lang;
        let mut text = RowText::new(t(lang, label)).compact(self.narrow());
        if !self.state.is_available(id) {
            text = text
                .help(t(lang, why_not))
                .unavailable(t(lang, Str::Unavailable));
        }
        let row = widgets::link_with_lead(id, self.focused(id), text, state, None);
        self.wired(row, id, cx)
    }

    /// Enlarges the castle for the window as it is now: by the whole number that fits the
    /// screen's real pixels. The picture is made again only when that number changes (a
    /// window dragged to another size or screen), and the old one leaves the GPU with it.
    fn refresh_art(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let by = brand::castle_scale(self.rem() * self.scale());
        if self.art.as_ref().is_some_and(|(was, _)| *was == by) {
            return;
        }
        if let Some((_, old)) = self.art.take() {
            cx.drop_image(old, Some(window));
        }
        self.art = brand::castle(by).map(|image| (by, image));
    }

    /// The castle as drawn in this window: one pixel of the picture is `by` device pixels,
    /// whatever the window's scale.
    fn art(&self) -> Option<home::Art> {
        let scale = self.scale();
        self.art.as_ref().map(|(by, image)| {
            let side = |pixels: u32| px((pixels * by) as f32 / scale);
            home::Art {
                image: image.clone(),
                size: size(side(brand::CASTLE_SIZE.0), side(brand::CASTLE_SIZE.1)),
            }
        })
    }

    /// Home's body: what its tab shows. The tab bar is in the header (`render_screen`), so
    /// Graj's tile (and every card screen built on it) stays where it was.
    fn home(&self, cx: &mut Context<Self>) -> Div {
        use crate::state::HomeTab;
        let content = match self.state.home_tab {
            HomeTab::Play => self.home_play(cx),
            HomeTab::Library => self.home_library(cx),
            HomeTab::Servers | HomeTab::Worlds | HomeTab::Split => {
                let page = self
                    .state
                    .home_tab
                    .page()
                    .unwrap_or(crate::library::Page::Servers);
                return div().size_full().child(self.library_page(page, cx));
            }
            HomeTab::Profile => self.home_profile(cx),
        };
        div().size_full().child(content)
    }

    /// Whether the window has the width for Profil's two columns.
    fn profile_wide(&self) -> bool {
        self.viewport.width.as_f32() / self.rem() >= account::PROFILE_WIDE_REM
    }

    /// Home's Profil. Signed in: the account card (the skin's figure, the name, the gamertag, what is owned,
    /// „Wyloguj” and „Skórka”), the name card and the ways to link accounts (`account::profile_body`). Signed out
    /// (or a build with a fixed player): Konto's card in the tile's place with its buttons but the way back.
    fn home_profile(&self, cx: &mut Context<Self>) -> Div {
        let accounts = &self.state.accounts;
        let label = account::action_label(accounts);
        let mut buttons: Vec<_> = (0..self.state.account_actions())
            .map(|i| self.button(ids::account_action(i as u32), label, cx))
            .collect();
        buttons.push(self.button(crate::library::ids::OPEN_SKINS, Str::LibSkins, cx));
        if self.state.profile_accounts() {
            buttons.push(self.button(ids::PROFILE_ACCOUNTS, Str::Accounts, cx));
            // Three buttons on the card's one line beside the figure: each a third of the line (a button's own
            // least width would put the third one on a second line).
            buttons = (buttons.into_iter())
                .map(|b| b.flex_1().min_w_0().px(space(3)))
                .collect();
        }
        let face = accounts.first().and_then(|a| self.state.faces.get(&a.uuid));
        let owns = accounts
            .first()
            .and_then(|a| self.state.editions.get(&a.uuid))
            .copied();
        let gamertag = accounts
            .first()
            .and_then(|a| self.state.gamertags.get(&a.uuid));
        let info = account::CardInfo {
            lang: self.state.lang,
            accounts,
            face: face.map(Vec::as_slice),
            gamertag: gamertag.map(String::as_str),
            owns,
            wide: self.profile_wide(),
        };
        if !self.state.shows_name_change() {
            return account::card_body(info, self.art(), buttons);
        }
        let link = account::LINK_METHODS
            .iter()
            .enumerate()
            .map(|(i, m)| account::LinkButtons {
                show: self.button(ids::account_link(i as u32), Str::AccountNameShowQr, cx),
                add_server: (m.server.as_ref()).map(|_| {
                    self.button(ids::account_link_server(i as u32), Str::LibAddServer, cx)
                }),
            })
            .collect();
        let scale = self.scale();
        let figure = self.skin_picture.as_ref().map(|(key, image)| {
            gpui::img(image.clone())
                .w(px(key.width as f32 / scale))
                .h(px(key.height as f32 / scale))
                .into_any_element()
        });
        account::profile_body(
            info,
            account::Profile {
                figure,
                buttons,
                name: self.button(ids::ACCOUNT_NAME, Str::AccountNameShowQr, cx),
                link,
            },
        )
    }

    /// A Profil QR code's dialog (`Modal::Qr`): the code as large as a sofa needs, but never taller than a short
    /// window leaves it, the hint and the address beside it, and „Zamknij”.
    fn qr_modal(&self, page: crate::state::QrPage, cx: &mut Context<Self>) -> Div {
        use crate::state::QrPage;
        let lang = self.state.lang;
        let (title, url, shown): (SharedString, &str, &str) = match page {
            QrPage::NameChange => (
                t(lang, Str::AccountNameTitle).into(),
                i18n::NAME_CHANGE_URL,
                account::shown_name_url(),
            ),
            QrPage::Link(i) => {
                let m = &account::LINK_METHODS[i.min(account::LINK_METHODS.len() - 1)];
                (t(lang, m.name).into(), m.url, account::shown_link_url(m))
            }
        };
        let close = self.button(ids::MODAL_OK, Str::Close, cx);
        let Ok(matrix) = pgl_core::qr_matrix(url) else {
            return div().child(close);
        };
        // The dialog's own lines and paddings take about 14 rem of the window's height.
        let rem = self.rem();
        let room = self.viewport.height.as_f32() - 14.0 * rem;
        let side = (account::NAME_QR_REM * rem).min(room);
        let module = crate::ui::qr::module_for_side(px(side), self.scale(), matrix.width);
        account::qr_dialog(lang, title, &matrix, shown, module, close)
    }

    /// A dialog of its own content over the page: the scrim, the panel as every message has it, the hints on the
    /// bar's line. A click outside the panel is B.
    fn dialog(&self, content: Div, cx: &mut Context<Self>) -> Div {
        div()
            .debug_selector(|| SCRIM.into())
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(Self::mouse_moved))
            .flex()
            .items_center()
            .justify_center()
            .bg(black().opacity(SCRIM_OPACITY))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|shell, _, window, cx| {
                    shell.dispatch(Msg::Hint(NavInput::Back), window, cx);
                }),
            )
            .px(rems(theme::SAFE_X))
            .font_family(theme::FONT_FAMILY)
            .text_color(rgb(theme::INK))
            .child(
                div()
                    .id("dialog-panel")
                    .debug_selector(|| MODAL.into())
                    // A click on the panel is not a click outside it.
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(rems(theme::DIALOG_REM))
                    .max_w_full()
                    .p(space(8))
                    .rounded(theme::radius())
                    .border(theme::thin())
                    .border_color(rgb(theme::LINE))
                    .bg(rgb(theme::SURFACE))
                    .child(content),
            )
            .child(
                chrome::hint_row(
                    self.state.lang,
                    chrome::Hints(
                        &self.hints(self.state.screen()),
                        self.state.glyph_style(),
                        Some(&self.hint_click(cx)),
                    ),
                    None,
                )
                .debug_selector(|| MODAL_HINTS.into())
                .absolute()
                .right(rems(theme::SAFE_X))
                .bottom(rems(theme::SAFE_Y))
                .text(theme::BODY),
            )
    }

    fn home_play(&self, cx: &mut Context<Self>) -> Div {
        let id = ids::JAVA;
        let tile = home::hero(
            id,
            self.focused(id),
            self.state.accepts(id),
            home::hero_text(&self.state),
        );
        // While the game has the pad these three do nothing, and are drawn so.
        let small = |id, label, cx: &mut Context<Self>| {
            let el = if self.state.game_running {
                let label = t(self.state.lang, label);
                self.wired(widgets::button_inert(id, self.focused(id), label), id, cx)
            } else if id == ids::QUIT {
                self.quit_button(cx)
            } else {
                self.button(id, label, cx)
            };
            el.min_w(space(HOME_BUTTON_MIN))
        };
        // The installed games' slider under the column and across the picture's edge: three cards on a TV-wide
        // screen (two cards with an arrow looked empty on the TV; the cards may cover part of the
        // picture); the cards it does not show are a slide away, its arrows say so.
        let width_rem = self.viewport.width.as_f32() / self.rem();
        let slider_rem = (width_rem - 2.0 * theme::SAFE_X - 2.0).min(home::HERO_REM * 1.75);
        let slider = (self.state.library.slider_row().is_some())
            .then(|| self.slider(slider_rem, cx).w(rems(slider_rem)));
        home::body(
            self.art(),
            self.wired(tile, id, cx),
            [
                self.home_account(cx).min_w(space(HOME_BUTTON_MIN)),
                small(ids::SETTINGS, Str::Settings, cx),
                small(ids::QUIT, Str::Quit, cx),
            ],
            home::who_rich(&self.state),
            (self.state.library.pad_support).then(|| self.home_pad(cx)),
            slider,
            // Home lays its message out itself: under the column, never over the picture.
            // After a game that ended with an error the offer of a report stands there.
            if self.state.offers_report() {
                let saved = self.state.saved_report.as_deref();
                let label = match saved {
                    Some(_) => Str::ReportSaved,
                    None => Str::DiagReport,
                };
                let save = self.button(ids::CRASH_REPORT, label, cx);
                Some(home::report_offer(
                    self.state.lang,
                    saved,
                    self.state.crash_note().as_deref(),
                    save,
                ))
            } else {
                (self.state.toast.as_deref())
                    .map(|text| Self::toast_notice(self.state.toast_kind, text))
                    .or_else(|| {
                        (self.state.steam_pad_hint()).map(|text| {
                            let hide = self.button(ids::STEAM_HINT_HIDE, Str::SteamPadHintHide, cx);
                            home::steam_hint(text, hide)
                        })
                    })
            },
        )
    }

    /// Graj's way to Konto (switch, add or remove an account): the face of the account that plays beside the
    /// screen's name, a button as the two after it. Nobody signed in, or the face not read yet: the name alone.
    fn home_account(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = ids::ACCOUNT;
        let focused = self.focused(id);
        let label = t(self.state.lang, Str::Account);
        let inert = self.state.game_running;
        let el = if inert {
            widgets::button_inert(id, focused, label)
        } else {
            widgets::button(id, focused, label)
        };
        // The face before the label (the button builds its label first), a little lower than the label's line so
        // the row keeps the text buttons' height.
        let pixels = (self.state.accounts.first())
            .and_then(|a| self.state.faces.get(&a.uuid))
            .filter(|f| f.len() == 64);
        let side = theme::LABEL.size * theme::LABEL.line * 0.8;
        let el = el
            .flex_row_reverse()
            .gap(space(2))
            .children(pixels.map(|pixels| {
                let face =
                    account::face(Some(pixels), side).debug_selector(|| home::ACCOUNT_FACE.into());
                if inert {
                    face.opacity(theme::DISABLED_OPACITY)
                } else {
                    face
                }
            }));
        self.wired(el, id, cx)
    }

    /// Graj's way to Sterowanie padem: the pad icon and the page's name in the
    /// signed-in line's letters, a focusable link no taller than that line.
    fn home_pad(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = ids::OPEN_PAD;
        let label = t(self.state.lang, Str::PadControls);
        let line = theme::CAPTION.size * theme::CAPTION.line;
        let el = widgets::control(id, self.focused(id), label.into())
            .flex()
            .items_center()
            .gap(space(2))
            .px(space(2))
            .h(rems(line + 0.5))
            .text(theme::CAPTION)
            .text_color(rgb(theme::INK))
            .child(crate::ui::brand::pad_icon(rems(line), theme::INK).flex_none())
            .child(label);
        self.wired(el, id, cx)
    }

    fn login(&self, cx: &mut Context<Self>) -> Div {
        // The failure's next step, when the state offers one, beside the way back; a desktop: the page in the
        // browser with the code copied, and the code alone; the one pressed says so.
        let step = (self.state.login_step().map(|_| ids::LOGIN_STEP).into_iter())
            .chain(
                (self
                    .state
                    .login_copies()
                    .then_some([ids::LOGIN_OPEN, ids::LOGIN_COPY_CODE]))
                .into_iter()
                .flatten(),
            )
            .map(|id| self.button(id, self.login_label(id), cx))
            .collect();
        login::body(
            &self.state,
            self.viewport,
            self.scale(),
            self.art(),
            step,
            self.button(ids::BACK, Str::Back, cx),
            self.rest_mark(),
        )
    }

    fn account(&self, cx: &mut Context<Self>) -> Div {
        let accounts = &self.state.accounts;
        if !self.state.fixed_player && !accounts.is_empty() {
            let rows = accounts
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let i = i as u32;
                    let mut buttons = Vec::new();
                    if a.needs_sign_in {
                        let id = ids::account_signin(i);
                        buttons.push(self.button(id, Str::AccountSignInAgain, cx));
                    }
                    if i > 0 {
                        let id = ids::account_primary(i);
                        buttons.push(self.button(id, Str::AccountMakePrimary, cx));
                    }
                    buttons.push(self.button(ids::account_remove(i), Str::AccountRemove, cx));
                    account::Row {
                        name: a.name.clone(),
                        primary: i == 0,
                        needs_sign_in: a.needs_sign_in,
                        face: self.state.faces.get(&a.uuid).cloned(),
                        buttons,
                    }
                })
                .collect();
            // „Wstecz” first in the row (review item 18).
            let footer = vec![
                self.button(ids::BACK, Str::Back, cx),
                self.button(ids::ACCOUNT_ADD, Str::AccountAdd, cx),
                self.button(crate::library::ids::OPEN_SKINS, Str::LibSkins, cx),
            ];
            return account::list_body(self.state.lang, rows, self.art(), footer);
        }
        let label = account::action_label(accounts);
        let mut actions: Vec<_> = (0..self.state.account_actions())
            .map(|i| self.button(ids::account_action(i as u32), label, cx))
            .collect();
        actions.push(self.button(crate::library::ids::OPEN_SKINS, Str::LibSkins, cx));
        let face = accounts.first().and_then(|a| self.state.faces.get(&a.uuid));
        let info = account::CardInfo {
            lang: self.state.lang,
            accounts,
            face: face.map(Vec::as_slice),
            gamertag: None,
            owns: None,
            wide: false,
        };
        account::body(
            info,
            self.art(),
            actions,
            self.button(ids::BACK, Str::Back, cx),
        )
    }

    fn settings(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = self.state.lang;
        // No reason is needed for a row that is always available.
        let open = |id, label, state: Option<widgets::Rich>, cx: &mut Context<Self>| {
            self.link(id, label, Str::Unavailable, state, cx)
        };
        // What stands behind a row, where it has something true to say: who is signed in,
        // which version this is.
        // (Nobody is "not signed in" before the backend has looked: nothing is said then.)
        // Nobody signed in is said in amber: the game needs a sign-in.
        let who: Option<widgets::Rich> = match self.state.accounts.first() {
            Some(player) => Some(player.name.to_string().into()),
            None if self.state.hero() == crate::state::Hero::Checking => None,
            None => Some(widgets::Rich::new().push(t(lang, Str::NotSignedIn), Tone::Warn)),
        };
        let version = self.update_row_state();
        let language = widgets::choice(
            ids::LANGUAGE,
            self.focused(ids::LANGUAGE),
            RowText::new(t(lang, Str::Language)).compact(self.narrow()),
            t(lang, Str::LanguageName),
        );
        // Two fixed columns (review item 12: rows of 2, 1, 1, 2, 2 and 3 tiles did not read at a glance): on the left
        // the screens and the language, on the right every on/off switch, all drawn alike. No headings: the links
        // (with their arrows) and the switches read apart without them, and a 16:9 screen has no room for them in
        // gaming mode. One focus row is one line of the two columns (the list scrolls by focus row), so Left and
        // Right cross between them.
        let left = [
            open(ids::OPEN_ACCOUNT, Str::Account, who, cx),
            self.wired(language, ids::LANGUAGE, cx),
            open(ids::OPEN_UPDATES, Str::Updates, Some(version), cx),
            // Half the width: the short reason (the long one wrapped to three lines in gaming mode).
            self.link(
                ids::OPEN_STEAM,
                Str::AddToSteam,
                Str::SteamDesktopOnlyShort,
                None,
                cx,
            ),
            open(ids::OPEN_DIAGNOSTICS, Str::Diagnostics, None, cx),
            open(ids::OPEN_ADVANCED, Str::Advanced, None, cx),
        ];
        let mut right = self.support_switches(cx);
        right.push(self.vr_switch(cx));
        right.push(self.discord_switch(cx));
        let left = left.map(|row| self.tighten(row));
        let mut right = right.into_iter().map(|row| self.tighten(row));
        let rows = left
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                // Both cells of a line as tall as the taller item, so the columns' lines stand level.
                let cell = |item: Option<Stateful<Div>>| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .children(item.map(|item| item.w_full().flex_1()))
                };
                div()
                    .id(("settings-line", i))
                    .flex()
                    .gap(space(3))
                    .child(cell(Some(l)))
                    .child(cell(right.next()))
            })
            .collect();
        settings::body(
            rows,
            div()
                .flex()
                .gap(space(4))
                .child(self.button(ids::BACK, Str::Back, cx)),
            self.quit_button(cx),
            &self.scroll,
        )
    }

    /// Ustawienia's „Wsparcie pada”, „Podzielony ekran” and „Gra w sieci LAN”, one under the other in the switches'
    /// column, each with its icon (the version lists show the same three): A or a click switches one (`library::LibraryState::activate` on the hub,
    /// which keeps their logic). „Podzielony ekran” needs the pad: with the pad off it is dimmed and says why.
    fn support_switches(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        use crate::library::ids as lid;
        use crate::ui::brand;
        let lib = &self.state.library;
        let icon_rem = 1.5;
        [
            (
                lid::PAD_SUPPORT,
                Str::LibPadSupport,
                lib.pad_support,
                Ok(Str::LibPadSupportHelp),
                brand::pad_support_icon(rems(icon_rem), theme::INK),
            ),
            (
                lid::SPLIT_SUPPORT,
                Str::LibSplitSupport,
                lib.split_on(),
                if lib.pad_support {
                    Ok(Str::LibSplitSupportHelp)
                } else {
                    Err(Str::LibSplitNeedsPad)
                },
                brand::split_icon(rems(icon_rem), theme::INK),
            ),
            (
                lid::LAN_SUPPORT,
                Str::LibLanSupport,
                lib.lan_support,
                Ok(Str::LibLanSupportHelp),
                brand::lan_icon(rems(icon_rem), theme::INK),
            ),
        ]
        .map(|(id, label, on, help, icon)| self.support_tile(id, label, on, help, icon, cx))
        .into()
    }

    /// Ustawienia's „Wsparcie VR” (off by default), in the switches' column under the three support switches.
    fn vr_switch(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        use crate::library::ids as lid;
        self.support_tile(
            lid::VR_SUPPORT,
            Str::LibVrSupport,
            self.state.library.vr_support,
            Ok(Str::LibVrSupportHelp),
            crate::ui::brand::vr_icon(rems(1.5), theme::INK),
            cx,
        )
    }

    /// Ustawienia's „Status na Discordzie” (on by default), beside Konto: a one-line switch (a tile with its
    /// explanation would make the row taller than the screen has room for on the Deck), the word beside the track.
    fn discord_switch(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = self.state.lang;
        let on = self.state.discord;
        // A switch tile as the support switches are (review item 12: one switch style on the screen).
        let tile = widgets::switch_tile(
            ids::DISCORD,
            self.focused(ids::DISCORD),
            t(lang, Str::DiscordStatus).into(),
            t(lang, if on { Str::On } else { Str::Off }).into(),
            on,
            true,
            crate::ui::brand::status_icon(rems(1.5), theme::INK)
                .flex_none()
                .into_any_element(),
            self.narrow(),
        );
        self.wired(tile, ids::DISCORD, cx)
    }

    /// One support switch tile: its name, the icon, on or off, and what it does (or why it cannot be switched).
    fn support_tile(
        &self,
        id: FocusId,
        label: Str,
        on: bool,
        help: Result<Str, Str>,
        icon: gpui::Svg,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let lang = self.state.lang;
        let word = |on: bool| t(lang, if on { Str::On } else { Str::Off });
        {
            let available = help.is_ok();
            let spoken = match help {
                Ok(help) => format!("{}. {}", word(on), t(lang, help)),
                Err(why) => t(lang, why).to_string(),
            };
            let tile = widgets::switch_tile(
                id,
                self.focused(id),
                t(lang, label).into(),
                spoken.into(),
                on,
                available,
                icon.flex_none().into_any_element(),
                self.narrow(),
            )
            .flex_1()
            .min_w_0();
            self.wired(tile, id, cx)
        }
    }

    /// What Ustawienia's „Aktualizacje” row says behind it: an installed version (in green: done, it runs from the
    /// next start) or an offered one (in amber: something to do), else this one, plain.
    fn update_row_state(&self) -> widgets::Rich {
        let lang = self.state.lang;
        let u = &self.state.update;
        if let Some(v) = &u.installed {
            return widgets::Rich::new()
                .push(i18n::fill(t(lang, Str::UpdateVersion), &[v]), Tone::Ok);
        }
        if let (crate::update::Status::Available, Some(o)) = (&u.status, &u.offer) {
            let text = i18n::fill(t(lang, Str::UpdateAvailable), &[&o.version]);
            return widgets::Rich::new().push(text, Tone::Warn);
        }
        crate::release_version().into()
    }

    /// Aktualizacje: the mode and the channel (choice rows), what the updater last said, its one button and
    /// the way back.
    fn updates(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        use crate::update::{Fail, Status};
        let lang = self.state.lang;
        let u = &self.state.update;
        let mode = widgets::choice(
            ids::UPDATE_MODE,
            self.focused(ids::UPDATE_MODE),
            RowText::new(t(lang, Str::UpdateMode)),
            t(lang, update_mode_label(u.mode)),
        );
        let f = |s: Str, v: &str| i18n::fill(t(lang, s), &[v]);
        let (kind, said): (Notice, String) = match (u.kind, &u.status) {
            (None | Some(pgl_update::InstallKind::Unmanaged), _) => {
                (Notice::Info, t(lang, Str::UpdateUnmanaged).into())
            }
            (_, Status::Idle) if u.mode == pgl_update::Mode::Manual => {
                (Notice::Info, t(lang, Str::UpdateStatusManual).into())
            }
            (_, Status::Idle) => (Notice::Info, t(lang, Str::UpdateStatusIdle).into()),
            (_, Status::Checking) => (Notice::Info, t(lang, Str::UpdateChecking).into()),
            (_, Status::UpToDate) => (Notice::Success, t(lang, Str::UpdateUpToDate).into()),
            (Some(pgl_update::InstallKind::Package), Status::Available) => {
                let v = u.offer.as_ref().map(|o| o.version.as_str()).unwrap_or("");
                (
                    Notice::Info,
                    format!(
                        "{} {}",
                        f(Str::UpdateAvailable, v),
                        t(lang, Str::UpdatePackage)
                    ),
                )
            }
            (_, Status::Available) => {
                let v = u.offer.as_ref().map(|o| o.version.as_str()).unwrap_or("");
                (Notice::Info, f(Str::UpdateAvailable, v))
            }
            (_, Status::Downloading(pct)) => {
                (Notice::Info, f(Str::UpdateDownloading, &pct.to_string()))
            }
            (_, Status::Paused) => (Notice::Info, t(lang, Str::UpdatePaused).into()),
            (_, Status::Installed) => (
                Notice::Success,
                f(Str::UpdateInstalled, u.installed.as_deref().unwrap_or("")),
            ),
            (_, Status::KnownBad(v)) => (Notice::Warning, f(Str::UpdateKnownBad, v)),
            (_, Status::TooOld(v)) => (Notice::Warning, f(Str::UpdateTooOld, v)),
            (_, Status::Failed(fail)) => (
                Notice::Warning,
                t(
                    lang,
                    match fail {
                        Fail::Network => Str::UpdateFailNetwork,
                        Fail::Signature => Str::UpdateFailSignature,
                        Fail::Checksum => Str::UpdateFailChecksum,
                        Fail::Preflight => Str::UpdateFailPreflight,
                        Fail::NotAvailable => Str::UpdateFlatpak,
                        Fail::Portal if self.state.gaming_mode => Str::UpdateFailPortal,
                        Fail::Portal => Str::UpdateFailPortalDesktop,
                        Fail::Disk => Str::UpdateFailDisk,
                    },
                )
                .into(),
            ),
        };
        let version = f(Str::UpdateVersion, crate::release_version());
        let status = widgets::notice(kind, format!("{version} · {said}"))
            .id("update-status")
            .debug_selector(|| UPDATE_STATUS.into());
        // „Wstecz” first in the row (review item 18), then the screen's button and „O launcherze”.
        let mut buttons =
            div()
                .flex()
                .gap(space(4))
                .child(self.squeeze(self.button(ids::BACK, Str::Back, cx)));
        if let Some(action) = self.state.update_action() {
            let label: SharedString = match action {
                crate::state::UpdateAction::Check => t(lang, Str::UpdateCheck).into(),
                crate::state::UpdateAction::Install => {
                    let v = u.offer.as_ref().map(|o| o.version.as_str()).unwrap_or("");
                    f(Str::UpdateInstall, v).into()
                }
                crate::state::UpdateAction::Restart => t(lang, Str::UpdateRestart).into(),
            };
            let button =
                widgets::button(ids::UPDATE_ACTION, self.focused(ids::UPDATE_ACTION), label);
            buttons = buttons.child(self.squeeze(self.wired(button, ids::UPDATE_ACTION, cx)));
        }
        buttons = buttons.child(self.squeeze(self.button(ids::OPEN_ABOUT, Str::About, cx)));
        settings::body(
            vec![self.wired(mode, ids::UPDATE_MODE, cx), status],
            buttons,
            div().id("update-spacer"),
            &self.scroll,
        )
    }

    /// Zaawansowane: the reducer's rows drawn. A tuning row takes the mouse only on its
    /// arrows and on its "Przywróć domyślne"; a row that does something takes it whole.
    fn advanced(&self, cx: &mut Context<Self>) -> Div {
        if self.state.log_open {
            return self.game_log_view(cx);
        }
        let restore_label = t(self.state.lang, Str::RestoreDefault);
        let drawn = advanced::rows(&self.state);
        let names: Vec<SharedString> = drawn.iter().map(|row| row.text.label.clone()).collect();
        // The focused row's place in the list (read-only rows are drawn, never focused).
        // On "Wstecz", under the list, the list shows its end: going past the last row
        // brings the rows that only show a value into view.
        let current = self.state.focus.root().current();
        let focus = match drawn.iter().position(|row| row.id == current) {
            Some(at) => Some(at),
            None if current == ids::BACK => drawn.len().checked_sub(1),
            None => None,
        };
        let rows = drawn
            .into_iter()
            .map(|row| {
                let (id, focused) = (row.id, self.focused(row.id));
                if self.state.read_only(id)
                    && let advanced::Kind::Option { value, .. } = row.kind
                {
                    return advanced::read_only(widgets::option(
                        id,
                        false,
                        row.text,
                        value,
                        None,
                        OptionClicks::default(),
                    ));
                }
                match row.kind {
                    advanced::Kind::Action => {
                        self.wired(widgets::link(id, focused, row.text), id, cx)
                    }
                    advanced::Kind::Option { value, restore } => {
                        let step = |more: bool, cx: &mut Context<Self>| -> Option<OnClick> {
                            Some(Box::new(cx.listener(
                                move |shell, _: &ClickEvent, window, cx| {
                                    shell.dispatch(Msg::Adjust { id, more }, window, cx);
                                },
                            )))
                        };
                        let clicks = OptionClicks {
                            less: step(false, cx),
                            more: step(true, cx),
                            restore: Some(Box::new(cx.listener(
                                move |shell, _: &ClickEvent, window, cx| {
                                    shell.dispatch(Msg::Pointer { id, click: true }, window, cx);
                                },
                            ))),
                        };
                        let row = widgets::option(
                            id,
                            focused,
                            row.text,
                            value,
                            restore.then(|| restore_label.into()),
                            clicks,
                        );
                        self.hovered(row, id, cx)
                    }
                }
            })
            .collect::<Vec<_>>();
        let total = advanced::item_count(&self.state);
        let on_wheel = cx.listener(move |shell, event: &ScrollEvent, window, cx| {
            if shell.advanced_list.wheel(event, window.rem_size(), total) {
                cx.notify();
            }
        });
        // A message that arrives while this screen is open stands beside "Wstecz": over
        // the bottom of the screen, where it is everywhere else, it would cover the list.
        // (The screen as one card has no list: there the message is drawn as everywhere.)
        let toast = (self.state.toast.as_deref())
            .filter(|_| self.lays_out_its_toast(Screen::Advanced))
            .map(|text| Self::toast_notice(self.state.toast_kind, text));
        advanced::body(
            &self.state,
            rows,
            names,
            self.button(ids::BACK, Str::Back, cx),
            toast,
            focus,
            &self.advanced_list,
            self.art(),
            on_wheel,
        )
    }

    fn about(&self, cx: &mut Context<Self>) -> Div {
        about::body(
            self.state.lang,
            self.viewport,
            self.scale(),
            self.button(ids::BACK, Str::Back, cx),
        )
    }

    fn busy(&self, cx: &mut Context<Self>) -> Div {
        let (title, why) = match self.state.stopped {
            Stopped::Busy => (Str::BusyTitle, Str::BusyText),
            Stopped::Broken => (Str::BrokenTitle, Str::ErrCannotStart),
        };
        let lang = self.state.lang;
        let icon = widgets::icon_of(Icon::Warning, theme::WARM, space(10)).into_any_element();
        let card = widgets::card(icon, t(lang, title), t(lang, why)).debug_selector(|| BUSY.into());
        home::stage(
            self.art(),
            home::card_column(
                card.into_any_element(),
                vec![self.button(ids::QUIT, Str::Quit, cx)],
                None,
            ),
        )
    }

    /// The label of a sign-in button (the failure's next step; on a desktop the browser's and the copy button, the
    /// one pressed saying so).
    fn login_label(&self, id: FocusId) -> Str {
        let copied = self.state.copied == Some(id);
        match id {
            ids::LOGIN_STEP => self
                .state
                .login_step()
                .map_or(Str::Back, i18n::next_step_label),
            ids::LOGIN_OPEN if copied => Str::LoginOpened,
            ids::LOGIN_OPEN => Str::LoginOpenBrowser,
            ids::LOGIN_COPY_CODE if copied => Str::LoginCopied,
            ids::LOGIN_COPY_CODE => Str::LoginCopyCode,
            _ => Str::Back,
        }
    }

    /// The first start's setup („Pierwsze uruchomienie”), the step on screen as a card screen: what the step asks,
    /// its answers under it (the recommended one focused), Home's picture beside. The header says which step of how
    /// many (`Heading::Steps`). Every step stands in one column as wide as the sign-in's code, so nothing moves
    /// between the steps.
    fn first_start(&self, cx: &mut Context<Self>) -> Div {
        use crate::settings::SetupStep;
        let lang = self.state.lang;
        let at = self.state.setup().map_or(SetupStep::Language, |s| s.at);
        let signed_in = self.state.setup().and_then(|s| s.signed_in.clone());
        // A body narrower than the column (a small window): the card's mark smaller and its padding less, the answers
        // only as wide as their words, so the question and its answers stand together without scrolling.
        let body_rem =
            self.viewport.width.as_f32() / self.rem() - 2.0 * theme::SAFE_X - SCROLL_STRIP_REM;
        let compact = body_rem < FIRST_START_REM;
        // Never wider than the body less the scrollbar's strip: whether the bar shows must not change where the
        // answers wrap (else the two layouts take turns, a bar on and off every frame).
        let column_rem = FIRST_START_REM.min(body_rem);
        let icon = |kind: Icon, tone: u32| {
            let side = if compact { space(6) } else { space(10) };
            widgets::icon_of(kind, tone, side).into_any_element()
        };
        let card = |icon: AnyElement, title: String, text: String| {
            let card = widgets::card(icon, title, text);
            let card = if compact {
                card.p(space(4)).gap(space(3))
            } else {
                card
            };
            card.debug_selector(|| FIRST_START_CARD.into())
                .into_any_element()
        };
        let answer = |el: Stateful<Div>| {
            if compact {
                el.min_w(space(16)).px(space(3))
            } else {
                el
            }
        };
        let buttons: Vec<Stateful<Div>> = (self.state.setup_buttons().into_iter())
            .map(|id| match id {
                // Two big buttons, each language named in itself: the only thing to do on the first step.
                ids::LANG_PL | ids::LANG_EN => {
                    let lang = if id == ids::LANG_PL {
                        Lang::Pl
                    } else {
                        Lang::En
                    };
                    let el = widgets::button(id, self.focused(id), t(lang, Str::LanguageName))
                        .min_w(if compact { space(40) } else { space(56) })
                        .py(space(4));
                    self.wired(el, id, cx)
                }
                ids::SETUP_STEAM_ADD => answer(self.button(id, Str::Add, cx)),
                ids::SETUP_STEAM_LATER => answer(self.button(id, Str::Later, cx)),
                ids::SETUP_STEAM_NEVER => answer(self.button(id, Str::SteamOfferNever, cx)),
                ids::SETUP_SIGN_IN => answer(self.button(id, Str::SignIn, cx)),
                ids::SETUP_SKIP => answer(self.button(id, Str::SetupSkip, cx)),
                ids::SETUP_DONE => answer(self.button(id, Str::SetupDone, cx)),
                ids::SETUP_NEXT => answer(self.button(id, Str::SetupNext, cx)),
                ids::SETUP_VR_SKIP => answer(self.button(id, Str::SetupVrSkip, cx)),
                ids::LOGIN_STEP | ids::LOGIN_OPEN | ids::LOGIN_COPY_CODE => {
                    answer(self.button(id, self.login_label(id), cx))
                }
                _ => answer(self.button(id, Str::Back, cx)),
            })
            .collect();
        let content = match at {
            // Not a warning: the quiet info mark, as the sign-in's notices.
            SetupStep::Language => card(
                icon(Icon::Info, theme::MUTED),
                t(lang, Str::LanguageChoose).into(),
                t(lang, Str::LanguageLater).into(),
            ),
            SetupStep::Steam => card(
                icon(Icon::Download, theme::BRAND_HI),
                t(lang, Str::SteamOffer).into(),
                t(lang, Str::SteamOfferText).into(),
            ),
            // What VR gives, then Ustawienia's own „Wsparcie VR” tile (the same setting), the answers under them.
            SetupStep::Vr => div()
                .flex()
                .flex_col()
                .w_full()
                .gap(if compact { space(3) } else { space(4) })
                .child(card(
                    crate::ui::brand::vr_icon(
                        if compact { space(6) } else { space(10) },
                        theme::BRAND_HI,
                    )
                    .flex_none()
                    .into_any_element(),
                    t(lang, Str::SetupVrTitle).into(),
                    t(lang, Str::SetupVrText).into(),
                ))
                .child(div().flex().w_full().child(self.vr_switch(cx)))
                .into_any_element(),
            SetupStep::Account if let Some(name) = signed_in => card(
                icon(Icon::Check, theme::TEXT_OK),
                i18n::logged_in_as(lang, &name),
                t(lang, Str::SetupSignedInText).into(),
            ),
            SetupStep::Account if self.state.login == crate::state::LoginView::Idle => card(
                icon(Icon::Person, theme::BRAND_HI),
                t(lang, Str::LoginTitle).into(),
                t(lang, Str::SetupAccountText).into(),
            ),
            // A sign-in under way: the sign-in screen's own code or panel.
            SetupStep::Account => {
                login::content(&self.state, self.viewport, self.scale(), self.rest_mark()).0
            }
        };
        home::stage_beside_growing(
            self.art(),
            FIRST_START_REM,
            if compact {
                home::card_column_spaced(content, buttons, Some(column_rem), space(4), space(3))
            } else {
                home::card_column(content, buttons, Some(column_rem))
            },
        )
    }

    fn diagnostics(&self, cx: &mut Context<Self>) -> Div {
        let lang = self.state.lang;
        if self.state.grid {
            return self.grid(cx);
        }
        if self.state.log_open {
            return self.game_log_view(cx);
        }
        let facts = diagnostics::Facts {
            display: self.display_text(),
            font: i18n::font_line(lang, &self.init.font),
            window: self.window_text(),
            host: i18n::host_line(lang, &self.init.host),
            cpu_idle: self.cpu_idle,
            frames: self.frames.clone(),
        };
        // What the last action here did (the report's path, the hand-over test): a notice
        // across the body's foot, at body size, where a long path has the whole width.
        // With the notice the list of pad events is shorter: on a 16:9 screen ten of them
        // fill the column to the foot, and the notice would cut the last one in half.
        let events = match self.state.diag_status {
            Some(_) => DIAG_EVENTS_WITH_STATUS,
            None => crate::state::RAW_EVENTS_KEPT,
        };
        let status = self.state.diag_status.clone().map(|status| {
            widgets::notice(Notice::Info, status).debug_selector(|| DIAG_STATUS.into())
        });
        let columns = div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap(space(8))
            .child(
                // The four buttons share one width, whatever their labels.
                div()
                    .flex()
                    .flex_col()
                    .gap(space(3))
                    .w(rems(22.))
                    .flex_none()
                    .child(self.button(ids::DIAG_GRID, Str::DiagGrid, cx))
                    .children(
                        (!self.state.lacks.handover)
                            .then(|| self.button(ids::DIAG_HANDOVER, Str::DiagHandover, cx)),
                    )
                    // Once a game has run here: its log.
                    .children(
                        self.state
                            .game_log
                            .is_some()
                            .then(|| self.button(ids::DIAG_GAME_LOG, Str::DiagGameLog, cx)),
                    )
                    .child(self.button(ids::DIAG_REPORT, Str::DiagReport, cx))
                    // A saved report's folder, where folders open (its rows say when).
                    .children(
                        (self.state.rows_for(Screen::Diagnostics).concat())
                            .contains(&ids::DIAG_REPORT_FOLDER)
                            .then(|| self.button(ids::DIAG_REPORT_FOLDER, Str::LibOpenFolder, cx)),
                    )
                    .child(self.button(ids::BACK, Str::Back, cx)),
            )
            .child(diagnostics::facts(lang, &self.state, &facts, events));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space(4))
            .child(columns)
            .children(status)
    }

    /// A log's view: the last game's log (Diagnostics) or one of the game's files (Zaawansowane's „Dzienniki i
    /// awarie”, with the buttons between files and to its folder, and a crash file's cause line on top). Where the
    /// file is, and its last lines (made fit to share, redacted), a window of them that Up and Down and the mouse
    /// wheel move. A log opens on its end, where a crash is told; a crash file on its beginning.
    fn game_log_view(&self, cx: &mut Context<Self>) -> Div {
        let lang = self.state.lang;
        let per_game = self.state.screen() == Screen::Advanced;
        let entry = self.state.shown_log();
        let shareable_path = |path: &std::path::Path| {
            diag::shareable(
                vec![path.display().to_string()],
                Self::home_folder().as_deref(),
                &self.players(),
            )
            .pop()
            .unwrap_or_default()
        };
        let caption = match (per_game, entry) {
            (true, Some(e)) => format!(
                "{}/{} · {} · {}",
                self.state.log_at + 1,
                self.state.log_files.len(),
                t(lang, i18n::log_kind(e.kind)),
                e.name
            ),
            (true, None) => t(lang, Str::AdvLogs).to_string(),
            (false, _) => format!(
                "{}: {}",
                t(lang, Str::DiagGameLog),
                self.state
                    .game_log
                    .as_deref()
                    .map(shareable_path)
                    .unwrap_or_default()
            ),
        };
        let lines = self.state.game_log_lines.as_deref();
        let top = self.state.log_top;
        let body: Div = match lines {
            // The game has no file yet (nothing ran here).
            _ if per_game && entry.is_none() => div().child(t(lang, Str::LogsNone)),
            None => div().child(t(lang, Str::DiagGameLogUnreadable)),
            Some([]) => div().child(t(lang, Str::DiagGameLogEmpty)),
            Some(lines) => div().flex().flex_col().children(
                lines
                    .iter()
                    .skip(top)
                    .take(self.log_lines_shown())
                    .map(|l| div().child(l.clone())),
            ),
        };
        let position = lines.filter(|l| !l.is_empty()).map(|l| {
            format!(
                "{} · {}",
                i18n::game_log_position(lang, top + 1, l.len()),
                t(lang, Str::DiagGameLogScroll)
            )
        });
        let cause = entry.and_then(|e| e.cause.clone()).map(|c| {
            widgets::notice(Notice::Error, format!("{}: {c}", t(lang, Str::LogCause)))
                .debug_selector(|| LOG_CAUSE.into())
        });
        let buttons: Vec<FocusId> = match per_game {
            true => self.state.rows_for(Screen::Advanced).concat(),
            false => vec![ids::BACK],
        };
        let label = |id: FocusId| match id {
            ids::LOG_PREV => Str::LogPrev,
            ids::LOG_NEXT => Str::LogNext,
            ids::LOG_FOLDER => Str::LibOpenFolder,
            _ => Str::Back,
        };
        let on_wheel = cx.listener(|shell, e: &ScrollEvent, window, cx| {
            let dy = e.delta.pixel_delta(px(16.)).y;
            if dy.abs() >= px(1.) {
                // Three lines a notch, as text views scroll.
                let lines = if dy < px(0.) { 3 } else { -3 };
                shell.dispatch(Msg::LogScroll(lines), window, cx);
            }
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space(3))
            // The caption beside the buttons, under them where it has no room (a narrow window): squeezed beside
            // them it wrapped a letter to a line and pushed the log out of the body.
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(space(4))
                    .children(
                        (buttons.into_iter())
                            .map(|id| self.squeeze(self.button(id, label(id), cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(rems(LOG_CAPTION_MIN_REM))
                            .ml(space(2))
                            .text(theme::CAPTION)
                            .text_color(rgb(theme::MUTED))
                            .child(caption),
                    ),
            )
            .children(cause)
            .child(
                div()
                    .id("game-log-lines")
                    .debug_selector(|| GAME_LOG.into())
                    .flex_1()
                    // Never squeezed out by the buttons and the cause (a low window): a few lines, the body
                    // scrolling to them.
                    .min_h(rems(3.0 * theme::CAPTION.size * theme::CAPTION.line))
                    .overflow_hidden()
                    .text(theme::CAPTION)
                    .on_scroll(on_wheel)
                    .child(body),
            )
            .children(position.map(|p| {
                div()
                    .flex_none()
                    .text(theme::CAPTION)
                    .text_color(rgb(theme::MUTED))
                    .child(p)
            }))
    }

    /// The 200-tile grid: a scroll and focus test, and the frame-time measurement.
    fn grid(&self, cx: &mut Context<Self>) -> Div {
        let lang = self.state.lang;
        let current = self.state.focus.current();
        let at = current.index as usize;
        let back = self.button(ids::BACK, Str::Back, cx);
        // Whole rows only: the grid's window is as many rows high as fit the body, and the
        // line under it says how many are left out. The focus scrolls it by whole rows (a
        // row brought into view lands on the window's edge).
        let rem = self.rem();
        let body_rem = self.viewport.height.as_f32() / rem - chrome::AROUND_BODY_REM;
        let shown = diagnostics::grid_rows_shown(body_rem).min(GRID_ROWS);
        let scrolled_rem = -self.scroll.offset().y.as_f32() / rem;
        let (above, below) = diagnostics::grid_rows_left(scrolled_rem, shown, GRID_ROWS);
        let width = GRID_COLS as f32 * diagnostics::TILE_REM.0
            + (GRID_COLS - 1) as f32 * diagnostics::TILE_GAP_REM;
        let rows = (0..GRID_ROWS).map(|r| {
            div()
                .flex()
                .flex_none()
                .gap(space(2))
                .children((0..GRID_COLS).map(|c| {
                    let id = ids::grid((r * GRID_COLS + c) as u32);
                    let focused = current == id;
                    let tile = div()
                        .id(gpui::ElementId::NamedInteger(
                            id.name.into(),
                            u64::from(id.index),
                        ))
                        .debug_selector(move || widgets::selector(id))
                        .w(rems(diagnostics::TILE_REM.0))
                        .h(rems(diagnostics::TILE_REM.1))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius())
                        .border(theme::focus_border())
                        .border_color(rgb(if focused {
                            theme::BRAND_HI
                        } else {
                            theme::CONTROL_LINE
                        }))
                        .bg(rgb(if focused { theme::FOCUS } else { theme::RAISE }))
                        .children(focused.then(|| widgets::focus_ring(theme::BRAND_HI)))
                        .child(format!("{}", id.index + 1));
                    tile.on_hover(cx.listener(move |shell, hovered: &bool, window, cx| {
                        if *hovered {
                            shell.dispatch(Msg::Pointer { id, click: false }, window, cx);
                        }
                    }))
                }))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space(3))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(space(6))
                    .text(theme::CAPTION)
                    .text_color(rgb(theme::MUTED))
                    .child(div().text_color(rgb(theme::INK)).child(back))
                    .child(format!(
                        "{} · {} {}",
                        i18n::grid_position(
                            lang,
                            at / GRID_COLS + 1,
                            GRID_ROWS,
                            at % GRID_COLS + 1,
                            GRID_COLS
                        ),
                        t(lang, Str::DiagFrames),
                        diagnostics::frame_text(&self.frames)
                    )),
            )
            .child(
                // Over the grid's right end: the rows left out above.
                div()
                    .flex_none()
                    .w(rems(width))
                    .max_w_full()
                    .h(rems(1.5))
                    .flex()
                    .items_center()
                    .justify_end()
                    .children(diagnostics::grid_more(lang, above, false)),
            )
            .child(
                div()
                    .id("grid")
                    .debug_selector(|| diagnostics::GRID.into())
                    .flex()
                    .flex_col()
                    .gap(space(2))
                    .flex_none()
                    .h(rems(diagnostics::grid_window_rem(shown)))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .child(
                // Under the grid's right end, as Zaawansowane's line is under its list.
                div()
                    .flex_none()
                    .w(rems(width))
                    .max_w_full()
                    .h(rems(1.5))
                    .flex()
                    .items_center()
                    .justify_end()
                    .children(diagnostics::grid_more(lang, below, true)),
            )
    }

    /// A screen's body.
    fn body(&self, screen: Screen, cx: &mut Context<Self>) -> AnyElement {
        match screen {
            Screen::Home => self.home(cx).into_any_element(),
            Screen::Login => self.login(cx).into_any_element(),
            Screen::Account => self.account(cx).into_any_element(),
            Screen::Settings => self.settings(cx).into_any_element(),
            Screen::Diagnostics => self.diagnostics(cx).into_any_element(),
            Screen::About => self.about(cx).into_any_element(),
            Screen::Updates => self.updates(cx).into_any_element(),
            Screen::Advanced => self.advanced(cx).into_any_element(),
            Screen::Busy => self.busy(cx).into_any_element(),
            Screen::FirstStart => self.first_start(cx).into_any_element(),
            Screen::Library(page) => self.library_page(page, cx),
            Screen::Steam => {
                // The reducer's row, each button with its label.
                let buttons = (self.state.focus.root().rows().concat().into_iter())
                    .map(|id| {
                        let label = match id {
                            ids::STEAM_ADD => steam::add_label(&self.state),
                            ids::STEAM_RETRY => steam::retry_label(&self.state),
                            ids::STEAM_DONE => steam::done_label(&self.state),
                            ids::STEAM_DIAG => Str::Diagnostics,
                            _ => Str::Back,
                        };
                        self.button(id, label, cx)
                    })
                    .collect();
                steam::body(&self.state, buttons, self.art()).into_any_element()
            }
        }
    }

    /// What the pad buttons do on a screen.
    /// Only what really happens is promised: no "A" on an item that ignores it (an
    /// unavailable row, a tile of the grid), no "B" on Home.
    fn hints(&self, screen: Screen) -> Vec<(NavInput, Str)> {
        let focused = self.state.focus.current();
        // What A does on the focused item, by the reducer's one rule; nothing for an item not drawn focused (the
        // pointer focused it and left: A only shows it again, review item 16).
        let accept = (self.state.accept_hint(focused))
            .filter(|_| {
                self.state.shows_focus(focused)
                    || self
                        .pointer_left_at
                        .is_some_and(|t| t.elapsed() < HINT_SETTLE)
            })
            .map(|label| (NavInput::Accept, label));
        // A slider card with a menu: „Y Opcje” after A (notes 16, 19).
        let options =
            (self.state.has_card_menu(focused)).then_some((NavInput::Options, Str::Options));
        let back = Some((NavInput::Back, self.state.back_label()));
        if self.state.modal().is_some() {
            // A dialog's text longer than its window (the update's notes, a long list of what is missing, a pack's
            // plan…): Up and Down scroll it, said first. „Wybierz wersję” and a QR code have no such text.
            let text = (self.state.modal())
                .is_some_and(|m| !matches!(m, Modal::VersionPick | Modal::Qr(_)));
            let scroll = (text && self.notes_scroll.max_offset().y > px(0.5))
                .then_some((NavInput::Move(Dir::Down), Str::Scroll));
            return scroll.into_iter().chain(accept).chain(back).collect();
        }
        if self.state.osk_open() {
            // The keyboard's panel has its own strip.
            return Vec::new();
        }
        // Where Left and Right change the focused row's value, the bar says that first.
        let change =
            (self.state.steps(focused)).then_some((NavInput::Move(Dir::Left), Str::Change));
        match screen {
            // While the game runs only the tile does something (it ends the game, `accept`); elsewhere
            // no button does, and the bar says that in words (`note`). Otherwise A where it starts
            // something, and where it does not (the tile at work) the way on to the items that do. Never
            // an empty row.
            Screen::Home if self.state.game_running => accept.into_iter().collect(),
            // A tab's row whose value Left and Right change (Podzielony ekran's „Gracze”) says so, as the same row
            // does on every other screen.
            Screen::Home if change.is_some() => {
                change.into_iter().chain(accept).chain(options).collect()
            }
            Screen::Home => accept
                .or(Some((NavInput::Move(Dir::Down), Str::Navigate)))
                .into_iter()
                .chain(options)
                .collect(),
            // B quits here too; the one button says so, and A chooses it.
            Screen::Busy => accept.into_iter().collect(),
            // The setup's first step: a language is chosen; B does nothing here (the way on is one of the two).
            Screen::FirstStart if self.state.setup().is_none_or(|s| s.position().0 == 1) => accept
                .into_iter()
                .chain(Some((NavInput::Move(Dir::Left), Str::Navigate)))
                .collect(),
            Screen::Library(page) if crate::library::LibraryState::has_tabs(page) => change
                .into_iter()
                .chain(Some((NavInput::NextTab, Str::LibTabs)))
                .chain(accept)
                .chain(back)
                .collect(),
            // Nowa gra's version row: LB and RB jump ten versions.
            Screen::Library(crate::library::Page::NewGame)
                if focused == crate::library::ids::NEW_VERSION && self.state.steps(focused) =>
            {
                change
                    .into_iter()
                    .chain(Some((NavInput::NextTab, Str::LibPageTen)))
                    .chain(accept)
                    .chain(back)
                    .collect()
            }
            _ => change
                .into_iter()
                .chain(accept)
                .chain(options)
                .chain(back)
                .collect(),
        }
    }

    /// What the hint row says while no button does anything: the game has the pad.
    fn note(&self, screen: Screen) -> Option<Str> {
        (screen == Screen::Home
            && self.state.game_running
            && self.state.modal().is_none()
            && self.hints(screen).is_empty())
        .then_some(Str::GameHasControls)
    }

    /// A whole screen: the frame (header, footer, hints) around its body. Every screen goes
    /// through here, so none can be without the footer.
    pub fn render_screen(&self, screen: Screen, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.state.lang;
        let badge: Option<SharedString> = match self.state.banner {
            Some(banner) => Some(banner.text(lang).into()),
            None => self.state.demo.then(|| t(lang, Str::DemoBadge).into()),
        };
        // Home's header is the product's name as its logo, and so is the header of the
        // screen shown instead of Home when the launcher cannot run; every other screen has
        // a title.
        // The header's room for Home's brand and tabs, in rem: the window less the badge.
        let room = self.viewport.width.as_f32() / self.rem()
            - badge.as_ref().map_or(0.0, |b| library_ui::badge_rem(b));
        let heading = match screen {
            // Too narrow for the lettering and the tabs: the mark alone, then the tabs.
            Screen::Home if room < library_ui::HOME_TABS_BRAND_REM => chrome::Heading::Mark,
            Screen::Home | Screen::Busy => chrome::Heading::Brand,
            // „Pierwsze uruchomienie” and „Krok 1 z 3”; a window too narrow for both keeps the step alone.
            Screen::FirstStart => {
                let (at, of) = self.state.setup().map_or((1, 1), |s| s.position());
                let title = (room >= first_start_header_rem(lang)).then_some(Str::FirstStartTitle);
                chrome::Heading::Steps(title, at, of)
            }
            Screen::Login => login::title(&self.state.login).into(),
            Screen::Library(crate::library::Page::ServerForm)
                if self.state.library.server_form.world.is_some() =>
            {
                Str::LibRenameWorld.into()
            }
            Screen::Library(crate::library::Page::ServerForm)
                if self.state.library.server_form.editing.is_some() =>
            {
                Str::LibEditServer.into()
            }
            Screen::Library(crate::library::Page::WorldTarget)
                if self.state.library.sending_server.is_some() =>
            {
                Str::LibSendServerTitle.into()
            }
            // Paczki z CurseForge / z ATLaunchera: the source the search is of.
            Screen::Library(
                page @ (crate::library::Page::Modpacks | crate::library::Page::ModpackPage),
            ) => {
                use crate::library::addgame::PackSource;
                let list = page == crate::library::Page::Modpacks;
                match (self.state.library.pack_source, list) {
                    (PackSource::CurseForge, true) => Str::LibModpacksCf.into(),
                    (PackSource::CurseForge, false) => Str::LibModpackTitleCf.into(),
                    (PackSource::AtLauncher, true) => Str::LibModpacksAtl.into(),
                    (PackSource::AtLauncher, false) => Str::LibModpackTitleAtl.into(),
                    (PackSource::Modrinth, _) => page.title().into(),
                }
            }
            // Mody, Wersja gry, Światy and Serwery say which game they are about, when there is more than one.
            // Mody's title is the kind it shows: „Shadery”, „Paczki zasobów”.
            Screen::Library(page)
                if page.names_instance()
                    && let Some(name) = self.state.library.chosen_name(lang) =>
            {
                chrome::Heading::Named(self.state.library.page_title(page), name)
            }
            Screen::Library(page @ crate::library::Page::Mods) => {
                self.state.library.page_title(page).into()
            }
            // Zaawansowane is about the game Graj starts: „Zaawansowane – Moja gra” (review 1.0 item 17).
            Screen::Advanced if let Some(name) = self.state.advanced_game(lang) => {
                chrome::Heading::Named(Str::Advanced, name)
            }
            _ => screen.title().into(),
        };
        // Under an open message the whole page is dimmed, the bar too; the message draws
        // the hints itself, lit, in their place (`Shell::modal`).
        let (hints, note) = match self.state.modal() {
            Some(_) => (Vec::new(), None),
            None => (self.hints(screen), self.note(screen)),
        };
        chrome::frame(
            self.state.lang,
            heading,
            badge,
            self.fit_body(screen, self.body(screen, cx)),
            chrome::Hints(&hints, self.state.glyph_style(), Some(&self.hint_click(cx))),
            note,
            // Home's tabs stand in the header, beside the brand: the body stays Graj's
            // stage at every size.
            (screen == Screen::Home).then(|| {
                let glyphs = room >= library_ui::HOME_TABS_GLYPHS_REM;
                let narrow = room < library_ui::HOME_TABS_SHORT_REM;
                self.home_tabs(glyphs, narrow, cx).into_any_element()
            }),
        )
        .into_any_element()
    }

    /// The open message: the whole page dimmed, the bottom bar with it (a lit band under a
    /// dark page fought the message), and over it a panel with the heading (a failure says
    /// what failed), the text and its answers. What the pad buttons do in the message is
    /// drawn over the dimmed page where the bar's hints stand, at the tokens' own contrast:
    /// with the message, the only lit things on the screen.
    /// „Wybierz wersję” over Nowa gra: its title and the versions of the kind chosen in a list
    /// that scrolls inside the panel (the focused one kept in view, `keep_focus_in_view`), over the form under the
    /// scrim. A or a click picks; B, Esc or a click outside the panel leaves the version as it was.
    /// „Dostępna nowa wersja”: the version as the title, what is new one change to a line, „Aktualizuj” and
    /// „Później”. The panel never leaves the window: it stands inside the safe margins above the hints' line, as
    /// wide as the wide dialogs, and only its notes scroll – by the wheel, the scrollbar, and Up and Down of the
    /// pad and the keys (the answers are one row, so those have nothing else to do) – while the title and the
    /// answers stay where they are. Notes that fit are simply shown whole.
    fn update_offer_modal(&self, cx: &mut Context<Self>) -> Div {
        let lang = self.state.lang;
        let offer = self.state.update.offer.as_ref();
        let title = offer
            .map(|o| i18n::fill(t(lang, Str::UpdateOfferTitle), &[&o.version]))
            .unwrap_or_default();
        let notes = offer
            .map(|o| match lang {
                Lang::Pl => i18n::note_lines(&o.changelog_pl),
                Lang::En => i18n::note_lines(&o.changelog_en),
            })
            .unwrap_or_default();
        let listed = notes.len() > 1;
        let empty = notes.is_empty();
        // The frames after the first one (see `notes_frames`).
        let frames = self.notes_frames.clone();
        let settle = gpui::canvas(
            move |_, window, _| {
                let left = frames.get();
                if left > 0 {
                    frames.set(left - 1);
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0();
        // A few short lines keep the common dialog's width; a long note takes the wide one, so fewer lines wrap.
        let long = notes.iter().map(|l| l.chars().count()).sum::<usize>() > NOTES_WIDE_FROM;
        let width = if long {
            theme::DIALOG_WIDE_REM
        } else {
            theme::DIALOG_REM
        };
        let lines = notes.into_iter().enumerate().map(|(i, line)| {
            div()
                .debug_selector(move || format!("{UPDATE_NOTE}-{i}"))
                .w_full()
                .flex()
                .items_start()
                .gap(space(2))
                // A list's mark hangs before its line; one sentence alone has none.
                .children(
                    listed.then(|| div().flex_none().text_color(rgb(theme::MUTED)).child("•")),
                )
                .child(div().flex_1().min_w_0().child(line))
        });
        let bar = widgets::scrollbar(&self.notes_scroll, &self.page_free);
        // The scroll area is a flex item itself, as „Wybierz wersję”'s list is (a percentage height of a panel
        // whose height is only a maximum would resolve to the whole text).
        let text = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .pr(rems(if bar.is_some() { SCROLL_STRIP_REM } else { 0. }))
            .child(
                div()
                    .id("update-notes")
                    .debug_selector(|| UPDATE_NOTES.into())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.notes_scroll)
                    .flex()
                    .flex_col()
                    .gap(space(2))
                    .text(theme::BODY)
                    .children(lines),
            )
            .children(bar);
        let rows: Vec<FocusId> = self.state.focus.top().rows().concat();
        let answers: Vec<_> = (rows.into_iter())
            .map(|id| {
                let label = match id {
                    ids::MODAL_YES => Str::UpdateNow,
                    _ => Str::Later,
                };
                self.answer_fit(self.button(id, label, cx))
            })
            .collect();
        let (data, colour) = widgets::notice_icon(Notice::Info);
        let nudge = (theme::HEADING.size * theme::HEADING.line - 1.5) / 2.0;
        div()
            .debug_selector(|| SCRIM.into())
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(Self::mouse_moved))
            .flex()
            .items_center()
            .justify_center()
            .bg(black().opacity(SCRIM_OPACITY))
            // The panel inside the safe margins, above the hints' line (and as far from the top, so it stays in
            // the middle).
            .px(rems(theme::SAFE_X))
            .pt(rems(self.dialog_top_rem()))
            .pb(rems(theme::SAFE_Y + VERSION_PICK_HINTS_REM))
            .font_family(theme::FONT_FAMILY)
            .text_color(rgb(theme::INK))
            .child(
                div()
                    .debug_selector(|| MODAL.into())
                    .w(rems(width))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .items_start()
                    .gap(space(3))
                    .p(self.dialog_pad())
                    .rounded(theme::radius())
                    .border(theme::thin())
                    .border_color(rgb(theme::LINE))
                    .bg(rgb(theme::SURFACE))
                    .child(widgets::icon(data, colour).flex_none().mt(rems(nudge)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .gap(space(4))
                            .child(
                                div()
                                    .debug_selector(|| widgets::DIALOG_TITLE.into())
                                    .flex_none()
                                    .text(theme::HEADING)
                                    .child(title),
                            )
                            // An offer without notes (a Flatpak's, from the portal): the title and the answers.
                            .children((!empty).then_some(text))
                            .child(settle)
                            .child(
                                div()
                                    .flex_none()
                                    .pt(space(2))
                                    .flex()
                                    .flex_wrap()
                                    .gap(space(4))
                                    .children(answers),
                            ),
                    ),
            )
            .child(
                chrome::hint_row(
                    lang,
                    chrome::Hints(
                        &self.hints(self.state.screen()),
                        self.state.glyph_style(),
                        Some(&self.hint_click(cx)),
                    ),
                    None,
                )
                .debug_selector(|| MODAL_HINTS.into())
                .absolute()
                .right(rems(theme::SAFE_X))
                .bottom(rems(theme::SAFE_Y))
                .text(theme::BODY),
            )
    }

    fn version_pick_modal(&self, cx: &mut Context<Self>) -> Div {
        let lang = self.state.lang;
        let rows: Vec<FocusId> = self.state.focus.top().rows().concat();
        let items: Vec<AnyElement> = (rows.into_iter())
            .map(|id| {
                self.library_item(crate::library::Page::NewGame, id, cx)
                    .w_full()
                    .into_any_element()
            })
            .collect();
        let bar = widgets::scrollbar(&self.pick_scroll, &self.page_free);
        // The scroll area is a flex item itself (a percentage height of a panel whose height is only a maximum
        // would resolve to the whole list).
        let list = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .pr(if bar.is_some() {
                rems(SCROLL_STRIP_REM)
            } else {
                rems(0.)
            })
            .child(
                div()
                    .id("version-pick-list")
                    .debug_selector(|| VERSION_PICK_LIST.into())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.pick_scroll)
                    .flex()
                    .flex_col()
                    .gap(space(2))
                    .children(items),
            )
            .children(bar);
        div()
            .debug_selector(|| SCRIM.into())
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(Self::mouse_moved))
            .flex()
            .items_center()
            .justify_center()
            .bg(black().opacity(SCRIM_OPACITY))
            // A click outside the panel is B (on the scrim itself: a hint's own click, also outside the panel, is
            // not taken twice).
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|shell, _, window, cx| {
                    shell.dispatch(Msg::Hint(NavInput::Back), window, cx);
                }),
            )
            // The panel inside the safe margins, above the hints' line.
            .px(rems(theme::SAFE_X))
            .pt(rems(theme::SAFE_Y))
            .pb(rems(theme::SAFE_Y + VERSION_PICK_HINTS_REM))
            .font_family(theme::FONT_FAMILY)
            .text_color(rgb(theme::INK))
            .child(
                div()
                    .debug_selector(|| MODAL.into())
                    .w(rems(theme::DIALOG_WIDE_REM))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .gap(space(4))
                    .p(space(6))
                    .rounded(theme::radius())
                    .border(theme::thin())
                    .border_color(rgb(theme::LINE))
                    .bg(rgb(theme::SURFACE))
                    // A click inside the panel stays there (the scrim's click is B).
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .debug_selector(|| crate::ui::widgets::DIALOG_TITLE.into())
                            .text(theme::HEADING)
                            .child(t(lang, Str::LibPickVersion)),
                    )
                    // What the icons beside each version mean, as Nowa gra's row says (review 1.0 #25).
                    .child(
                        div()
                            .debug_selector(|| "version-pick-legend".into())
                            .text(theme::CAPTION)
                            .text_color(rgb(theme::MUTED))
                            .child(t(lang, Str::LibGameVersionHelp)),
                    )
                    .child(list)
                    .child(div().flex_none().flex().justify_end().child(
                        widgets::button(VERSION_PICK_CANCEL, false, t(lang, Str::Cancel)).on_click(
                            cx.listener(|shell, _, window, cx| {
                                shell.dispatch(Msg::Hint(NavInput::Back), window, cx);
                            }),
                        ),
                    )),
            )
            .child(
                chrome::hint_row(
                    lang,
                    chrome::Hints(
                        &self.hints(self.state.screen()),
                        self.state.glyph_style(),
                        Some(&self.hint_click(cx)),
                    ),
                    None,
                )
                .debug_selector(|| MODAL_HINTS.into())
                .absolute()
                .right(rems(theme::SAFE_X))
                .bottom(rems(theme::SAFE_Y))
                .text(theme::BODY),
            )
    }

    fn modal(&self, modal: &Modal, cx: &mut Context<Self>) -> Div {
        if let Modal::VersionPick = modal {
            return self.version_pick_modal(cx);
        }
        if let Modal::Qr(page) = modal {
            return self.dialog(self.qr_modal(*page, cx), cx);
        }
        if let Modal::UpdateOffer = modal {
            return self.update_offer_modal(cx);
        }
        let lang = self.state.lang;
        let (kind, title, text): (Notice, Option<Str>, SharedString) = match modal {
            Modal::Failure(failure) => (
                Notice::Error,
                Some(i18n::failure_title(self.state.failed)),
                i18n::failure_text(lang, failure).0.into(),
            ),
            // A question: the heading asks it, the sentence says what happens then.
            Modal::ConfirmLogout => (
                Notice::Info,
                Some(Str::ConfirmLogoutTitle),
                t(lang, Str::ConfirmLogout).into(),
            ),
            Modal::ConfirmRemoveAccount { name, .. } => (
                Notice::Info,
                Some(Str::ConfirmRemoveAccountTitle),
                account::remove_text(lang, name).into(),
            ),
            Modal::OfferSteam => (
                Notice::Info,
                Some(Str::SteamOffer),
                t(lang, Str::SteamOfferText).into(),
            ),
            Modal::ConfirmSteamRestart => (
                Notice::Warning,
                Some(Str::SteamRestartTitle),
                t(lang, Str::SteamRestartText).into(),
            ),
            Modal::ConfirmStopGame => (
                Notice::Warning,
                Some(Str::ConfirmStopTitle),
                t(lang, Str::ConfirmStop).into(),
            ),
            Modal::ConfirmRepair => (
                Notice::Info,
                Some(Str::ConfirmRepairTitle),
                t(lang, Str::ConfirmRepair).into(),
            ),
            Modal::ConfirmRestoreVersions => (
                Notice::Info,
                Some(Str::ConfirmRestoreVersionsTitle),
                t(lang, Str::ConfirmRestoreVersions).into(),
            ),
            Modal::Library(confirm) => {
                let (kind, title, text, _) = library_ui::confirm_text(lang, confirm);
                (kind, Some(title), text.into())
            }
            // Its lines are drawn one under the other (`dialog_lines` below).
            Modal::Missing(_) => (
                Notice::Error,
                Some(Str::MissingTitle),
                SharedString::default(),
            ),
            Modal::Mods(_) => (
                Notice::Error,
                Some(Str::ModsBlockedTitle),
                SharedString::default(),
            ),
            Modal::Info(text) => (Notice::Info, None, text.clone().into()),
            // Drawn by `qr_modal` (returned above).
            Modal::Qr(_) => (Notice::Info, None, SharedString::default()),
            // Drawn by `version_pick_modal` (returned above).
            Modal::VersionPick => (
                Notice::Info,
                Some(Str::LibPickVersion),
                SharedString::default(),
            ),
            // The title says the version (`update_title` below); the text what is new.
            Modal::UpdateOffer => (
                Notice::Info,
                None,
                (self.state.update.offer.as_ref())
                    .map(|o| match lang {
                        Lang::Pl => o.changelog_pl.clone(),
                        Lang::En => o.changelog_en.clone(),
                    })
                    .unwrap_or_default()
                    .into(),
            ),
            Modal::UpdateReady => (Notice::Success, None, t(lang, Str::UpdateReadyText).into()),
            // Biblioteka's „Edytuj: Moja gra”, a slider card's menu its game's name.
            Modal::Card(m) if m.edit => (
                Notice::Info,
                None,
                i18n::fill(t(lang, Str::LibEditTitle), &[m.name.get(lang)]).into(),
            ),
            Modal::Card(m) => (Notice::Info, None, m.name.get(lang).to_string().into()),
        };
        let label = |id: FocusId| match (modal, id) {
            (Modal::Failure(failure), ids::MODAL_STEP) => {
                i18n::next_step_label(i18n::failure_text(lang, failure).1)
            }
            (Modal::OfferSteam, ids::MODAL_YES) => Str::Add,
            (Modal::OfferSteam, ids::MODAL_NO) => Str::Later,
            (Modal::OfferSteam, ids::MODAL_ALT) => Str::SteamOfferNever,
            (Modal::UpdateOffer, ids::MODAL_YES) => Str::UpdateNow,
            (Modal::UpdateReady, ids::MODAL_YES) => Str::UpdateRestart,
            (Modal::UpdateOffer | Modal::UpdateReady, ids::MODAL_NO) => Str::Later,
            (Modal::ConfirmSteamRestart, ids::MODAL_YES) => Str::CloseSteamAndAdd,
            (Modal::ConfirmSteamRestart, ids::MODAL_NO) => Str::Cancel,
            // The question names its own action: „Wyloguj” / „Anuluj”, not „Tak” / „Nie”.
            (Modal::ConfirmLogout, ids::MODAL_YES) => Str::SignOut,
            (Modal::ConfirmLogout, ids::MODAL_NO) => Str::Cancel,
            (Modal::ConfirmRemoveAccount { .. }, ids::MODAL_YES) => Str::LibRemove,
            (Modal::ConfirmRemoveAccount { .. }, ids::MODAL_NO) => Str::Cancel,
            // A shell screen's question names its action too: „Usuń”, „Zainstaluj”.
            (Modal::Library(confirm), ids::MODAL_YES) => library_ui::confirm_text(lang, confirm).3,
            (Modal::Library(confirm), ids::MODAL_NO) => library_ui::cancel_label(confirm),
            (Modal::Library(crate::library::Confirm::RemoveMod(_)), ids::MODAL_ALT) => {
                Str::LibRemoveWithDeps
            }
            (Modal::Library(crate::library::Confirm::RemoveInstance { .. }), ids::MODAL_ALT) => {
                Str::LibMakeOwn
            }
            (Modal::Library(crate::library::Confirm::DeleteWorld { .. }), ids::MODAL_ALT) => {
                Str::LibKeepAndDelete
            }
            (Modal::Library(crate::library::Confirm::UpdateModpack { .. }), ids::MODAL_ALT) => {
                Str::LibUpdatePackStay
            }
            (Modal::Library(crate::library::Confirm::Duplicate { .. }), ids::MODAL_KEEP_WORLDS) => {
                Str::LibCopyWorlds
            }
            (Modal::Library(crate::library::Confirm::Export { .. }), ids::MODAL_KEEP_WORLDS) => {
                Str::LibExportWorlds
            }
            (Modal::Library(_), ids::MODAL_KEEP_WORLDS) => Str::LibKeepWorlds,
            (Modal::Library(_), ids::MODAL_KEEP_SERVERS) => Str::LibKeepServers,
            (Modal::Card(m), id) if ids::MODAL_ITEM.contains(&id) => {
                let at = ids::MODAL_ITEM.iter().position(|f| *f == id).unwrap_or(0);
                match m.items.get(at) {
                    Some(crate::library::CardItem::Play) => Str::Play,
                    Some(crate::library::CardItem::Favourite(true)) => Str::LibFavourite,
                    Some(crate::library::CardItem::Favourite(false)) => Str::LibUnfavourite,
                    Some(crate::library::CardItem::Uninstall) => Str::LibUninstall,
                    Some(crate::library::CardItem::Duplicate) => Str::LibDuplicate,
                    Some(crate::library::CardItem::UpdatePack) => Str::LibUpdatePack,
                    Some(crate::library::CardItem::Export) => Str::LibExport,
                    Some(crate::library::CardItem::Folder) => Str::LibOpenFolder,
                    Some(crate::library::CardItem::Mods) => Str::LibMods,
                    Some(crate::library::CardItem::Shaders) => Str::LibKindShaders,
                    Some(crate::library::CardItem::ResourcePacks) => Str::LibKindPacks,
                    Some(crate::library::CardItem::Version) => Str::LibVersions,
                    Some(crate::library::CardItem::Logo) => Str::LibIcon,
                    Some(crate::library::CardItem::Remove) | None => Str::LibRemove,
                }
            }
            (Modal::Card(_), ids::MODAL_NO) => Str::Cancel,
            (Modal::Library(_), ids::MODAL_ALT) => Str::LibInstallWithIris,
            (Modal::Missing(_) | Modal::Failure(_), ids::MODAL_COPY) => Str::CopyDiag,
            (Modal::ConfirmStopGame, ids::MODAL_YES) => Str::StopGame,
            (Modal::ConfirmStopGame, ids::MODAL_NO) => Str::Cancel,
            (_, ids::MODAL_YES) => Str::Yes,
            (_, ids::MODAL_NO) => Str::No,
            (_, ids::MODAL_OK) => Str::Ok,
            _ => Str::Back,
        };
        let rows: Vec<Vec<FocusId>> = self.state.focus.top().rows().to_vec();
        let width = if rows.iter().map(Vec::len).sum::<usize>() >= 3 {
            theme::DIALOG_WIDE_REM
        } else {
            theme::DIALOG_REM
        };
        let answer = |id: FocusId, cx: &mut Context<Self>| match modal {
            // A fix names what it does: „Cofnij Sodium do 0.9.2”.
            Modal::Mods(b) if ids::MODAL_FIX.contains(&id) => {
                let at = ids::MODAL_FIX.iter().position(|f| *f == id).unwrap_or(0);
                let text = (b.fixes.as_ref())
                    .and_then(|f| f.get(at))
                    .map(|f| i18n::fix_label(lang, f))
                    .unwrap_or_default();
                self.wired(widgets::button(id, self.focused(id), text), id, cx)
            }
            Modal::Mods(_) if id == ids::MODAL_NO => self.button(id, Str::Cancel, cx),
            // „Aktualizuj paczkę” says what it leads to: the pack's version, and the Minecraft versions on a move.
            Modal::Card(m)
                if (ids::MODAL_ITEM.iter().position(|f| *f == id))
                    .and_then(|at| m.items.get(at))
                    == Some(&crate::library::CardItem::UpdatePack)
                    && self.state.library.pack_update_of(&m.instance).is_some() =>
            {
                let lib = &self.state.library;
                let from = (lib.instance_of(&m.instance))
                    .map(|i| i.minecraft.clone())
                    .unwrap_or_default();
                let text = (lib.pack_update_of(&m.instance))
                    .map(|u| library_ui::pack_update_label(lang, &from, u))
                    .unwrap_or_default();
                self.wired(widgets::button(id, self.focused(id), text), id, cx)
            }
            // What to keep says whether it is on (note 20).
            Modal::Library(crate::library::Confirm::RemoveInstance {
                keep_worlds,
                keep_servers,
                ..
            }) if id == ids::MODAL_KEEP_WORLDS || id == ids::MODAL_KEEP_SERVERS => {
                let on = if id == ids::MODAL_KEEP_WORLDS {
                    *keep_worlds
                } else {
                    *keep_servers
                };
                let text = format!(
                    "{}: {}",
                    t(lang, label(id)),
                    t(lang, if on { Str::Yes } else { Str::No })
                );
                self.wired(widgets::button(id, self.focused(id), text), id, cx)
            }
            Modal::Library(
                crate::library::Confirm::Duplicate { worlds, .. }
                | crate::library::Confirm::Export { worlds, .. },
            ) if id == ids::MODAL_KEEP_WORLDS => {
                let text = format!(
                    "{}: {}",
                    t(lang, label(id)),
                    t(lang, if *worlds { Str::Yes } else { Str::No })
                );
                self.wired(widgets::button(id, self.focused(id), text), id, cx)
            }
            _ => self.button(id, label(id), cx),
        };
        // Each focus row on its own line (`widgets::dialog_lines`).
        // In a cramped window the answers are as wide as their words (`answer_fit`).
        let mut answers: Vec<Vec<_>> = (rows.into_iter())
            .map(|row| {
                (row.into_iter())
                    .map(|id| self.answer_fit(answer(id, cx)))
                    .collect()
            })
            .collect();
        // A card's menu (review 1.0 item 14): its last line, „Anuluj” and the item that removes the game, stands
        // under a hairline, the removal at the far end in the danger colour.
        if let Modal::Card(m) = modal
            && let Some(last) = answers.pop()
        {
            let mut last = last.into_iter();
            let cancel = last.next();
            let remove = last.next().map(|b| b.text_color(rgb(theme::TEXT_DANGER)));
            let has_lines = !m.lines().0.is_empty();
            if has_lines {
                answers.push(vec![
                    div()
                        .id("card-menu-rule")
                        .debug_selector(|| CARD_MENU_RULE.into())
                        .w_full()
                        .h(theme::thin())
                        .bg(rgb(theme::LINE)),
                ]);
            }
            answers.push(
                (cancel.into_iter())
                    .chain(remove.is_some().then(|| div().id("card-menu-gap").flex_1()))
                    .chain(remove)
                    .collect(),
            );
        }
        // The frames after the first one: the scrollbar and the „Przewiń” hint read the text's overflow, known
        // only once it has been laid out (as the update dialog's notes).
        let frames = self.notes_frames.clone();
        let settle = gpui::canvas(
            move |_, window, _| {
                let left = frames.get();
                if left > 0 {
                    frames.set(left - 1);
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0();
        let bar = widgets::scrollbar(&self.notes_scroll, &self.page_free);
        div()
            .debug_selector(|| SCRIM.into())
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(Self::mouse_moved))
            .flex()
            .items_center()
            .justify_center()
            // Deep enough that what is behind reads as a page, not as text cut by the panel.
            .bg(black().opacity(SCRIM_OPACITY))
            // Every dialog as the update's: the panel inside the safe margins, above the hints' line (and as far
            // from the top, so it stays in the middle); a long text scrolls inside it.
            .px(rems(theme::SAFE_X))
            .pt(rems(self.dialog_top_rem()))
            .pb(rems(theme::SAFE_Y + VERSION_PICK_HINTS_REM))
            .font_family(theme::FONT_FAMILY)
            .text_color(rgb(theme::INK))
            .child(settle)
            .child(
                widgets::dialog_lines(
                    kind,
                    match modal {
                        Modal::UpdateOffer => (self.state.update.offer.as_ref()).map(|o| {
                            i18n::fill(t(lang, Str::UpdateOfferTitle), &[&o.version]).into()
                        }),
                        Modal::UpdateReady => (self.state.update.installed.as_ref())
                            .map(|v| i18n::fill(t(lang, Str::UpdateReadyTitle), &[v]).into()),
                        _ => title.map(|title| t(lang, title).into()),
                    },
                    match modal {
                        Modal::Missing(missing) => (i18n::missing_lines(lang, missing).into_iter())
                            .map(SharedString::from)
                            .collect(),
                        Modal::Mods(b) => {
                            let mut lines: Vec<String> = (b.findings.first().into_iter())
                                .map(|f| i18n::finding_line(lang, f))
                                .collect();
                            // After a failed first start: what Fabric said, or that it failed.
                            if b.findings.is_empty() {
                                lines.push(match self.state.crash_why.as_deref() {
                                    Some(why) => {
                                        format!("{} {why}", t(lang, Str::FabricRefused))
                                    }
                                    None => t(lang, Str::ModsAfterFailure).to_string(),
                                });
                            }
                            lines.extend(b.notes.iter().map(|n| match lang {
                                Lang::Pl => n.pl.clone(),
                                Lang::En => n.en.clone(),
                            }));
                            if b.findings.len() > 1 {
                                lines.push(match lang {
                                    Lang::Pl => format!("(i jeszcze {})", b.findings.len() - 1),
                                    Lang::En => format!("(and {} more)", b.findings.len() - 1),
                                });
                            }
                            lines.push(
                                t(
                                    lang,
                                    match &b.fixes {
                                        None => Str::ModsFixSearching,
                                        Some(f) if f.is_empty() => Str::ModsFixNone,
                                        Some(_) => Str::ModsFixChoose,
                                    },
                                )
                                .to_string(),
                            );
                            lines.into_iter().map(SharedString::from).collect()
                        }
                        // A plan or a pack lists its items one per line.
                        _ => (text.split('\n'))
                            .map(|l| SharedString::from(l.to_string()))
                            .collect(),
                    },
                    answers,
                    &self.notes_scroll,
                    bar,
                    SCROLL_STRIP_REM,
                    self.cramped(),
                )
                .debug_selector(|| MODAL.into())
                .w(rems(width))
                .max_w_full()
                .max_h_full()
                .p(self.dialog_pad())
                .rounded(theme::radius())
                .border(theme::thin())
                .border_color(rgb(theme::LINE))
                .bg(rgb(theme::SURFACE)),
            )
            .child(
                // Where the bar's hints stand: the right safe margin, the bar's line.
                chrome::hint_row(
                    lang,
                    chrome::Hints(
                        &self.hints(self.state.screen()),
                        self.state.glyph_style(),
                        Some(&self.hint_click(cx)),
                    ),
                    None,
                )
                .debug_selector(|| MODAL_HINTS.into())
                .absolute()
                .right(rems(theme::SAFE_X))
                .bottom(rems(theme::SAFE_Y))
                .text(theme::BODY),
            )
    }

    /// Whether `screen` lays a short message out itself, so that it is not drawn over the
    /// bottom of the screen as well: Home under its column, Zaawansowane beside its
    /// "Wstecz" while it shows a list (as one card, with nothing to tune, it does not).
    fn lays_out_its_toast(&self, screen: Screen) -> bool {
        match screen {
            // Graj lays it out under its column; Home's other tabs (Profil) take the overlay
            // every other screen has.
            Screen::Home => self.state.home_tab == crate::state::HomeTab::Play,
            Screen::Advanced => !self.state.advanced_rows().is_empty(),
            _ => false,
        }
    }

    /// A short message as it is drawn, wherever it stands.
    fn toast_notice(kind: ToastKind, text: &str) -> Div {
        let kind = match kind {
            ToastKind::Info => Notice::Info,
            ToastKind::Warning => Notice::Warning,
            ToastKind::Error => Notice::Error,
        };
        widgets::notice(kind, text.to_string()).debug_selector(|| TOAST.into())
    }

    /// A short message over the bottom of the screen; it goes by itself.
    fn toast(kind: ToastKind, text: &str) -> Div {
        div()
            .absolute()
            .left_0()
            .right_0()
            // Clear of the bottom bar: the safe margin, the bar and its gap.
            .bottom(rems(theme::SAFE_Y + 4.0))
            .flex()
            .justify_center()
            .px(rems(theme::SAFE_X))
            .font_family(theme::FONT_FAMILY)
            .child(Self::toast_notice(kind, text).max_w(rems(COLUMN_REM)))
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The clips move only while the window is the active one, no game runs and reduced motion is off; else they
        // hold (their decoder threads park) and show the pack's still.
        let motion = window.is_window_active() && !cx.reduce_motion() && !self.state.game_running;
        self.clips.get_mut().begin(motion);
        let root = self.render_root(window, cx);
        self.clips_after_render(window, cx);
        root
    }
}

impl Shell {
    /// After a frame is built: the clips shown in it play, the others go, and their GPU images are dropped; the
    /// frame clock runs while a clip plays or prepares.
    fn clips_after_render(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let clips = self.clips.get_mut();
        let busy = clips.after_render(Instant::now(), &mut |image| {
            let _ = window.drop_image(image);
        });
        if busy && !clips.armed {
            clips.armed = true;
            cx.on_next_frame(window, |shell, window, cx| shell.clips_tick(window, cx));
        }
    }

    /// On the window's frame clock (vsync): a clip with a new frame due redraws the window (which arms the clock
    /// again); otherwise the clock is armed again without a redraw while any clip plays, and stops when none does.
    fn clips_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let clips = self.clips.get_mut();
        clips.armed = false;
        if clips.tick(Instant::now()) {
            cx.notify();
        } else if clips.busy() {
            clips.armed = true;
            cx.on_next_frame(window, |shell, window, cx| shell.clips_tick(window, cx));
        }
    }

    /// The picture on pack `key`'s card: its clip (or the clip's still) when the clip's files are in the cache.
    pub(crate) fn clip_picture(&self, key: &str) -> Option<Arc<RenderImage>> {
        self.clips.borrow_mut().picture(key)
    }

    fn render_root(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.viewport = window.viewport_size();
        self.scale_factor = window.scale_factor();
        let view = (
            self.state.screen(),
            self.state.home_tab,
            self.state.focus.current(),
        );
        if let Some(last) = self.last_view.replace(view)
            && last != view
        {
            let moved = (last.0, last.1) != (view.0, view.1);
            if moved {
                self.body_scroll.set_offset(gpui::Point::default());
                home::forget_column_high();
                // A new screen or tab starts at its focus, whoever opened it; its slider too.
                self.page_free.set(false);
                self.slider_first.set(None);
            }
            if (moved || !self.pointer_focus) && self.state.modal().is_none() {
                self.keep_focus_in_view();
            }
            // „Wybierz wersję”: its own list, one version a row (the body behind it stays); on opening too, by a
            // click as well (it opens on the version chosen, which may be far down).
            let opened = last.2.name != crate::library::ids::pick_version(0).name;
            if (opened || (!self.pointer_focus && !self.page_free.get()))
                && matches!(self.state.modal(), Some(Modal::VersionPick))
            {
                self.pick_scroll
                    .scroll_to_item(self.state.focus.top().row_of_current());
            }
        }
        if !std::mem::replace(&mut self.drawn, true)
            && let Some(updates) = &self.init.updates
        {
            // The shell is up: a new version marks itself healthy (no rollback).
            updates.send(crate::update::Request::Healthy);
        }
        // A split session's sway fills the launcher's output, in device pixels: the launcher's monitor on a desktop
        // (its window is smaller there; TV PC desktop mode: a 1280x720 sway window on a 1920x1080
        // screen), the full-screen window in gaming mode.
        let device = |v: Pixels| (v.as_f32() * self.scale_factor).round().max(1.0) as u32;
        let screen = (!self.state.gaming_mode)
            .then(|| window.display(cx).map(|d| d.bounds().size))
            .flatten()
            .unwrap_or(self.viewport);
        self.state
            .set_screen_px((device(screen.width), device(screen.height)));
        // Profil's two columns are the window's: Left and Right step between them only while they are drawn.
        let wide = self.profile_wide();
        self.state.set_profile_wide(wide);
        // Single play in gaming mode opens the game at this size (`launch::gaming_window_args`): the launcher is full
        // screen there, so its window is the screen, in device pixels like split's tiles.
        if self.state.gaming_mode {
            pgl_core::launch::set_gaming_screen(self.state.outer_px.0, self.state.outer_px.1);
        }
        window.set_rem_size(px(self.rem()));
        if self.state.gaming_mode && self.state.split_running && self.state.game_running {
            // Gaming mode while a split session runs: the launcher draws nothing (one window less under Steam's
            // gamescope); it comes back with the summary.
            return div().size_full().bg(rgb(0x000000)).into_any_element();
        }
        let layout = (self.viewport, self.rem());
        if self.laid_out.replace(layout) != Some(layout) {
            // A new size or scale (on Wayland the real scale arrives after the first
            // frames): the list starts from its top again and the focused row is brought
            // into view, so an offset measured for the old size never stays.
            self.scroll.set_offset(gpui::Point::default());
            self.body_scroll.set_offset(gpui::Point::default());
            self.advanced_list.reset();
            self.page_free.set(false);
            self.keep_focus_in_view();
        }
        // Home and the screens built like it show the castle (Zaawansowane only while it
        // has no settings to show).
        if matches!(
            self.state.screen(),
            Screen::Home
                | Screen::Login
                | Screen::Account
                | Screen::Busy
                | Screen::FirstStart
                | Screen::Advanced
                | Screen::Steam
        ) {
            self.refresh_art(window, cx);
        }
        self.refresh_skin_picture(window, cx);
        if !self.focus_handle.is_focused(window) {
            // Something took GPUI's focus (a click outside, a closed child): take it back, or
            // the keyboard would be dead.
            window.focus(&self.focus_handle, cx);
        }
        if self.state.grid {
            // Frame times are measured only while the grid is open, so idle stays idle.
            let now = Instant::now();
            if let Some(prev) = self.last_frame {
                self.frames.push(now.duration_since(prev));
            }
            self.last_frame = Some(now);
            window.request_animation_frame();
        }
        let modal = self.state.modal().cloned().map(|m| self.modal(&m, cx));
        let kind = self.state.toast_kind;
        // Zaawansowane lays the message out itself, beside its "Wstecz", and Home under its
        // column.
        let toast = (self.state.toast.as_deref())
            .filter(|_| !self.lays_out_its_toast(self.state.screen()))
            .map(|text| Self::toast(kind, text));
        let viewport = [self.viewport.width.as_f32(), self.viewport.height.as_f32()];
        let rig = (self.rig.as_ref()).map(|rig| rig.recorder(&self.state, viewport, self.rem()));
        let osk = self.osk_panel(cx);
        let key_context = if self.state.focused_field().is_some() {
            "Launcher field"
        } else {
            KEY_CONTEXT
        };
        div()
            .key_context(key_context)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|shell, ev: &gpui::KeyDownEvent, window, cx| {
                shell.on_key(ev, window, cx);
            }))
            // The wheel or a touchpad anywhere: the page is the mouse's until a key or the pad moves (every list's
            // own scroll sees the event too; GPUI's does not stop it).
            .on_scroll(cx.listener(|shell, _: &ScrollEvent, _, _| {
                shell.page_free.set(true);
            }))
            .on_action(cx.listener(|shell, _: &JumpFirst, window, cx| {
                shell.on_jump(false, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &JumpLast, window, cx| {
                shell.on_jump(true, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &TabNext, window, cx| {
                shell.on_tab(true, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &TabPrev, window, cx| {
                shell.on_tab(false, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &NavUp, window, cx| {
                shell.on_input(NavInput::Move(Dir::Up), window, cx);
            }))
            .on_action(cx.listener(|shell, _: &NavDown, window, cx| {
                shell.on_input(NavInput::Move(Dir::Down), window, cx);
            }))
            .on_action(cx.listener(|shell, _: &NavLeft, window, cx| {
                shell.on_input(NavInput::Move(Dir::Left), window, cx);
            }))
            .on_action(cx.listener(|shell, _: &NavRight, window, cx| {
                shell.on_input(NavInput::Move(Dir::Right), window, cx);
            }))
            .on_action(cx.listener(|shell, _: &Accept, window, cx| {
                shell.on_input(NavInput::Accept, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &Back, window, cx| {
                shell.on_input(NavInput::Back, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &PrevTab, window, cx| {
                shell.on_input(NavInput::PrevTab, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &NextTab, window, cx| {
                shell.on_input(NavInput::NextTab, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &Options, window, cx| {
                shell.on_input(NavInput::Options, window, cx);
            }))
            // The mouse's back button: B, as the mouse (Wstecz wherever B goes back).
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|shell, _, window, cx| {
                    shell.dispatch(Msg::Hint(NavInput::Back), window, cx);
                }),
            )
            .on_mouse_move(cx.listener(Self::mouse_moved))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|shell, ev: &gpui::MouseUpEvent, window, cx| {
                    if shell.skin_drag.is_some() {
                        shell.drag_skin(ev.position, None, window, cx);
                    }
                }),
            )
            .relative()
            .size_full()
            .child(self.render_screen(self.state.screen(), cx))
            .children(osk)
            .children(toast)
            .children(modal)
            .child(self.reveal())
            .children(rig)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod scroll_tests;
    mod sideways_tests;

    /// The samples, with the real skin service over a fixture jar (plain colours in the game's
    /// layout), so Skórka and Home's face have skins to draw.
    fn test_services() -> crate::library::Services {
        static DIR: std::sync::LazyLock<tempfile::TempDir> = std::sync::LazyLock::new(|| {
            let dir = tempfile::tempdir().unwrap();
            crate::library::skins::fixture_jar(&dir.path().join("26.3.jar"), &["steve", "alex"])
                .unwrap();
            dir
        });
        let jar = DIR.path().join("26.3.jar");
        let svc = crate::library::Services::fake();
        let skins = crate::library::skins::GameSkins::new(
            Arc::new(move || Some(jar.clone())),
            DIR.path(),
            Vec::new(),
            svc.lang.clone(),
        );
        crate::library::Services {
            skins: Arc::new(skins),
            ..svc
        }
    }
    use crate::backend::{Failure, FakeBackend, JavaTile, Origin, PlayerSummary};
    use crate::settings::AppSettings;
    use crate::ui::test_host;
    use gpui::{Bounds, Entity, Modifiers, TestAppContext, VisualTestContext, size};
    use pgl_core::ErrorKind;
    use std::sync::atomic::AtomicU32;

    /// What a test keeps of the things it handed to the shell.
    struct Rig {
        fake: FakeBackend,
        shutdowns: Arc<AtomicU32>,
        paused: Arc<AtomicBool>,
        raw: Arc<AtomicBool>,
    }

    fn rig_and_init() -> (Rig, ShellInit) {
        let rig = Rig {
            fake: FakeBackend::default(),
            shutdowns: Arc::new(AtomicU32::new(0)),
            paused: Arc::new(AtomicBool::new(false)),
            raw: Arc::new(AtomicBool::new(false)),
        };
        let shutdowns = rig.shutdowns.clone();
        let init = ShellInit {
            host: HostInfo::from_sources(|_| None, |_| None, |_| None),
            layout: Layout::new("/nonexistent/pgl-test"),
            display: "X11",
            compositor: "X11",
            font: theme::FontStatus {
                family: theme::FONT_FAMILY,
                loaded: true,
            },
            pad_paused: rig.paused.clone(),
            window_active: Arc::new(AtomicBool::new(true)),
            raw_pad: rig.raw.clone(),
            osk_pad: Arc::new(AtomicBool::new(false)),
            shutdown: Arc::new(move || {
                shutdowns.fetch_add(1, Ordering::SeqCst);
            }),
            library: Some(test_services()),
            updates: None,
            discord: None,
        };
        (rig, init)
    }

    fn open(
        cx: &mut TestAppContext,
        state: AppState,
    ) -> (Entity<Shell>, &mut VisualTestContext, Rig) {
        cx.update(bind_keys);
        let (rig, init) = rig_and_init();
        let backend: Rc<dyn Backend> = Rc::new(rig.fake.clone());
        let before = cx.windows();
        let (shell, cx) =
            cx.add_window_view(|window, cx| Shell::new(state, backend, init, window, cx));
        test_host::close(cx, before);
        cx.run_until_parked();
        (shell, cx, rig)
    }

    /// Opens the shell at a size and scale and draws it once.
    fn show(
        cx: &mut TestAppContext,
        state: AppState,
        viewport: Size<Pixels>,
        scale: f32,
    ) -> (Entity<Shell>, &mut VisualTestContext, Rig) {
        let (shell, cx, rig) = open(cx, state);
        shell.update(cx, |shell, _| shell.scale_override = Some(scale));
        cx.simulate_resize(viewport);
        cx.run_until_parked();
        draw(cx);
        (shell, cx, rig)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// A test that shows hundreds of states keeps one window: the test app draws every open dirty window after every
    /// step, and with the earlier ones left open the layout tests took ten times as long.
    #[test]
    fn a_shown_state_closes_the_one_before() {
        test_host::run(|cx| {
            for _ in 0..3 {
                let (shell, cx, _) = show(cx, fresh(), size(px(1280.), px(800.)), 1.0);
                assert_eq!(cx.windows().len(), 1);
                assert_eq!(shell.read_with(cx, |s, _| s.scale_override), Some(1.0));
            }
        });
    }

    fn fresh() -> AppState {
        AppState::new(&AppSettings::default())
    }

    fn signed_in() -> AppState {
        let mut state = fresh();
        state.update(Msg::Backend(BackendEvent::Accounts(vec![PlayerSummary {
            name: "Gracz_Demo".into(),
            uuid: "0".into(),
            needs_sign_in: false,
        }])));
        state.update(Msg::Backend(BackendEvent::Home(JavaTile::Ready {
            version: "26.3".into(),
        })));
        let config = pgl_core::InstanceConfig {
            fabric_loader: Some("0.20.1".into()),
            ..pgl_core::InstanceConfig::new("main", "26.3")
        };
        let host = HostInfo::from_sources(|_| None, |_| None, |_| None);
        state.update(Msg::Backend(BackendEvent::Instance(config, host, None)));
        state
    }

    fn at(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Screen, FocusId) {
        shell.read_with(cx, |s, _| (s.state.screen(), s.state.focus.current()))
    }

    #[gpui::test]
    fn the_shell_asks_the_backend_where_things_stand(cx: &mut TestAppContext) {
        let (_, _, rig) = open(cx, fresh());
        assert_eq!(*rig.fake.sent.borrow(), [Cmd::Refresh]);
    }

    #[gpui::test]
    fn keyboard_and_pad_reach_same_state(cx: &mut TestAppContext) {
        // The keyboard, one key at a time.
        let mut by_keys = Vec::new();
        {
            let (shell, cx, _) = open(cx, signed_in());
            for key in [
                "down",
                "right",
                "enter",
                "space",
                "backspace",
                "escape",
                "right",
            ] {
                cx.simulate_keystrokes(key);
                by_keys.push(at(&shell, cx));
            }
        }
        // The same inputs as the pad sends them, in a second window.
        let (tx, rx) = async_channel::unbounded();
        let (shell, cx, _) = open(cx, signed_in());
        shell.update_in(cx, |shell, window, cx| shell.drain_pads(rx, window, cx));
        let mut by_pad = Vec::new();
        for input in [
            NavInput::Move(Dir::Down),
            NavInput::Move(Dir::Right),
            NavInput::Accept,
            NavInput::Accept,
            NavInput::Back,
            NavInput::Back,
            NavInput::Move(Dir::Right),
        ] {
            tx.send_blocking(PadEvent::Nav(input)).unwrap();
            cx.run_until_parked();
            by_pad.push(at(&shell, cx));
        }
        assert_eq!(by_keys, by_pad);
        assert_eq!(
            by_keys,
            [
                (Screen::Home, ids::ACCOUNT),
                (Screen::Home, ids::SETTINGS),
                (Screen::Settings, ids::OPEN_ACCOUNT),
                (Screen::Account, ids::ACCOUNT_ADD),
                (Screen::Settings, ids::OPEN_ACCOUNT),
                (Screen::Home, ids::SETTINGS),
                (Screen::Home, ids::QUIT),
            ]
        );

        // And `on_input` is the same door.
        shell.update_in(cx, |shell, window, cx| {
            shell.on_input(NavInput::Move(Dir::Left), window, cx);
            shell.on_input(NavInput::Accept, window, cx);
        });
        assert_eq!(at(&shell, cx), (Screen::Settings, ids::OPEN_ACCOUNT));
    }

    #[gpui::test]
    fn a_text_field_takes_the_typing_keys_and_page_down_still_switches_tabs(
        cx: &mut TestAppContext,
    ) {
        use crate::library::{ModsTab, Page, ids as lid};
        let mut state = signed_in();
        state.open(Screen::Library(Page::Mods));
        let (shell, cx, _) = open(cx, state);
        draw(cx);
        // Off a field E is still the next tab.
        cx.simulate_keystrokes("e down");
        draw(cx);
        assert_eq!(at(&shell, cx), (Screen::Library(Page::Mods), lid::SEARCH));
        cx.simulate_input("qe ą");
        let text = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |s, _| s.state.library.search.text().to_string())
        };
        assert_eq!(text(cx), "qe ą", "Q, E and Space type in a field");
        cx.simulate_keystrokes("backspace left backspace");
        assert_eq!(text(cx), "q ", "Backspace deletes, Left moves the caret");
        cx.simulate_keystrokes("shift-x end");
        assert_eq!(text(cx), "qX ");
        let tab = |cx: &mut VisualTestContext| shell.read_with(cx, |s, _| s.state.library.mods_tab);
        assert_eq!(tab(cx), ModsTab::Browse);
        cx.simulate_keystrokes("pageup");
        assert_eq!(tab(cx), ModsTab::Installed, "Page Up still switches tabs");
        assert!(shell.read_with(cx, |s, _| !s.state.osk_open()));
    }

    #[gpui::test]
    fn tab_and_shift_tab_walk_the_focus_also_out_of_a_text_field(cx: &mut TestAppContext) {
        // Audit item 1, keyboard only: Tab leaves Mody's search field (nothing typed into it), Shift+Tab comes back.
        use crate::library::{Page, ids as lid};
        let mut state = signed_in();
        state.open(Screen::Library(Page::Mods));
        let (shell, cx, _) = open(cx, state);
        draw(cx);
        cx.simulate_keystrokes("e down");
        assert_eq!(at(&shell, cx), (Screen::Library(Page::Mods), lid::SEARCH));
        cx.simulate_keystrokes("tab");
        draw(cx);
        let (screen, after) = at(&shell, cx);
        assert_eq!(screen, Screen::Library(Page::Mods));
        assert_ne!(after, lid::SEARCH, "Tab leaves the field");
        assert_eq!(
            shell.read_with(cx, |s, _| s.state.library.search.text().to_string()),
            ""
        );
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(at(&shell, cx), (Screen::Library(Page::Mods), lid::SEARCH));
    }

    #[gpui::test]
    fn the_clipboard_keys_work_in_a_text_field(cx: &mut TestAppContext) {
        // Audit item 5: Ctrl+A selects, Ctrl+C copies, Ctrl+X cuts, Ctrl+V pastes (one line, the blanks around it
        // gone), Shift+Insert pastes too; AltGr (Ctrl+Alt) still types its letter.
        use crate::library::{Page, ids as lid};
        let mut state = signed_in();
        state.open(Screen::Library(Page::Mods));
        let (shell, cx, _) = open(cx, state);
        draw(cx);
        cx.simulate_keystrokes("e down");
        assert_eq!(at(&shell, cx), (Screen::Library(Page::Mods), lid::SEARCH));
        let text = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |s, _| s.state.library.search.text().to_string())
        };
        let clip = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
        };
        cx.simulate_input("sodium");
        cx.simulate_keystrokes("ctrl-a ctrl-c");
        assert_eq!(clip(cx).as_deref(), Some("sodium"));
        cx.simulate_keystrokes("ctrl-x");
        assert_eq!(text(cx), "", "Ctrl+X cut the selection");
        assert_eq!(clip(cx).as_deref(), Some("sodium"));
        cx.update(|_, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("  iris\nshaders ".into()))
        });
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(text(cx), "iris shaders");
        cx.simulate_keystrokes("shift-home shift-insert");
        assert_eq!(
            text(cx),
            "iris shaders",
            "Shift+Insert pastes over the selection"
        );
        cx.simulate_keystrokes("ctrl-alt-a");
        assert_eq!(at(&shell, cx).1, lid::SEARCH);
    }

    #[gpui::test]
    fn the_keyboards_own_line_shows_the_selection_it_types_over(cx: &mut TestAppContext) {
        // A selection made with Ctrl+A stays when the on-screen keyboard opens: its own line draws it as the
        // field does, so the next key's replacing it is seen (gap carried over from inputfix's item 5).
        use crate::library::{Page, ids as lid};
        let mut state = signed_in();
        state.open(Screen::Library(Page::Mods));
        let (shell, cx, _) = open(cx, state);
        draw(cx);
        cx.simulate_keystrokes("e down");
        assert_eq!(at(&shell, cx), (Screen::Library(Page::Mods), lid::SEARCH));
        cx.simulate_input("sodium");
        cx.simulate_keystrokes("ctrl-a");
        shell.update_in(cx, |shell, window, cx| {
            shell.dispatch(Msg::Pad(PadEvent::Nav(NavInput::Accept)), window, cx);
        });
        draw(cx);
        assert!(shell.read_with(cx, |s, _| s.state.osk_open()));
        let osk = |end: &str| leak(format!("{}-{end}", widgets::selector(osk_ui::OSK_FIELD)));
        let field = |end: &str| leak(format!("{}-{end}", widgets::selector(lid::SEARCH)));
        let line = test_host::bounds(cx, osk("text"));
        let selection = test_host::bounds(cx, osk("selection"));
        assert!(inside(selection, line), "{selection:?} in {line:?}");
        assert!(test_host::try_bounds(cx, osk("caret")).is_none());
        assert!(test_host::try_bounds(cx, field("selection")).is_some());
        shell.update_in(cx, |shell, window, cx| {
            shell.dispatch(Msg::OskKey { row: 1, col: 0 }, window, cx);
        });
        draw(cx);
        let text = shell.read_with(cx, |s, _| s.state.library.search.text().to_string());
        assert_eq!(
            text.chars().count(),
            1,
            "the key replaced the selection: {text:?}"
        );
        assert!(test_host::try_bounds(cx, osk("selection")).is_none());
        let caret = test_host::bounds(cx, osk("caret"));
        assert!(inside(caret, line), "{caret:?} in {line:?}");
    }

    #[gpui::test]
    fn gpui_focus_never_lost(cx: &mut TestAppContext) {
        let (shell, cx, _) = open(cx, signed_in());
        let focused = |cx: &mut VisualTestContext| cx.update(|w, cx| w.focused(cx).is_some());
        assert!(focused(cx));
        // A message opens and closes.
        shell.update_in(cx, |shell, window, cx| {
            let failure = Failure {
                kind: ErrorKind::Network,
                auth: None,
                service: None,
            };
            let failed = BackendEvent::Failed(Origin::Play, failure);
            shell.dispatch(Msg::Backend(failed), window, cx);
        });
        draw(cx);
        assert!(focused(cx));
        cx.simulate_keystrokes("escape");
        assert!(shell.read_with(cx, |s, _| s.state.modal().is_none()));
        assert!(focused(cx));
        // A screen is pushed and popped; the keys keep working throughout.
        cx.simulate_keystrokes("down right enter");
        assert_eq!(at(&shell, cx).0, Screen::Settings);
        draw(cx);
        assert!(focused(cx));
        cx.simulate_keystrokes("escape");
        assert_eq!(at(&shell, cx), (Screen::Home, ids::SETTINGS));
        assert!(focused(cx));
        // Even when something blurs the window's focus, the next frame takes it back.
        cx.update(|window, cx| {
            window.blur(cx);
            assert!(window.focused(cx).is_none());
        });
        draw(cx);
        assert!(focused(cx));
        cx.simulate_keystrokes("right");
        assert_eq!(at(&shell, cx), (Screen::Home, ids::QUIT));
    }

    #[gpui::test]
    fn backend_events_and_raw_pad_echo(cx: &mut TestAppContext) {
        let (tx, rx) = async_channel::unbounded();
        let (shell, cx, rig) = open(cx, fresh());
        shell.update_in(cx, |shell, window, cx| shell.drain_backend(rx, window, cx));
        tx.send_blocking(BackendEvent::Home(JavaTile::NeedsLogin))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(
            shell.read_with(cx, |s, _| s.state.java.clone()),
            Some(JavaTile::NeedsLogin)
        );
        cx.simulate_keystrokes("enter");
        assert_eq!(*rig.fake.sent.borrow(), [Cmd::Refresh, Cmd::StartLogin]);

        // The pad thread echoes raw events only while the diagnostics screen is open.
        assert!(!rig.raw.load(Ordering::SeqCst));
        cx.simulate_keystrokes("escape down right enter down down down down enter");
        assert_eq!(at(&shell, cx).0, Screen::Diagnostics);
        assert!(rig.raw.load(Ordering::SeqCst));
        cx.simulate_keystrokes("escape");
        assert!(!rig.raw.load(Ordering::SeqCst));
    }

    #[gpui::test]
    fn a_running_game_silences_the_keyboard_too(cx: &mut TestAppContext) {
        let (shell, cx, rig) = open(cx, signed_in());
        rig.paused.store(true, Ordering::SeqCst);
        cx.simulate_keystrokes("down enter");
        assert_eq!(at(&shell, cx), (Screen::Home, ids::JAVA));
        rig.paused.store(false, Ordering::SeqCst);
        cx.simulate_keystrokes("down");
        assert_eq!(at(&shell, cx), (Screen::Home, ids::ACCOUNT));
    }

    /// A write to the game's files is refused while the backend says a game runs, even before
    /// the state has heard of it, and while a Play is on its way.
    #[gpui::test]
    fn library_writes_are_refused_while_a_game_runs_or_starts(cx: &mut TestAppContext) {
        let (shell, cx, rig) = open(cx, signed_in());
        let remove = crate::library::Confirm::RemoveServer {
            id: "0".into(),
            name: "x".into(),
        };
        let servers = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
            shell.read_with(cx, |s, _| s.library.servers.servers("main").unwrap().len())
        };
        let before = servers(&shell, cx);
        rig.fake.running.set(true);
        shell.update(cx, |shell, cx| {
            shell.state.library.confirmed(&remove);
            shell.serve_library(cx);
        });
        assert_eq!(
            shell.read_with(cx, |s, _| s.state.toast.clone()).as_deref(),
            Some(t(Lang::Pl, Str::GameBusy))
        );
        assert_eq!(servers(&shell, cx), before);
        // A Play sent and not started yet counts too.
        rig.fake.running.set(false);
        cx.simulate_keystrokes("enter");
        assert!(shell.read_with(cx, |s, _| s.state.play_pending()));
        shell.update(cx, |shell, cx| {
            shell.state.toast = None;
            shell.state.library.confirmed(&remove);
            shell.serve_library(cx);
        });
        assert_eq!(servers(&shell, cx), before);
        assert_eq!(
            shell.read_with(cx, |s, _| s.state.toast.clone()).as_deref(),
            Some(t(Lang::Pl, Str::GameBusy))
        );
    }

    /// Our server goes on the list when the launcher starts, never while a game runs: then it is
    /// put there when Serwery opens after the game.
    #[gpui::test]
    fn the_default_server_waits_for_the_game_to_end(cx: &mut TestAppContext) {
        use crate::library::servers::{self, DatServers};
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().to_path_buf();
        let mut state = signed_in();
        state.update(Msg::Backend(BackendEvent::GameStarted));
        cx.update(bind_keys);
        let (rig, mut init) = rig_and_init();
        let svc = init.library.take().unwrap();
        init.library = Some(crate::library::Services {
            servers: Arc::new(DatServers::new(&game, svc.lang.clone())),
            ..svc
        });
        let backend: Rc<dyn Backend> = Rc::new(rig.fake.clone());
        rig.fake.running.set(true);
        let (shell, cx) =
            cx.add_window_view(|window, cx| Shell::new(state, backend, init, window, cx));
        cx.run_until_parked();
        shell.update(cx, |shell, cx| shell.serve_library(cx));
        assert!(
            !game.join(servers::FILE).exists(),
            "written while the game ran"
        );
        assert!(!game.join(servers::SEED_MARKER).exists());
        assert_eq!(shell.read_with(cx, |s, _| s.state.toast.clone()), None);
        // The game ends; Serwery opens.
        rig.fake.running.set(false);
        shell.update(cx, |shell, cx| {
            shell.state.update(Msg::Backend(BackendEvent::GameExited {
                code: Some(0),
                log: game.join("x.log"),
            }));
            shell.state.library.seed_servers();
            shell.serve_library(cx);
        });
        cx.run_until_parked();
        assert!(game.join(servers::SEED_MARKER).exists());
        let listed = shell.read_with(cx, |s, _| s.library.servers.servers("main").unwrap());
        assert_eq!(listed[0].address, servers::DEFAULT_ADDRESS);
    }

    #[gpui::test]
    fn closing_shuts_the_backend_down_first_and_never_during_a_game(cx: &mut TestAppContext) {
        let (shell, cx, rig) = open(cx, signed_in());
        rig.fake.running.set(true);
        shell.update_in(cx, |shell, window, cx| shell.close_requested(window, cx));
        cx.run_until_parked();
        assert_eq!(rig.shutdowns.load(Ordering::SeqCst), 0);
        assert_eq!(
            shell.read_with(cx, |s, _| s.state.toast.clone()).as_deref(),
            Some("Najpierw zamknij grę.")
        );

        rig.fake.running.set(false);
        shell.update_in(cx, |shell, window, cx| {
            shell.close_requested(window, cx);
            // Asked twice in a row: one shutdown.
            shell.close_requested(window, cx);
        });
        cx.run_until_parked();
        assert_eq!(rig.shutdowns.load(Ordering::SeqCst), 1);
        assert!(shell.read_with(cx, |s, _| s.closing));
    }

    /// "Zapisz raport" on Home, after a game that ended with an error, through the real
    /// shell: one press writes the file and opens the diagnostics screen, which says where
    /// it went; B comes back to the button.
    #[gpui::test]
    fn the_report_offered_on_home_is_written_and_shown(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let mut state = signed_in();
        state.update(Msg::Backend(BackendEvent::GameStarted));
        state.update(Msg::Backend(BackendEvent::GameExited {
            code: Some(1),
            log: "/x/game.log".into(),
        }));
        cx.update(bind_keys);
        let (rig, mut init) = rig_and_init();
        init.layout = Layout::new(dir.path());
        let backend: Rc<dyn Backend> = Rc::new(rig.fake.clone());
        let (shell, cx) =
            cx.add_window_view(|window, cx| Shell::new(state, backend, init, window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("down down down");
        assert_eq!(at(&shell, cx), (Screen::Home, ids::CRASH_REPORT));
        assert!(!dir.path().join("logs").exists());

        cx.simulate_keystrokes("enter");
        assert_eq!(at(&shell, cx), (Screen::Diagnostics, ids::DIAG_REPORT));
        let written: Vec<_> = std::fs::read_dir(dir.path().join("logs"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(written.len(), 1, "{written:?}");
        let name = written[0].file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("diagnostics-") && name.ends_with(".txt"));
        assert!(std::fs::metadata(&written[0]).unwrap().len() > 0);
        // The screen it opened says where the report went.
        let status = shell.read_with(cx, |s, _| s.state.diag_status.clone());
        assert_eq!(
            status,
            Some(i18n::report_saved(
                Lang::Pl,
                &written[0].display().to_string()
            ))
        );

        cx.simulate_keystrokes("escape");
        assert_eq!(at(&shell, cx), (Screen::Home, ids::CRASH_REPORT));
        assert_eq!(
            shell.read_with(cx, |s, _| s.state.hero()),
            crate::state::Hero::Crashed(1)
        );
        // Home says where it went, and a second press writes nothing more.
        let saved = shell.read_with(cx, |s, _| s.state.saved_report.clone());
        assert_eq!(saved.as_deref(), Some(name.as_ref()));
        cx.simulate_keystrokes("enter");
        assert_eq!(at(&shell, cx), (Screen::Diagnostics, ids::DIAG_REPORT));
        let count = std::fs::read_dir(dir.path().join("logs")).unwrap().count();
        assert_eq!(count, 1, "written twice");
    }

    /// The game gave the screen back: the launcher's window takes it, and the focus is on
    /// the Java tile with the input open.
    #[gpui::test]
    fn the_window_is_activated_when_the_game_exits(cx: &mut TestAppContext) {
        let (tx, rx) = async_channel::unbounded();
        let (shell, cx, _) = open(cx, signed_in());
        shell.update_in(cx, |shell, window, cx| shell.drain_backend(rx, window, cx));
        cx.simulate_keystrokes("down");
        tx.send_blocking(BackendEvent::GameStarted).unwrap();
        cx.run_until_parked();
        cx.deactivate_window();
        assert!(!cx.update(|window, _| window.is_window_active()));
        cx.simulate_keystrokes("right enter");
        assert_eq!(
            at(&shell, cx),
            (Screen::Home, ids::ACCOUNT),
            "the game has the input"
        );

        tx.send_blocking(BackendEvent::GameExited {
            code: Some(1),
            log: "/x/game.log".into(),
        })
        .unwrap();
        cx.run_until_parked();
        assert!(cx.update(|window, _| window.is_window_active()));
        assert_eq!(at(&shell, cx), (Screen::Home, ids::JAVA));
        // The game ended with an error: the tile says so, and a report is offered.
        assert_eq!(
            shell.read_with(cx, |s, _| (s.state.hero(), s.state.offers_report())),
            (crate::state::Hero::Crashed(1), true)
        );
        cx.simulate_keystrokes("down");
        assert_eq!(at(&shell, cx), (Screen::Home, ids::ACCOUNT));
    }

    /// The shell hands its presence to the worker and the worker to the socket: a fake Discord sees the launcher,
    /// the game once Play started it, the launcher again when it ended, and the socket closed when „Status na
    /// Discordzie” is switched off on Ustawienia.
    #[cfg(unix)]
    #[gpui::test]
    fn discord_gets_what_the_shell_shows_and_off_closes_the_socket(cx: &mut TestAppContext) {
        use std::io::{Read as _, Write as _};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord-ipc-0");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let (shell, cx, _rig) = open(cx, signed_in());
        shell.update_in(cx, |shell, window, cx| {
            shell.init.discord = Some(crate::discord::spawn(vec![path], "77".into(), |_| {}));
            shell.drain_backend(rx, window, cx);
        });
        // Any update hands the presence over.
        tx.send_blocking(BackendEvent::LastPlayed(None)).unwrap();
        cx.run_until_parked();
        let (mut sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let frame = |sock: &mut std::os::unix::net::UnixStream| {
            let mut head = [0u8; 8];
            sock.read_exact(&mut head)?;
            let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
            let mut body = vec![0u8; len];
            sock.read_exact(&mut body)?;
            let v: serde_json::Value = serde_json::from_slice(&body)?;
            std::io::Result::Ok(v)
        };
        assert_eq!(frame(&mut sock).unwrap()["client_id"], "77");
        let ready = serde_json::json!({ "evt": "READY" }).to_string();
        let mut out = 1u32.to_le_bytes().to_vec();
        out.extend((ready.len() as u32).to_le_bytes());
        out.extend(ready.as_bytes());
        sock.write_all(&out).unwrap();
        let details = |v: serde_json::Value| v["args"]["activity"]["details"].clone();
        assert_eq!(details(frame(&mut sock).unwrap()), "W launcherze");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        tx.send_blocking(BackendEvent::GameStarted).unwrap();
        cx.run_until_parked();
        let game = details(frame(&mut sock).unwrap());
        assert!(game.as_str().unwrap().starts_with("Minecraft"), "{game}");
        tx.send_blocking(BackendEvent::GameExited {
            code: Some(0),
            log: "/x/game.log".into(),
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(details(frame(&mut sock).unwrap()), "W launcherze");
        // Off, the way the player switches it: the worker closes the socket and sends nothing more.
        shell.update_in(cx, |shell, window, cx| {
            shell.state.open(Screen::Settings);
            let click = Msg::Pointer {
                id: ids::DISCORD,
                click: true,
            };
            shell.dispatch(click, window, cx);
        });
        cx.run_until_parked();
        assert!(!shell.read_with(cx, |s, _| s.state.discord));
        let mut rest = Vec::new();
        sock.read_to_end(&mut rest).unwrap();
        assert!(rest.is_empty(), "{} more bytes", rest.len());
    }

    /// Discord's presence follows the real path: Play's command goes out, the game starts and ends through the
    /// backend's events; the launcher before and after, the game (its version, its name, the time) between; off is
    /// nothing at all; the account's name is never in it.
    #[gpui::test]
    fn discord_shows_the_game_that_runs_and_nothing_when_off(cx: &mut TestAppContext) {
        let (tx, rx) = async_channel::unbounded();
        let (shell, cx, rig) = open(cx, signed_in());
        shell.update_in(cx, |shell, window, cx| shell.drain_backend(rx, window, cx));
        let presence = |cx: &mut VisualTestContext| {
            let a = shell.read_with(cx, |s, _| s.presence());
            a.map(|a| a.to_json())
        };
        let before = presence(cx).unwrap();
        assert_eq!(before["details"], "W launcherze");
        assert_eq!(at(&shell, cx), (Screen::Home, ids::JAVA));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            (rig.fake.sent.borrow().iter()).any(|c| matches!(c, Cmd::Play { .. })),
            "{:?}",
            rig.fake.sent.borrow()
        );
        assert_eq!(
            presence(cx).unwrap()["details"],
            "W launcherze",
            "not started yet"
        );
        tx.send_blocking(BackendEvent::GameStarted).unwrap();
        cx.run_until_parked();
        let game = presence(cx).unwrap();
        assert!(
            game["details"].as_str().unwrap().starts_with("Minecraft"),
            "{game}"
        );
        assert!(game["state"].is_string(), "{game}");
        assert!(game["timestamps"]["start"].as_u64().unwrap() > 1_700_000_000_000);
        assert!(!game.to_string().contains("Gracz_Demo"), "{game}");
        tx.send_blocking(BackendEvent::GameExited {
            code: Some(0),
            log: "/x/game.log".into(),
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(presence(cx).unwrap(), before);
        shell.update(cx, |s, _| s.state.discord = false);
        assert_eq!(presence(cx), None);
    }

    /// The rig's state probe in a real frame: the line names the focused item with the bounds
    /// it was drawn at (taken after layout, so never the previous item's), and a key press that
    /// moves the focus writes the next line.
    #[gpui::test]
    fn the_state_probe_reports_the_focused_item_where_it_is_drawn(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.jsonl");
        let (shell, cx, _) = show(cx, signed_in(), size(px(1280.), px(800.)), 1.0);
        shell.update(cx, |shell, cx| {
            shell.rig = crate::rig_probe::Hook::at(&path);
            cx.notify();
        });
        cx.run_until_parked();
        draw(cx);
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        draw(cx);
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(&path)
            .expect("written")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        let focus: Vec<&str> = lines
            .iter()
            .map(|l| l["focus"].as_str().expect("focus"))
            .collect();
        assert_eq!(focus, ["java#0", "account#0"]);
        for (line, id) in lines.iter().zip(["java-0", "account-0"]) {
            let b = test_host::bounds(cx, id);
            let want = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(|p| p.as_f32());
            let got: Vec<f32> = line["focus_bounds"]
                .as_array()
                .expect("bounds")
                .iter()
                .map(|v| v.as_f64().expect("number") as f32)
                .collect();
            assert_eq!(got, want, "{id}");
            assert!(want[2] > 0.0 && want[3] > 0.0, "{id}");
            assert_eq!(line["screen"], "Home");
            assert_eq!(line["viewport"], serde_json::json!([1280.0, 800.0]));
            assert_eq!(line["scenario"], serde_json::Value::Null);
            assert_eq!(line["epoch"], 0);
        }
    }

    fn inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
        // GPUI snaps layout to device pixels.
        let eps = px(1.0);
        inner.left() >= outer.left() - eps
            && inner.right() <= outer.right() + eps
            && inner.top() >= outer.top() - eps
            && inner.bottom() <= outer.bottom() + eps
    }

    fn leak(text: String) -> &'static str {
        Box::leak(text.into_boxed_str())
    }

    fn near_px(a: Pixels, b: Pixels) -> bool {
        (a - b).abs() <= px(1.0)
    }

    /// The Deck in gaming mode, a 1080p TV at scale 2 and at scale 1.
    const SIZES: [(f32, f32, f32); 3] = [
        (614.4, 384.0, 2.0),
        (960.0, 540.0, 2.0),
        (1920.0, 1080.0, 1.0),
    ];

    fn state_on(screen: Screen, lang: Lang, gaming_mode: bool) -> AppState {
        let mut state = match screen {
            Screen::Busy => AppState::busy(&AppSettings::default()),
            _ => signed_in(),
        };
        state.lang = lang;
        state.demo = true;
        state.gaming_mode = gaming_mode;
        state.open(screen);
        state
    }

    /// The on-screen keyboard at the Deck's size, the TVs, the Deck's desktop and the smallest
    /// desktop window, in both languages and with both hint styles: the panel, every key and
    /// the hint strip lie inside the window, and the field typed into stays in view above it
    /// (its own row on the page, and its line on the panel). Real fonts.
    #[test]
    fn the_on_screen_keyboard_fits_every_window_and_leaves_its_field_in_view() {
        use crate::library::{Page, ids as lid};
        use crate::osk::{OskInput, keyboard};
        let min = theme::min_window(1.0);
        let sizes = SIZES.into_iter().chain([
            (1280.0, 800.0, 1.0),
            (min.width.as_f32(), min.height.as_f32(), 1.0),
            (640.0, 360.0, 1.0),
        ]);
        test_host::run(move |cx| {
            let mut covered = 0;
            for (w, h, scale) in sizes {
                for lang in [Lang::Pl, Lang::En] {
                    for (page, field) in [
                        (Page::Mods, lid::SEARCH),
                        (Page::ServerForm, lid::SERVER_ADDRESS),
                        (Page::NewGame, lid::NEW_NAME),
                        (Page::Modpacks, lid::PACK_SEARCH),
                    ] {
                        for pad in [true, false] {
                            let what = format!("{page:?} {lang:?} {w}×{h}@{scale} pad {pad}");
                            let mut state = state_on(Screen::Library(page), lang, false);
                            if page == Page::Mods {
                                state.library.mods_tab = crate::library::ModsTab::Browse;
                            }
                            let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                            shell.update_in(cx, |shell, window, cx| {
                                // A moving pointer's hover focuses the field (one at rest would not).
                                shell.dispatch(Msg::PointerMoved, window, cx);
                                let hover = Msg::Pointer {
                                    id: field,
                                    click: false,
                                };
                                shell.dispatch(hover, window, cx);
                                let a = || Msg::Pad(PadEvent::Nav(NavInput::Accept));
                                shell.dispatch(a(), window, cx);
                                let typed = "Zażółć gęślą jaźń 1234567890 abcdefghijklmnop";
                                shell.dispatch(
                                    Msg::Field(crate::state::FieldInput::Text(typed.into())),
                                    window,
                                    cx,
                                );
                                shell.dispatch(a(), window, cx);
                                if !pad {
                                    shell.dispatch(Msg::OskKey { row: 1, col: 0 }, window, cx);
                                } else {
                                    let rt = Msg::Pad(PadEvent::Osk(OskInput::Polish(true)));
                                    shell.dispatch(rt, window, cx);
                                }
                            });
                            draw(cx);
                            assert!(shell.read_with(cx, |s, _| s.state.osk_open()), "{what}");
                            let window =
                                gpui::Bounds::new(gpui::Point::default(), size(px(w), px(h)));
                            let panel = test_host::bounds(cx, osk_ui::OSK);
                            assert!(inside(panel, window), "{what}: panel {panel:?}");
                            for row in keyboard::keys(crate::osk::Page::Letters) {
                                for key in row {
                                    let sel = leak(format!("osk-key-{}-{}", key.row, key.col));
                                    let b = test_host::bounds(cx, sel);
                                    assert!(inside(b, panel), "{what}: {sel} {b:?}");
                                }
                            }
                            let hints = test_host::bounds(cx, osk_ui::OSK_HINTS);
                            assert!(inside(hints, panel), "{what}: hints {hints:?}");
                            let line =
                                leak(format!("{}-text", widgets::selector(osk_ui::OSK_FIELD)));
                            let line = test_host::bounds(cx, line);
                            assert!(inside(line, panel), "{what}: field line {line:?}");
                            // The pointer over the panel, between its keys: the page under
                            // it takes no hover, so the field keeps its keyboard.
                            let row = test_host::bounds(cx, leak(widgets::selector(field)));
                            // (Left of the keys, over where the page's rows go on below.)
                            let gap = gpui::point(row.left() + px(4.0), panel.top() + px(3.0));
                            cx.simulate_mouse_move(gap, None, gpui::Modifiers::default());
                            let lower = gap + gpui::point(px(0.0), px(8.0));
                            cx.simulate_mouse_move(lower, None, gpui::Modifiers::default());
                            assert!(
                                shell.read_with(cx, |s, _| s.state.osk_open()),
                                "{what}: hover"
                            );
                            // The mouse from the field's row down to a key, and a click on it:
                            // nothing on the way closes the keyboard, and the key types.
                            let len = |s: &Shell| {
                                s.state
                                    .library
                                    .field(page, field)
                                    .map_or(0, |e| e.text().len())
                            };
                            let before = shell.read_with(cx, |s, _| len(s));
                            let key = test_host::bounds(cx, "osk-key-2-1");
                            for y in [row.center().y, (row.bottom() + panel.top()) / 2.0] {
                                let p = gpui::point(key.center().x, y);
                                cx.simulate_mouse_move(p, None, gpui::Modifiers::default());
                            }
                            cx.simulate_click(key.center(), gpui::Modifiers::default());
                            let (open, after) =
                                shell.read_with(cx, |s, _| (s.state.osk_open(), len(s)));
                            assert!(
                                open && after > before,
                                "{what}: a key clicked ({before} → {after})"
                            );
                            // 640×360 at scale 1 (under the grid's minimum): the panel, shrunk to the window's
                            // width, still takes most of its height, so the page's field is under it there; its
                            // own line on the panel (asserted inside it above) shows what is typed.
                            if row.bottom() > panel.top() + px(1.0) && h >= 400.0 {
                                eprintln!("{what}: the field {row:?} under the panel {panel:?}");
                                covered += 1;
                            }
                        }
                    }
                }
            }
            assert_eq!(covered, 0, "fields under the panel");
        });
    }

    /// Every screen, in both languages and at every size, is drawn inside the frame (so it has
    /// the footer), and every focusable item of it lies whole inside the frame's body, with
    /// the focused one among them. The fonts are the real ones.
    #[test]
    fn footer_on_every_screen() {
        test_host::run(|cx| {
            for (w, h, scale) in SIZES {
                for lang in [Lang::Pl, Lang::En] {
                    for screen in Screen::ALL {
                        let what = format!("{screen:?} {lang:?} {w}×{h}@{scale}");
                        // Gaming mode is the tall case: the Steam row carries its reason.
                        let mut state = state_on(screen, lang, true);
                        if screen == Screen::Busy && lang == Lang::En {
                            // The other reason for this screen, so both texts are drawn.
                            state = AppState::broken(&AppSettings::default());
                            state.lang = lang;
                            state.demo = true;
                        }
                        let viewport = size(px(w), px(h));
                        let (shell, cx, _) = show(cx, state, viewport, scale);
                        // Read off the shell as drawn: it serves the shell screens' lists
                        // when it starts, and their focus moves onto them.
                        let (items, focus) = shell.read_with(cx, |s, _| {
                            (s.state.focus.top().rows().concat(), s.state.focus.current())
                        });

                        let footer = cx.debug_bounds(chrome::FOOTER);
                        assert!(footer.is_some(), "{what}: no footer");
                        assert!(cx.debug_bounds(chrome::BADGE).is_some(), "{what}: no badge");
                        let body = test_host::bounds(cx, chrome::BODY);
                        assert!(items.contains(&focus), "{what}");
                        if screen == Screen::Library(crate::library::Page::Skins) {
                            // The 3D preview, its picture drawn, stands whole in the body.
                            let preview = test_host::bounds(cx, library_ui::SKIN_PREVIEW);
                            assert!(inside(preview, body), "{what}: preview {preview:?}");
                            let drawn = shell.read_with(cx, |s, _| s.skin_picture.is_some());
                            assert!(drawn, "{what}: no skin picture");
                        }
                        for id in items {
                            let b = cx.debug_bounds(leak(widgets::selector(id)));
                            // Zaawansowane is a list longer than the screen: it draws whole
                            // rows only, and its focused row is one of them
                            // (`zaawansowane_scrolls_with_the_focus` walks them all).
                            // So are the shell screens' lists (`library`).
                            if matches!(screen, Screen::Advanced | Screen::Library(_))
                                && id != focus
                            {
                                continue;
                            }
                            // A packs slider draws the cards of its strip only; the strip
                            // slides to the focused one (`the_packs_sliders_fit_…`).
                            if id.name == crate::library::ids::slide(0).name && b.is_none() {
                                continue;
                            }
                            let b = b.unwrap_or_else(|| panic!("{what}: {id:?} was not drawn"));
                            assert!(b.size.width > px(0.) && b.size.height > px(0.));
                            // Home's tabs stand in the header.
                            let within = if id.name == ids::home_tab(0).name {
                                test_host::bounds(cx, chrome::HEADER)
                            } else {
                                body
                            };
                            assert!(inside(b, within), "{what}: {id:?} {b:?} outside {within:?}");
                        }
                    }
                }
            }
        });
    }

    /// The support icons' shots of Nowa gra show three kinds of version: the default release, a snapshot, a Beta.
    #[test]
    fn the_new_game_showcases_step_the_version_kind() {
        use crate::library::VersionKind;
        let list = crate::library::showcase();
        let kind = |name: &str| {
            let msgs = &list.iter().find(|(n, _)| *n == name).unwrap().1;
            home_in(msgs, Lang::Pl).library.new_game.kind
        };
        assert_eq!(kind("lib-new-game"), VersionKind::Release);
        assert_eq!(kind("lib-new-game-snapshot"), VersionKind::Snapshot);
        assert_eq!(kind("lib-new-game-beta"), VersionKind::Beta);
    }

    /// The pad's focus follows the drawn layout („Sprawdź aktualizacje” stood
    /// beside „Wstecz” and „O launcherze”, yet only Up from „Wstecz” reached it). On every screen
    /// and every showcased state, at 1280×800: items drawn side by side on one line are one
    /// focus row (Left and Right walk them), and a focus row runs left to right as drawn.
    #[test]
    fn focus_rows_follow_the_drawn_layout() {
        test_host::run(|cx| {
            let lang = Lang::Pl;
            let mut states: Vec<(String, AppState)> = Screen::ALL
                .into_iter()
                .map(|s| (format!("{s:?}"), state_on(s, lang, false)))
                .collect();
            let showcases = [
                ("home", home::showcase()),
                ("settings", settings::showcase()),
                ("login", login::showcase()),
                ("library", crate::library::showcase()),
            ];
            for (kind, list) in showcases {
                for (name, msgs) in list {
                    states.push((format!("{kind}/{name}"), home_in(&msgs, lang)));
                }
            }
            // Aktualizacje with its button (the launcher installed by itself, so it can check): the case.
            let mut updates = state_on(Screen::Updates, lang, false);
            updates.update(Msg::Update(crate::update::Event::Kind {
                kind: pgl_update::InstallKind::Own,
                channel: pgl_update::Channel::Test,
            }));
            states.push(("updates-own".into(), updates));
            let mut wrong = Vec::new();
            let mut update_row_seen = false;
            for (what, state) in states {
                let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
                let rows = shell.read_with(cx, |s, _| s.state.focus.top().rows().to_vec());
                // A body scrolled to a focus far down has the rows above it under the header: not drawn in view.
                let body_top = cx.debug_bounds(chrome::BODY).map(|b| b.top());
                let drawn: Vec<Vec<(FocusId, Bounds<Pixels>)>> = rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .filter_map(|id| {
                                let b = test_host::try_bounds(cx, leak(widgets::selector(*id)))?;
                                let scrolled_off = id.name != "home-tab"
                                    && body_top.is_some_and(|top| b.top() < top);
                                (b.size.width > px(0.) && b.size.height > px(0.) && !scrolled_off)
                                    .then_some((*id, b))
                            })
                            .collect()
                    })
                    .collect();
                if what == "updates-own" {
                    let row = drawn
                        .iter()
                        .find(|r| r.iter().any(|(id, _)| *id == ids::UPDATE_ACTION));
                    let ids_in: Vec<FocusId> = row
                        .map(|r| r.iter().map(|(id, _)| *id).collect())
                        .unwrap_or_default();
                    assert_eq!(
                        ids_in,
                        [ids::BACK, ids::UPDATE_ACTION, ids::OPEN_ABOUT],
                        "{what}"
                    );
                    update_row_seen = true;
                }
                // Two items share a line when most of the lower one's height overlaps.
                let one_line = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
                    let overlap = a.bottom().min(b.bottom()) - a.top().max(b.top());
                    overlap > a.size.height.min(b.size.height) * 0.5
                };
                let apart = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
                    a.right() <= b.left() + px(1.0) || b.right() <= a.left() + px(1.0)
                };
                // A message's answers: each focus row stays on one line (a row that wraps would make Left and
                // Right jump between lines).
                let modal = shell.read_with(cx, |s, _| s.state.modal().is_some());
                for row in &drawn {
                    for pair in row.windows(2) {
                        let ((a, ab), (b, bb)) = (pair[0], pair[1]);
                        if one_line(ab, bb) && bb.left() < ab.left() {
                            wrong.push(format!("{what}: {a:?} → {b:?} runs right to left"));
                        }
                        if modal && !one_line(ab, bb) {
                            wrong.push(format!("{what}: {a:?} and {b:?} are one row on two lines"));
                        }
                    }
                }
                for (i, upper) in drawn.iter().enumerate() {
                    for lower in &drawn[i + 1..] {
                        for (a, ab) in upper {
                            for (b, bb) in lower {
                                if one_line(*ab, *bb) && apart(*ab, *bb) {
                                    wrong.push(format!(
                                        "{what}: {a:?} and {b:?} stand side by side in two rows"
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            assert!(
                update_row_seen,
                "Aktualizacje with its button was not drawn"
            );
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        });
    }

    /// A game of the player's own made with the mouse (Moje gry → „Stwórz własną paczkę”, the
    /// name, „Utwórz”) opens its Mody on Przeglądaj;„Od Playergency” is drawn there inside the
    /// frame at the Deck's size and the smallest window, in both languages, with the pad row
    /// focused, the split-screen slot beside it, and a click on the pad row leaves it on (Wsparcie pada is on).
    #[test]
    fn a_game_of_his_own_made_with_the_mouse_shows_our_mods_inside_the_frame() {
        use crate::library::{Page, ids as lid};
        let min = theme::min_window(1.0);
        let sizes = [
            (614.4, 384.0, 2.0),
            (min.width.as_f32(), min.height.as_f32(), 1.0),
        ];
        test_host::run(move |cx| {
            for (w, h, scale) in sizes {
                for lang in [Lang::Pl, Lang::En] {
                    let what = format!("{lang:?} {w}×{h}@{scale}");
                    let state = state_on(Screen::Library(Page::Instances), lang, false);
                    let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                    shell.update_in(cx, |shell, window, cx| {
                        let click = |id| Msg::Pointer { id, click: true };
                        shell.dispatch(click(lid::NEW_GAME), window, cx);
                        shell.dispatch(click(lid::NEW_NAME), window, cx);
                        shell.dispatch(
                            Msg::Field(crate::state::FieldInput::Text("Moja paczka".into())),
                            window,
                            cx,
                        );
                        shell.dispatch(click(lid::NEW_CREATE), window, cx);
                    });
                    cx.run_until_parked();
                    let (screen, chosen) = shell.read_with(cx, |s, _| {
                        (s.state.screen(), s.state.library.instance.clone())
                    });
                    assert_eq!(screen, Screen::Library(Page::Mods), "{what}");
                    assert_eq!(chosen, "moja-paczka", "{what}");
                    // From the search field one down: no „Rodzaj” row between (each kind is its own Edytuj entry).
                    shell.update_in(cx, |shell, window, cx| {
                        shell.dispatch(Msg::Nav(NavInput::Move(Dir::Down)), window, cx);
                    });
                    cx.run_until_parked();
                    draw(cx);
                    let focus = shell.read_with(cx, |s, _| s.state.focus.current());
                    assert_eq!(focus, lid::OUR_PAD, "{what}");
                    let body = test_host::bounds(cx, chrome::BODY);
                    for name in ["our-pad-0", "pad-controls-0", "our-split-0"] {
                        let b = test_host::bounds(cx, name);
                        assert!(inside(b, body), "{what}: {name} {b:?} outside {body:?}");
                    }
                    shell.update_in(cx, |shell, window, cx| {
                        shell.dispatch(
                            Msg::Pointer {
                                id: lid::OUR_PAD,
                                click: true,
                            },
                            window,
                            cx,
                        );
                    });
                    cx.run_until_parked();
                    let pad = shell.read_with(cx, |s, _| {
                        s.state
                            .library
                            .instance_of("moja-paczka")
                            .and_then(|i| i.pad)
                    });
                    // „Wsparcie pada” is on: the click says where the pad is switched off; it stays.
                    assert_eq!(pad, Some(true), "{what}");
                }
            }
        });
    }

    /// Graj's packs slider (the three ready packs): inside the window under what stands above it, every shown card
    /// as wide as the others and its Graj or Zainstaluj inside it under the pack's name; Biblioteka's tiles (the
    /// redesign): Polecamy and the games' list inside the body, the tiles of a row equally wide,
    /// Biblioteka scrolls as one page (TV at 1280×720): the focus moved down to the last games takes
    /// Polecamy up out of view with the list and keeps the focused button whole in the body; back up on Polecamy's
    /// first tile, it is whole again.
    #[test]
    fn the_library_scrolls_as_one_page_and_follows_the_focus() {
        use crate::library::ids as lid;
        use crate::state::HomeTab;
        test_host::run(|cx| {
            for (w, h) in [(1280.0, 720.0), (1280.0, 800.0)] {
                let what = format!("{w}×{h}");
                let mut state = state_on(Screen::Home, Lang::Pl, false);
                state.home_tab = HomeTab::Library;
                state.library.open(crate::library::Page::Hub);
                let svc = crate::library::Services::fake();
                for _ in 0..3 {
                    for r in state.take_library_requests() {
                        for e in svc.serve(r) {
                            state.update(Msg::Library(e));
                        }
                    }
                }
                let (shell, cx, _) = show(cx, state, size(px(w), px(h)), 1.0);
                let step = |cx: &mut VisualTestContext, dir: Dir| {
                    shell.update_in(cx, |shell, window, cx| {
                        shell.dispatch(Msg::Nav(NavInput::Move(dir)), window, cx);
                    });
                    cx.run_until_parked();
                    draw(cx);
                    draw(cx);
                    shell.read_with(cx, |s, _| s.state.focus.current())
                };
                // „Stwórz własną paczkę” and „Dodaj grę” are on the first page, beside the games' heading (review
                // 1.0 item 1: under the last game they were below the fold).
                draw(cx);
                let body = test_host::bounds(cx, chrome::BODY);
                let head = test_host::bounds(cx, library_ui::LIB_GAMES_HEAD);
                for id in [lid::NEW_GAME, lid::ADD_GAME] {
                    let b = test_host::bounds(cx, leak(widgets::selector(id)));
                    assert!(inside(b, body), "{what}: {id:?} {b:?} outside {body:?}");
                    assert!(
                        inside(b, head),
                        "{what}: {id:?} {b:?} not beside the heading {head:?}"
                    );
                }
                // Down to the last row (the player's last games: „Nowa gra” stands above them, beside their
                // heading, review 1.0 item 1).
                let mut steps = 0;
                let mut at = step(cx, Dir::Down);
                loop {
                    let next = step(cx, Dir::Down);
                    if next == at {
                        break;
                    }
                    at = next;
                    steps += 1;
                    assert!(steps < 20, "{what}: the last row never reached");
                }
                assert_eq!(at.name, "tile-set", "{what}: {at:?}");
                let body = test_host::bounds(cx, chrome::BODY);
                let list = test_host::bounds(cx, library_ui::LIB_GAMES);
                let last = test_host::bounds(cx, leak(widgets::selector(at)));
                assert!(inside(last, body), "{what}: {at:?} {last:?}");
                assert!(inside(last, list), "{what}: {at:?} {last:?} {list:?}");
                // Polecamy went up with the page (not pinned above the list).
                let rec = test_host::try_bounds(cx, library_ui::LIB_RECOMMENDED);
                assert!(
                    rec.is_none_or(|r| r.top() < list.top()),
                    "{what}: Polecamy still pinned {rec:?} {list:?}"
                );
                while step(cx, Dir::Up) != lid::tile_set(0) {
                    steps += 1;
                    assert!(steps < 40, "{what}: Polecamy's tile never focused");
                }
                let list = test_host::bounds(cx, library_ui::LIB_GAMES);
                let tile = test_host::bounds(cx, leak(library_ui::lib_tile(0)));
                assert!(
                    inside(tile, list),
                    "{what}: Polecamy's tile {tile:?} {list:?}"
                );
            }
        });
    }

    /// each tile's buttons inside it; at every size and the Deck's 1280×800, in both languages.
    #[test]
    fn the_packs_slider_and_the_library_tiles_fit() {
        use crate::library::ids as lid;
        use crate::state::HomeTab;
        test_host::run(|cx| {
            for (w, h, scale) in SIZES.into_iter().chain([(1280.0, 800.0, 1.0)]) {
                for lang in [Lang::Pl, Lang::En] {
                    for tab in [HomeTab::Play, HomeTab::Library] {
                        let what = format!("{tab:?} {lang:?} {w}×{h}@{scale}");
                        let mut state = state_on(Screen::Home, lang, false);
                        state.home_tab = tab;
                        state.library.open(crate::library::Page::Hub);
                        let svc = crate::library::Services::fake();
                        for _ in 0..3 {
                            for r in state.take_library_requests() {
                                for e in svc.serve(r) {
                                    state.update(Msg::Library(e));
                                }
                            }
                        }
                        let n = state.library.slides().len();
                        assert!(n > 1, "{what}: {n} cards");
                        let tiles = state.library.tiles().len();
                        let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                        if tab == HomeTab::Library {
                            let body = test_host::bounds(cx, chrome::BODY);
                            let rec = test_host::bounds(cx, library_ui::LIB_RECOMMENDED);
                            let list = test_host::bounds(cx, library_ui::LIB_GAMES);
                            assert!(inside(list, body), "{what}: the games {list:?}");
                            // Polecamy is the list's first child (the whole page scrolls with the focus: its height
                            // is the dedicated test's, `the_library_scrolls_as_one_page_and_follows_the_focus`).
                            assert!(
                                rec.left() >= list.left() && rec.right() <= list.right(),
                                "{what}: Polecamy {rec:?}"
                            );
                            // The smallest window cannot show every game: the scrollbar says there is more
                            // (drawn once the list knows its height, after a frame).
                            if w < 700.0 {
                                draw(cx);
                                let thumb = test_host::try_bounds(cx, widgets::SCROLL_THUMB)
                                    .unwrap_or_else(|| panic!("{what}: no scrollbar"));
                                assert!(inside(thumb, body), "{what}: thumb {thumb:?}");
                                assert!(thumb.left() >= list.left(), "{what}: thumb {thumb:?}");
                            }
                            let tile = |cx: &mut VisualTestContext, i: usize| {
                                test_host::try_bounds(cx, leak(library_ui::lib_tile(i)))
                            };
                            let first = tile(cx, 0).expect("Polecamy's first tile");
                            for i in 0..tiles {
                                let Some(b) = tile(cx, i) else { continue };
                                // Polecamy's whole; the list's as far as it is scrolled.
                                if i < 3 {
                                    assert!(inside(b, rec), "{what}: tile {i} {b:?}");
                                }
                                assert!(
                                    (b.size.width - first.size.width).abs() < px(1.0),
                                    "{what}: tile {i} {b:?}"
                                );
                                for id in [lid::tile_set(i), lid::tile_edit(i)] {
                                    if let Some(button) =
                                        test_host::try_bounds(cx, leak(widgets::selector(id)))
                                    {
                                        assert!(inside(button, b), "{what}: {id:?} {button:?}");
                                    }
                                }
                            }
                            continue;
                        }
                        let slider = test_host::bounds(cx, library_ui::SLIDER);
                        let window =
                            gpui::Bounds::new(gpui::point(px(0.0), px(0.0)), size(px(w), px(h)));
                        assert!(inside(slider, window), "{what}: {slider:?}");
                        if tab == HomeTab::Play {
                            let who = test_host::bounds(cx, home::WHO);
                            let body = test_host::bounds(cx, chrome::BODY);
                            assert!(
                                who.bottom() <= slider.top() + px(1.0),
                                "{what}: the signed-in line {who:?} over the slider {slider:?}"
                            );
                            assert!(inside(slider, body), "{what}: {slider:?} in {body:?}");
                        }
                        // The more-cards arrows stay in the body (the safe area).
                        let body = test_host::bounds(cx, chrome::BODY);
                        for side in [true, false] {
                            let sel = leak(format!("{}-more-{side}", library_ui::SLIDER));
                            if let Some(arrow) = test_host::try_bounds(cx, sel) {
                                assert!(inside(arrow, body), "{what}: arrow {arrow:?}");
                                assert!(inside(arrow, slider), "{what}: arrow off the strip");
                            }
                        }
                        let cards: Vec<gpui::Bounds<Pixels>> = (0..n)
                            .filter_map(|i| {
                                test_host::try_bounds(cx, leak(widgets::selector(lid::slide(i))))
                            })
                            .collect();
                        assert!(cards.len() >= 2, "{what}: {} cards shown", cards.len());
                        for (i, card) in cards.iter().enumerate() {
                            assert!(
                                (card.size.width - cards[0].size.width).abs() < px(1.0),
                                "{what}: card {i} {card:?}"
                            );
                            assert!(inside(*card, slider), "{what}: card {i} outside");
                            // No arrow over a card (it stood over the first card's text).
                            for side in [true, false] {
                                let sel = leak(format!("{}-more-{side}", library_ui::SLIDER));
                                if let Some(arrow) = test_host::try_bounds(cx, sel) {
                                    assert!(
                                        !arrow.intersects(card),
                                        "{what}: arrow {arrow:?} over card {i} {card:?}"
                                    );
                                }
                            }
                        }
                        // A text card's line and chips stay inside their card, under its title.
                        for i in 0..n {
                            if let (Some(card), Some(text)) = (
                                test_host::try_bounds(cx, leak(widgets::selector(lid::slide(i)))),
                                test_host::try_bounds(cx, leak(library_ui::slide_text(i))),
                            ) {
                                assert!(inside(text, card), "{what}: text {i} {text:?}");
                                let title = test_host::bounds(cx, leak(library_ui::slide_title(i)));
                                assert!(title.bottom() <= text.top() + px(1.0), "{what}: text {i}");
                            }
                        }
                        for i in 0..n {
                            if let (Some(card), Some(pill)) = (
                                test_host::try_bounds(cx, leak(widgets::selector(lid::slide(i)))),
                                test_host::try_bounds(cx, leak(library_ui::slide_pill(i))),
                            ) {
                                assert!(inside(pill, card), "{what}: pill {i} {pill:?}");
                                // The pack's name on its own line above the version and the verb.
                                let title = test_host::bounds(cx, leak(library_ui::slide_title(i)));
                                assert!(inside(title, card), "{what}: title {i} {title:?}");
                                assert!(
                                    title.bottom() <= pill.top() + px(1.0),
                                    "{what}: title {i} {title:?} over pill {pill:?}"
                                );
                            }
                        }
                    }
                }
            }
        });
    }

    /// Sterowanie padem (note 10) at every size, the Deck's 1280×800 on a desktop too, in both languages and every
    /// view: the tabs, the layout's name, the picture, the how-to line and the way back inside the body; every
    /// label inside the picture, off its neighbours, and each of its lines (as the real shaper draws them) no
    /// wider than its box, so the wrap measured by `padpic::em_width` holds.
    #[test]
    fn the_pad_controls_page_fits_every_screen() {
        use crate::library::Page;
        use crate::shell::pad_ui;
        let pad = crate::padpic::pad().unwrap();
        test_host::run(move |cx| {
            let sizes = SIZES
                .into_iter()
                .chain([(1280.0, 800.0, 1.0), (640.0, 360.0, 1.0)]);
            for (w, h, scale) in sizes {
                for lang in [Lang::Pl, Lang::En] {
                    for view in 0..crate::padpic::VIEWS {
                        let what = format!("{lang:?} {w}×{h}@{scale} view {view}");
                        let mut state = state_on(Screen::Library(Page::PadControls), lang, false);
                        state.library.pad_view = view;
                        let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                        let body = test_host::bounds(cx, chrome::BODY);
                        let picture = test_host::bounds(cx, pad_ui::PAD_PICTURE);
                        // A window shorter than the page (640×360) scrolls it (the any-size net): there every part
                        // stands inside the body from side to side, the picture shrunk to its width.
                        let short = h < 400.0;
                        let holds = |b: Bounds<Pixels>| {
                            if short {
                                b.left() >= body.left() - px(1.0)
                                    && b.right() <= body.right() + px(1.0)
                            } else {
                                inside(b, body)
                            }
                        };
                        // ...and the body's scroll reaches all of it, „Wstecz” too.
                        let reach = body.bottom()
                            + shell.read_with(cx, |s, _| s.body_scroll.max_offset().y);
                        for part in [pad_ui::PAD_PICTURE, pad_ui::PAD_HOWTO, pad_ui::PAD_LAYOUT] {
                            let b = test_host::bounds(cx, part);
                            assert!(holds(b), "{what}: {part} {b:?} outside {body:?}");
                            assert!(
                                b.bottom() <= reach + px(1.0),
                                "{what}: {part} {b:?} under the body's reach {reach:?}"
                            );
                        }
                        for id in (0..crate::padpic::VIEWS)
                            .map(crate::library::ids::tab)
                            .chain([ids::BACK])
                        {
                            let b = test_host::bounds(cx, leak(widgets::selector(id)));
                            assert!(holds(b), "{what}: {id:?} {b:?}");
                        }
                        // „Wstecz” under the how-to line, at its left (review item 18).
                        let back = test_host::bounds(cx, leak(widgets::selector(ids::BACK)));
                        let howto = test_host::bounds(cx, pad_ui::PAD_HOWTO);
                        assert!(
                            (back.left() - howto.left()).abs() <= px(1.0)
                                && back.top() >= howto.bottom(),
                            "{what}: Wstecz {back:?}, the how-to line {howto:?}"
                        );
                        let tabs_bottom = test_host::bounds(
                            cx,
                            leak(widgets::selector(crate::library::ids::tab(0))),
                        )
                        .bottom();
                        assert!(
                            tabs_bottom <= picture.top() + px(1.0),
                            "{what}: tabs over the picture"
                        );
                        let labels = &pad.picture(view, crate::padpic::LAYOUT).unwrap().labels;
                        let rem = picture.size.width.as_f32()
                            / (pad.width as f32 / crate::padpic::PX_PER_REM);
                        let drawn: Vec<Bounds<Pixels>> = (0..labels.len())
                            .map(|i| test_host::bounds(cx, leak(pad_ui::pad_label(i))))
                            .collect();
                        for (i, (label, b)) in labels.iter().zip(&drawn).enumerate() {
                            assert!(
                                inside(*b, picture),
                                "{what}: {} {b:?} outside {picture:?}",
                                label.control
                            );
                            let lines = crate::padpic::label_lines(label, lang, false);
                            let room = px(label.w as f32 / crate::padpic::PX_PER_REM * rem);
                            for (j, text) in lines.iter().enumerate() {
                                let line =
                                    test_host::bounds(cx, leak(pad_ui::pad_label_line(i, j)));
                                assert!(
                                    line.size.width <= room + px(1.0),
                                    "{what}: {} line {j} {:?} is {:?} of {room:?}",
                                    label.control,
                                    text,
                                    line.size.width
                                );
                            }
                            for (k, other) in drawn.iter().enumerate().skip(i + 1) {
                                assert!(!b.intersects(other), "{what}: label {i} on label {k}");
                            }
                        }
                    }
                }
            }
        });
    }

    /// Every ready pack's install question (our mods first, then its Modrinth list; Shadery na TV
    /// has twenty) stays on the screen with its answers inside it, at every size and the Deck's
    /// 1280×800, in both languages.
    #[test]
    fn every_pack_question_fits_the_screen() {
        use crate::library::Confirm;
        let packs = crate::library::packs::ready().unwrap();
        test_host::run(move |cx| {
            for (w, h, scale) in SIZES.into_iter().chain([(1280.0, 800.0, 1.0)]) {
                for lang in [Lang::Pl, Lang::En] {
                    for pack in &packs {
                        let what = format!("{lang:?} {w}×{h}@{scale} {}", pack.id);
                        let mut state = state_on(Screen::Home, lang, false);
                        state.open_modal(Modal::Library(Confirm::InstallPack(pack.clone())));
                        let answers: Vec<FocusId> = state.focus.top().rows().concat();
                        let viewport = size(px(w), px(h));
                        let window = Bounds::from_corners(
                            gpui::point(px(0.), px(0.)),
                            gpui::point(px(w), px(h)),
                        );
                        let (_, cx, _) = show(cx, state, viewport, scale);
                        let modal = test_host::bounds(cx, MODAL);
                        assert!(inside(modal, window), "{what}: {modal:?}");
                        for id in answers {
                            let b = test_host::bounds(cx, leak(widgets::selector(id)));
                            assert!(inside(b, modal), "{what}: {id:?} {b:?}");
                        }
                    }
                }
            }
        });
    }

    /// Every message with three answers has them on one line, in both languages, at the Deck's
    /// 1280×800 and every size of the other messages: a generic Play failure (Kopiuj diagnostykę,
    /// Spróbuj ponownie, Wstecz), removing a mod that leaves dependencies, a shader pack's plan
    /// with Iris offered.
    #[test]
    fn three_answers_stand_on_one_line() {
        use crate::library::{Confirm, ContentKind, ModPlan, PlanLine, RemoveInfo};
        let line = |name: &str| PlanLine {
            name: name.into(),
            version: "1.0".into(),
            dependency: false,
        };
        let questions = [
            Modal::Library(Confirm::RemoveMod(RemoveInfo {
                id: "sodium.jar".into(),
                name: "Sodium Extra Plus".into(),
                needed_by: Vec::new(),
                orphans: vec!["Fabric API".into(), "Cloth Config".into()],
            })),
            Modal::Library(Confirm::Install(ModPlan {
                token: 1,
                name: "Complementary Shaders".into(),
                kind: ContentKind::Shader,
                items: vec![line("Complementary Shaders")],
                already: Vec::new(),
                problems: Vec::new(),
                offer: Some(vec![line("Iris"), line("Sodium")]),
            })),
        ];
        test_host::run(move |cx| {
            for (w, h, scale) in SIZES.into_iter().chain([(1280.0, 800.0, 1.0)]) {
                for lang in [Lang::Pl, Lang::En] {
                    let mut states: Vec<AppState> = questions
                        .iter()
                        .map(|q| {
                            let mut s = state_on(Screen::Home, lang, false);
                            s.open_modal(q.clone());
                            s
                        })
                        .collect();
                    // A Play that failed for a reason without words: the report, the retry, back.
                    let mut s = state_on(Screen::Home, lang, false);
                    s.update(Msg::Backend(BackendEvent::Home(JavaTile::Ready {
                        version: "26.3".into(),
                    })));
                    s.focus.top_mut().set(ids::JAVA);
                    s.update(Msg::Nav(NavInput::Accept));
                    s.update(Msg::Backend(BackendEvent::Failed(
                        Origin::Play,
                        Failure {
                            kind: ErrorKind::Other,
                            auth: None,
                            service: None,
                        },
                    )));
                    states.push(s);
                    for state in states {
                        let answers: Vec<FocusId> = state.focus.top().rows().concat();
                        let what = format!("{lang:?} {w}×{h}@{scale} {:?}", state.modal());
                        assert_eq!(answers.len(), 3, "{what}");
                        let viewport = size(px(w), px(h));
                        let (_, cx, _) = show(cx, state, viewport, scale);
                        let modal = test_host::bounds(cx, MODAL);
                        let tops: Vec<_> = (answers.iter())
                            .map(|id| test_host::bounds(cx, leak(widgets::selector(*id))))
                            .inspect(|b| assert!(inside(*b, modal), "{what}: {b:?}"))
                            .map(|b| b.top())
                            .collect();
                        assert!(
                            tops.iter().all(|t| (*t - tops[0]).abs() < px(1.0)),
                            "{what}: answers on more than one line: {tops:?}"
                        );
                    }
                }
            }
        });
    }

    /// Messages and toasts stay on the screen at every size.
    #[test]
    fn messages_and_toasts_fit_every_size() {
        use pgl_core::AuthError;
        test_host::run(|cx| {
            for (w, h, scale) in SIZES {
                for lang in [Lang::Pl, Lang::En] {
                    let what = format!("{lang:?} {w}×{h}@{scale}");
                    let viewport = size(px(w), px(h));
                    let window = Bounds::from_corners(
                        gpui::point(px(0.), px(0.)),
                        gpui::point(px(w), px(h)),
                    );
                    // The longest failure text there is, in a message, with a toast. (A failed
                    // sign-in shows it on the sign-in screen itself:
                    // `the_sign_in_screen_fits_every_size`.)
                    let mut state = state_on(Screen::Home, lang, false);
                    state.update(Msg::Backend(BackendEvent::Failed(
                        Origin::Play,
                        Failure {
                            kind: ErrorKind::Other,
                            auth: Some(AuthError::XboxRefused(2148916238)),
                            service: None,
                        },
                    )));
                    assert!(state.modal().is_some());
                    state.show_toast(i18n::game_ended(lang, true));
                    let answers: Vec<FocusId> = state.focus.top().rows().concat();
                    let (_, cx, _) = show(cx, state, viewport, scale);
                    let rem = theme::rem_for_window(viewport, scale);
                    let modal = test_host::bounds(cx, MODAL);
                    assert!(inside(modal, window), "{what}: {modal:?}");
                    // Its width is the design's: half the grid.
                    assert!(
                        (modal.size.width.as_f32() - theme::DIALOG_REM * rem).abs() < 1.0,
                        "{what}: {modal:?}"
                    );
                    // A failure has a heading, and the heading, the text and the first
                    // answer share one left edge beside the icon.
                    let title = test_host::bounds(cx, widgets::DIALOG_TITLE);
                    let text = test_host::bounds(cx, widgets::DIALOG_TEXT);
                    assert!(inside(title, modal) && inside(text, modal), "{what}");
                    assert!(title.bottom() <= text.top(), "{what}");
                    assert!((title.left() - text.left()).abs() < px(1.0), "{what}");
                    for (i, id) in answers.into_iter().enumerate() {
                        let b = test_host::bounds(cx, leak(widgets::selector(id)));
                        assert!(inside(b, modal), "{what}: {id:?} {b:?} outside {modal:?}");
                        assert!(text.bottom() <= b.top(), "{what}: {id:?}");
                        if i == 0 {
                            assert!((b.left() - text.left()).abs() < px(1.0), "{what}: {b:?}");
                        }
                    }
                    let toast = test_host::bounds(cx, TOAST);
                    assert!(inside(toast, window), "{what}: {toast:?}");
                    let footer = test_host::bounds(cx, chrome::FOOTER);
                    assert!(toast.bottom() <= footer.top(), "{what}: toast over the bar");
                    // The whole page is dimmed, the bar with it (no lit band under the
                    // message). What A and B do in the message is drawn over the dimmed
                    // page, at the tokens' own contrast
                    // (`theme::colours_have_tested_contrast`), where the bar's hints
                    // stand: at the right safe margin, on the footer's line. The page's
                    // own row under it is empty, so nothing shows through twice.
                    let scrim = test_host::bounds(cx, SCRIM);
                    assert!(
                        (scrim.left(), scrim.top()) == (px(0.), px(0.))
                            && (scrim.size.width - px(w)).abs() < px(1.0)
                            && (scrim.size.height - px(h)).abs() < px(1.0),
                        "{what}: {scrim:?}"
                    );
                    assert!(inside(modal, scrim) && inside(footer, scrim), "{what}");
                    let hints = test_host::bounds(cx, MODAL_HINTS);
                    assert!(hints.size.width > px(4.0 * rem), "{what}: no hints");
                    assert!(
                        (hints.right().as_f32() - (w - theme::SAFE_X * rem)).abs() <= 1.0,
                        "{what}: {hints:?}"
                    );
                    assert!(
                        (hints.center().y - footer.center().y).abs() <= px(1.0),
                        "{what}: hints {hints:?}, footer {footer:?}"
                    );
                    assert!(
                        modal.bottom() < hints.top(),
                        "{what}: the message on the hints"
                    );
                    let own = test_host::bounds(cx, chrome::HINTS);
                    assert!(own.size.width < px(1.0), "{what}: {own:?}");
                }
            }
        });
    }

    /// The sizes the sign-in screen is drawn at: those of the shots (the Deck in gaming mode,
    /// a 1080p TV at scale 2 and at scale 1, the Deck's panel at scale 1), the smallest
    /// desktop window and a 4K TV.
    const LOGIN_SIZES: [(f32, f32, f32); 6] = [
        (614.4, 384.0, 2.0),
        (960.0, 540.0, 2.0),
        (1920.0, 1080.0, 1.0),
        (1280.0, 800.0, 1.0),
        (1120.0, 630.0, 1.0),
        (3840.0, 2160.0, 1.0),
    ];

    /// Home's header in a build without the demo badge (the release, Deck shot: the bar ran off the screen while every other test drew the badge, which drops the
    /// lettering earlier): at the Deck's 1280×800 (gaming mode's scale, and at scale 1) and a
    /// 1920×1080 TV (scale 2 and 1), in both languages, signed in and signed out, on every tab,
    /// each tab and the LB and RB glyphs lie whole inside the bar, the header and the window.
    #[test]
    fn home_tabs_fit_without_the_demo_badge() {
        use crate::state::HomeTab;
        let sizes = [
            (614.4, 384.0, 200.0 / 96.0),
            (1280.0, 800.0, 1.0),
            (960.0, 540.0, 2.0),
            (1920.0, 1080.0, 1.0),
        ];
        test_host::run(move |cx| {
            for (w, h, scale) in sizes {
                for lang in [Lang::Pl, Lang::En] {
                    for signed_in in [true, false] {
                        for tab in HomeTab::ALL {
                            let what =
                                format!("{tab:?} {lang:?} {w}×{h}@{scale} signed in: {signed_in}");
                            let mut state = state_on(Screen::Home, lang, true);
                            state.demo = false;
                            state.banner = None;
                            if !signed_in {
                                state.update(Msg::Backend(BackendEvent::Accounts(vec![])));
                                state
                                    .update(Msg::Backend(BackendEvent::Home(JavaTile::NeedsLogin)));
                                assert!(state.signed_out(), "{what}");
                            }
                            state.update(Msg::Pointer {
                                id: ids::home_tab(tab.index()),
                                click: true,
                            });
                            let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                            assert!(cx.debug_bounds(chrome::BADGE).is_none(), "{what}: a badge");
                            let window = gpui::Bounds::new(
                                gpui::point(px(0.0), px(0.0)),
                                size(px(w), px(h)),
                            );
                            let header = test_host::bounds(cx, chrome::HEADER);
                            let bar = test_host::bounds(cx, library_ui::HOME_TABS);
                            assert!(inside(header, window), "{what}: header {header:?}");
                            assert!(inside(bar, header), "{what}: bar {bar:?} in {header:?}");
                            if let Some(brand) = cx.debug_bounds(chrome::BRAND) {
                                assert!(brand.right() < bar.left(), "{what}: {bar:?} on the brand");
                            }
                            let glyphs = [library_ui::HOME_TABS_PREV, library_ui::HOME_TABS_NEXT];
                            let parts = (0..HomeTab::ALL.len())
                                .map(|i| leak(widgets::selector(ids::home_tab(i))))
                                .chain(glyphs);
                            for sel in parts {
                                let part = test_host::try_bounds(cx, sel)
                                    .unwrap_or_else(|| panic!("{what}: no {sel}"));
                                assert!(
                                    inside(part, bar) && inside(part, window),
                                    "{what}: {sel} {part:?} cut (bar {bar:?}, window {window:?})"
                                );
                            }
                        }
                    }
                }
            }
        });
    }

    /// One rule for the screens that are a card and its buttons (the sign-in screen's states,
    /// Konto, the screen shown when the launcher cannot run): the anchor is Home's tile. The
    /// card starts at the tile's top left corner and is as wide as it; it is as tall as what
    /// it says (never taller than the tile, never with an empty lower half), and its buttons
    /// follow under it at the gap Home's buttons keep, starting at Home's left edge, at every
    /// size and in both languages. Home's column is as tall as its box (`home::COLUMN_HIGH_REM`) and starts at the
    /// body's top, as every page does, however tall the window.
    /// Home's tab bar stands above what every tab shows, inside the body, at the Deck's
    /// sizes and at desktop windows from the smallest (`theme::MIN_WINDOW_LOGICAL`) to wide; Biblioteka's six rows fit 1280×800
    /// (and every bigger window) whole, and on a smaller one the list scrolls inside the body.
    /// „Wybierz wersję” is a modal over Nowa gra: its panel inside the window at the smallest
    /// and the Deck's size, the focused version scrolled into the list's view (also after RB a page down), a click
    /// on a version picks it, and a click outside the panel closes it with the version as it was.
    #[test]
    fn the_version_choice_modal_scrolls_picks_and_closes_on_a_click_outside() {
        let (_, msgs) = crate::library::showcase()
            .into_iter()
            .find(|(n, _)| *n == "lib-version-pick")
            .expect("lib-version-pick");
        test_host::run(move |cx| {
            for (w, h) in [(640.0, 360.0), (1280.0, 800.0)] {
                let state = home_in(&msgs, Lang::Pl);
                assert_eq!(state.modal(), Some(&Modal::VersionPick));
                let chosen = state.library.new_game_version().map(str::to_string);
                let (shell, cx, _) = show(cx, state, size(px(w), px(h)), 1.0);
                let window = Bounds::new(gpui::point(px(0.), px(0.)), size(px(w), px(h)));
                let panel = test_host::bounds(cx, MODAL);
                assert!(inside(panel, window), "{w}x{h}: {panel:?}");
                // Above the hints, not over them.
                let hints = test_host::bounds(cx, MODAL_HINTS);
                assert!(
                    panel.bottom() <= hints.top(),
                    "{w}x{h}: {panel:?} over {hints:?}"
                );
                let list = test_host::bounds(cx, VERSION_PICK_LIST);
                assert!(inside(list, panel), "{w}x{h}: {list:?}");
                let focused = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
                    shell.read_with(cx, |s, _| s.state.focus.current())
                };
                let in_view = |cx: &mut VisualTestContext, id: FocusId| {
                    let b = test_host::bounds(cx, leak(widgets::selector(id)));
                    let list = test_host::bounds(cx, VERSION_PICK_LIST);
                    b.top() >= list.top() - px(1.0) && b.bottom() <= list.bottom() + px(1.0)
                };
                let id = focused(&shell, cx);
                assert!(in_view(cx, id), "{w}x{h}: {id:?} out of the list's view");
                // RB: a page down, still in view once the list has scrolled.
                shell.update(cx, |s, _| {
                    s.state.update(Msg::Nav(crate::input::NavInput::NextTab));
                });
                for _ in 0..4 {
                    cx.run_until_parked();
                    draw(cx);
                }
                let paged = focused(&shell, cx);
                assert_ne!(paged, id);
                assert!(
                    in_view(cx, paged),
                    "{w}x{h}: {paged:?} out of the list's view after RB"
                );
                // A click outside the panel: closed, the version as it was.
                let outside = gpui::point(px(4.0), px(4.0));
                assert!(!panel.contains(&outside));
                cx.simulate_click(outside, Modifiers::none());
                cx.run_until_parked();
                draw(cx);
                shell.read_with(cx, |s, _| {
                    assert_eq!(s.state.modal(), None, "{w}x{h}");
                    assert_eq!(
                        s.state.library.new_game_version().map(str::to_string),
                        chosen
                    );
                });
            }
            // A click on a version picks it and closes the list.
            let state = home_in(&msgs, Lang::En);
            let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            let next = crate::library::ids::pick_version(1);
            let want = shell.read_with(cx, |s, _| {
                s.state.library.new_game_versions()[1].to_string()
            });
            let at = test_host::bounds(cx, leak(widgets::selector(next))).center();
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            shell.read_with(cx, |s, _| {
                assert_eq!(s.state.modal(), None);
                assert_eq!(s.state.library.new_game_version(), Some(want.as_str()));
            });
        });
    }

    #[test]
    fn serwery_headings_with_kept_servers_are_headings_not_removable_rows() {
        // With kept servers, each game's heading row held two buttons and was drawn as an
        // entry with an action: an empty card and a „Usuń”. Every game must show its name, its two buttons, and
        // no Usuń but the servers' own.
        let all = crate::library::showcase();
        let (_, msgs) = all.iter().find(|(n, _)| *n == "lib-servers-kept").unwrap();
        let msgs = msgs.clone();
        test_host::run(move |cx| {
            for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
                let state = home_in(&msgs, Lang::Pl);
                let (shell, cx, _) = show(cx, state, size(px(w), px(h)), 1.0);
                // The services' own answer arrives after the open (the fake keeps none): the kept servers.
                shell.update(cx, |s, _| {
                    s.state
                        .update(Msg::Library(crate::library::Event::KeptServers(2)));
                });
                cx.run_until_parked();
                draw(cx);
                let (games, removes, names) = shell.read_with(cx, |s, _| {
                    let lib = &s.state.library;
                    let rows = s.state.rows_for(Screen::Home);
                    let heads = rows
                        .iter()
                        .filter(|r| r.len() == 2 && r[0].name == "server-add")
                        .count();
                    let removes = rows
                        .iter()
                        .flatten()
                        .filter(|id| id.name == "server-remove")
                        .count();
                    let servers: usize = lib
                        .overview(crate::library::Page::Servers)
                        .iter()
                        .map(|&g| lib.game_count(crate::library::Page::Servers, g))
                        .sum();
                    let names = (0..lib.instance_list().len())
                        .all(|g| !lib.instance_list()[g].name.get(Lang::Pl).is_empty());
                    assert_eq!(removes, servers);
                    (heads, removes, names)
                });
                assert!(
                    games >= 2 && removes > 0 && names,
                    "{w}x{h}: {games} {removes} {names}"
                );
                // A heading row's first button is „Dodaj serwer”, drawn as a button (not an entry card).
                let add = test_host::bounds(
                    cx,
                    leak(widgets::selector(crate::library::ids::server_add(0))),
                );
                assert!(add.size.width < px(w) * 0.6, "{w}x{h}: {add:?}");
            }
        });
    }

    #[test]
    fn dolacz_is_drawn_first_beside_each_server_and_a_click_joins_it() {
        // „Dołącz” on Serwery: every server of a game that can join one has it, right after the server and before the
        // muted Edytuj, on the server's line where there is room (1280x800) and in a narrow window too (940x1030),
        // in both languages; a click starts the row's game straight into the row's server (the backend's command).
        let all = crate::library::showcase();
        let (_, msgs) = all.iter().find(|(n, _)| *n == "lib-servers").unwrap();
        let msgs = msgs.clone();
        test_host::run(move |cx| {
            for (w, h) in [(1280.0, 800.0), (940.0, 1030.0)] {
                for lang in [Lang::Pl, Lang::En] {
                    let what = format!("{w}x{h} {lang:?}");
                    let state = home_in(&msgs, lang);
                    let (shell, cx, rig) = show(cx, state, size(px(w), px(h)), 1.0);
                    let (rows, first) = shell.read_with(cx, |s, _| {
                        let lib = &s.state.library;
                        let first = lib.server_at(crate::library::game_item(0, 0)).cloned();
                        (s.state.rows_for(Screen::Home), first)
                    });
                    let server_rows: Vec<&Vec<FocusId>> =
                        rows.iter().filter(|r| r[0].name == "server").collect();
                    assert!(!server_rows.is_empty(), "{what}");
                    let mut drawn = 0;
                    for row in server_rows {
                        let k = row[0].index as usize;
                        let join = crate::library::ids::server_join(k);
                        assert_eq!(row.get(1), Some(&join), "{what}: {row:?}");
                        let (Some(j), Some(e)) = (
                            test_host::try_bounds(cx, leak(widgets::selector(join))),
                            test_host::try_bounds(
                                cx,
                                leak(widgets::selector(crate::library::ids::server_edit(k))),
                            ),
                        ) else {
                            // Below the fold: not drawn.
                            continue;
                        };
                        drawn += 1;
                        assert!(
                            (j.top() - e.top()).abs() < px(1.0) && j.right() <= e.left(),
                            "{what}: Dołącz {j:?} not before Edytuj {e:?}"
                        );
                        if w > 1000.0 {
                            let main = test_host::bounds(cx, leak(widgets::selector(row[0])));
                            assert!(
                                j.top() < main.bottom() && j.bottom() > main.top(),
                                "{what}: Dołącz {j:?} not on the server's line {main:?}"
                            );
                        }
                    }
                    assert!(drawn > 0, "{what}: no Dołącz drawn");
                    let join = crate::library::ids::server_join(0);
                    let at_join = test_host::bounds(cx, leak(widgets::selector(join))).center();
                    cx.simulate_click(at_join, Modifiers::none());
                    cx.run_until_parked();
                    let want = Cmd::JoinServer {
                        instance: "main".into(),
                        address: first.expect("a server").address,
                    };
                    assert!(
                        rig.fake.sent.borrow().contains(&want),
                        "{what}: {:?}",
                        rig.fake.sent.borrow()
                    );
                }
            }
        });
    }

    #[test]
    fn every_library_page_scrolls_as_one_and_brings_its_back_into_view() {
        // UI polish items 1, 3 and 5 (they replace audit item 2's pinned Wstecz, which with the rows above the list left
        // two rows of Mody on a TV): a Library page scrolls as one, Wstecz is its last focus row and a row of its list;
        // the focus walked down to it brings every row, Wstecz last, whole into the body; the bar's Wstecz hint (a
        // button for the mouse and touch) is in view all the while and a click on Wstecz goes back.
        let pages = [
            "lib-mods",
            "mods-browse",
            "lib-versions",
            "lib-new-game",
            "lib-add-game",
            "lib-logo",
            "lib-skins",
            "lib-servers",
        ];
        let all = crate::library::showcase();
        test_host::run(move |cx| {
            let mut skipped = Vec::new();
            for name in pages {
                let (_, msgs) = all.iter().find(|(n, _)| *n == name).expect(name);
                for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0), (960.0, 540.0)] {
                    let what = format!("{name} {w}x{h}");
                    let state = home_in(msgs, Lang::Pl);
                    let screen = state.screen();
                    if !matches!(screen, Screen::Library(_)) {
                        // A page shown inside Home (a tab): no way back row there.
                        skipped.push(format!("{name}: {screen:?}"));
                        continue;
                    }
                    let (shell, cx, _) = show(cx, state, size(px(w), px(h)), 1.0);
                    let rows = shell.read_with(cx, |s, _| s.state.focus.root().rows().to_vec());
                    assert_eq!(
                        rows.last().map(|r| r[0]),
                        Some(ids::BACK),
                        "{what}: the last row"
                    );
                    let mut steps = 0;
                    loop {
                        let body = test_host::bounds(cx, chrome::BODY);
                        let current = shell.read_with(cx, |s, _| s.state.focus.current());
                        let drawn = test_host::try_bounds(cx, leak(widgets::selector(current)));
                        assert!(
                            drawn.is_some_and(|b| inside(b, body)),
                            "{what}: {current:?} at {drawn:?} not whole in {body:?}"
                        );
                        let hint =
                            test_host::bounds(cx, leak(chrome::hint_selector(NavInput::Back)));
                        assert!(hint.size.height > px(0.0), "{what}: the bar's Wstecz");
                        if current == ids::BACK {
                            break;
                        }
                        shell.update_in(cx, |shell, window, cx| {
                            shell.dispatch(Msg::Nav(NavInput::Move(Dir::Down)), window, cx);
                        });
                        cx.run_until_parked();
                        draw(cx);
                        draw(cx);
                        steps += 1;
                        assert!(steps < 80, "{what}: Wstecz never focused");
                    }
                    // Wstecz is in the page's list, not pinned under it.
                    let list = test_host::bounds(cx, library_ui::LIBRARY_LIST);
                    let button = test_host::bounds(cx, leak(widgets::selector(ids::BACK)));
                    assert!(
                        button.top() >= list.top() - px(1.0)
                            && button.bottom() <= list.bottom() + px(1.0),
                        "{what}: Wstecz {button:?} outside the list {list:?}"
                    );
                    cx.simulate_click(button.center(), Modifiers::none());
                    cx.run_until_parked();
                    assert_ne!(at(&shell, cx).0, screen, "{what}: the click went back");
                }
            }
            assert!(
                skipped.len() <= 4,
                "most pages are Library screens: {skipped:?}"
            );
        });
    }

    #[test]
    fn a_click_on_a_hint_does_what_its_input_does_once() {
        // Audit items 3 and 22: the bar's hints are buttons for the mouse and touch. Wstecz on Ustawienia goes back (as
        // the mouse: the hover keeps working after it); over „Wybierz wersję” its Wstecz hint and its Anuluj close
        // only the list (never the page under it too), the version as it was.
        test_host::run(move |cx| {
            let state = state_on(Screen::Settings, Lang::Pl, false);
            let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            let chip = test_host::bounds(cx, leak(chrome::hint_selector(NavInput::Back)));
            cx.simulate_click(chip.center(), Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            assert_eq!(at(&shell, cx).0, Screen::Home);
            assert_eq!(
                shell.read_with(cx, |s, _| s.state.last_input),
                Some(crate::input::Device::Mouse)
            );
            let (_, msgs) = crate::library::showcase()
                .into_iter()
                .find(|(n, _)| *n == "lib-version-pick")
                .expect("lib-version-pick");
            for target in [
                leak(chrome::hint_selector(NavInput::Back)),
                leak(widgets::selector(VERSION_PICK_CANCEL)),
            ] {
                let state = home_in(&msgs, Lang::Pl);
                let screen = state.screen();
                let chosen = state.library.new_game_version().map(str::to_string);
                let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
                let b = test_host::bounds(cx, target);
                cx.simulate_click(b.center(), Modifiers::none());
                cx.run_until_parked();
                draw(cx);
                shell.read_with(cx, |s, _| {
                    assert_eq!(s.state.modal(), None, "{target}");
                    assert_eq!(s.state.screen(), screen, "{target}: the page stays");
                    assert_eq!(
                        s.state.library.new_game_version().map(str::to_string),
                        chosen
                    );
                });
            }
        });
    }

    #[test]
    fn every_showcase_hover_lands_where_it_points() {
        // Audit item 4 gates a hover after a key until the pointer really moves: a showcase (the rig's shots) that
        // hovers after keys must say the pointer moved first, or its focus would silently stay elsewhere.
        let lists = [
            home::showcase(),
            settings::showcase(),
            login::showcase(),
            crate::library::showcase(),
        ];
        let mut wrong = Vec::new();
        for list in lists {
            for (name, msgs) in list {
                let mut state = state_on(Screen::Home, Lang::Pl, false);
                for msg in msgs {
                    let hover = match &msg {
                        Msg::Pointer { id, click: false } => Some(*id),
                        _ => None,
                    };
                    state.update(msg);
                    if let Some(id) = hover
                        && state.focus.top().contains(id)
                        && !state.osk_open()
                        && !state.game_running
                        && state.focus.current() != id
                    {
                        wrong.push(format!(
                            "{name}: hover on {id:?} left the focus on {:?}",
                            state.focus.current()
                        ));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Review 1.0 item 14: Biblioteka's „Edytuj” draws its items one kind to a line (content, the game, its copies),
    /// each line left-aligned, and its last line under a hairline: „Anuluj” at the start and the removal at the far
    /// end in the danger colour, never beside it. Every button inside the panel at every size, in both languages.
    #[test]
    fn the_edit_menu_groups_its_items_and_keeps_removal_apart() {
        let sizes = SIZES
            .into_iter()
            .chain([(1280.0, 800.0, 1.0), (940.0, 1030.0, 1.0)]);
        test_host::run(move |cx| {
            for (w, h, scale) in sizes.clone() {
                for lang in [Lang::Pl, Lang::En] {
                    for name in ["lib-edit", "lib-edit-full", "lib-pack-update-edit"] {
                        let what = format!("{name} {lang:?} {w}×{h}@{scale}");
                        let (_, msgs) = crate::library::showcase()
                            .into_iter()
                            .find(|(n, _)| *n == name)
                            .expect(name);
                        let state = home_in(&msgs, lang);
                        let Some(Modal::Card(menu)) = state.modal().cloned() else {
                            panic!("{what}: no menu");
                        };
                        assert!(menu.edit, "{what}");
                        let rows: Vec<Vec<FocusId>> = state.focus.top().rows().to_vec();
                        let (lines, remove) = menu.lines();
                        assert!(remove.is_some(), "{what}");
                        let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                        let modal = test_host::bounds(cx, MODAL);
                        let at = |cx: &mut VisualTestContext, id: FocusId| {
                            test_host::bounds(cx, leak(widgets::selector(id)))
                        };
                        for id in rows.concat() {
                            assert!(inside(at(cx, id), modal), "{what}: {id:?} {:?}", at(cx, id));
                        }
                        // One drawn line per focus row, the lines in order, each starting at one left edge.
                        let left = at(cx, rows[0][0]).left();
                        let mut above = px(f32::MIN);
                        for row in &rows {
                            let first = at(cx, row[0]);
                            assert!((first.left() - left).abs() < px(1.0), "{what}: {row:?}");
                            assert!(first.top() > above, "{what}: {row:?}");
                            for id in row {
                                assert!(
                                    (at(cx, *id).top() - first.top()).abs() < px(1.0),
                                    "{what}: {id:?}"
                                );
                            }
                            above = first.top();
                        }
                        assert_eq!(rows.len(), lines.len() + 1, "{what}: {rows:?}");
                        // The last line: Anuluj first, the removal at the panel's far end, the hairline over both.
                        let last = rows.last().unwrap();
                        assert_eq!(last[0], ids::MODAL_NO, "{what}");
                        let cancel = at(cx, ids::MODAL_NO);
                        let removal = at(cx, last[1]);
                        assert!(removal.right() > modal.center().x, "{what}: {removal:?}");
                        assert!(
                            removal.left() - cancel.right() > cancel.size.width,
                            "{what}: Usuń beside Anuluj: {cancel:?} {removal:?}"
                        );
                        let rule = test_host::bounds(cx, CARD_MENU_RULE);
                        assert!(rule.bottom() <= cancel.top(), "{what}: {rule:?}");
                        assert!(
                            rule.top() >= at(cx, rows[rows.len() - 2][0]).bottom(),
                            "{what}"
                        );
                    }
                }
            }
        });
    }

    /// A pack's update: the mark stays inside its game's tile beside the name, and the question before a move to a
    /// newer Minecraft (its long text, three answers) stays inside the window with every answer inside it, at the
    /// app's sizes in both languages.
    #[test]
    fn a_packs_update_mark_and_its_move_question_fit() {
        let sizes = SIZES
            .into_iter()
            .chain([(1280.0, 800.0, 1.0), (940.0, 1030.0, 1.0)]);
        let msgs_of = |name: &str| {
            (crate::library::showcase().into_iter())
                .find(|(n, _)| *n == name)
                .expect("showcase state")
                .1
        };
        let (mark, question) = (
            msgs_of("lib-pack-update-mark"),
            msgs_of("lib-pack-update-move"),
        );
        test_host::run(move |cx| {
            for (w, h, scale) in sizes.clone() {
                for lang in [Lang::Pl, Lang::En] {
                    let what = format!("{lang:?} {w}×{h}@{scale}");
                    let state = home_in(&mark, lang);
                    assert!(state.library.pack_update_of("main").is_some(), "{what}");
                    let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                    // The shell asked its own (test) services at its start, which know of no update: said again.
                    let again = mark.last().cloned().expect("the update");
                    shell.update(cx, |s, cx| {
                        s.state.update(again);
                        cx.notify();
                    });
                    cx.run_until_parked();
                    draw(cx);
                    let chip = test_host::bounds(cx, library_ui::PACK_UPDATE_MARK);
                    let tile = test_host::bounds(cx, leak(library_ui::lib_tile(3)));
                    assert!(
                        chip.size.width > px(0.) && inside(chip, tile),
                        "{what}: {chip:?} in {tile:?}"
                    );

                    let state = home_in(&question, lang);
                    let Some(Modal::Library(confirm)) = state.modal().cloned() else {
                        panic!("{what}: no question: {:?}", state.modal());
                    };
                    let (kind, title, text, yes) = library_ui::confirm_text(lang, &confirm);
                    assert_eq!(
                        (kind, title, yes),
                        (
                            widgets::Notice::Warning,
                            Str::LibUpdatePackMoveTitle,
                            Str::LibUpdatePack
                        ),
                        "{what}"
                    );
                    assert!(
                        text.contains("26.3") && text.contains("26.4") && text.contains("1.9"),
                        "{text}"
                    );
                    let rows: Vec<Vec<FocusId>> = state.focus.top().rows().to_vec();
                    assert_eq!(
                        rows,
                        [vec![ids::MODAL_NO, ids::MODAL_YES, ids::MODAL_ALT]],
                        "{what}"
                    );
                    // The worlds are converted for good: the focus starts on „Anuluj”.
                    assert_eq!(state.focus.current(), ids::MODAL_NO, "{what}");
                    let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                    let modal = test_host::bounds(cx, MODAL);
                    let window = Bounds::new(gpui::point(px(0.), px(0.)), size(px(w), px(h)));
                    assert!(inside(modal, window), "{what}: {modal:?}");
                    for id in rows.concat() {
                        let at = test_host::bounds(cx, leak(widgets::selector(id)));
                        assert!(inside(at, modal), "{what}: {id:?} {at:?} in {modal:?}");
                    }
                }
            }
        });
    }

    #[test]
    fn the_slider_cards_menu_and_arrows_take_the_mouse() {
        // Audit items 10 and 11: a card's „…” opens its menu (never Play), a press on the strip's right arrow brings
        // the next card in, focused, and the left one back.
        let (_, msgs) = crate::library::showcase()
            .into_iter()
            .find(|(n, _)| *n == "card-menu")
            .expect("card-menu");
        test_host::run(move |cx| {
            // The showcase's menu (opened by a right click) closed first.
            let mut state = home_in(&msgs, Lang::Pl);
            state.update(Msg::Nav(NavInput::Back));
            assert_eq!(state.modal(), None);
            let (shell, cx, rig) = show(cx, state, size(px(960.), px(540.)), 1.0);
            // Installed packs (games with a menu), as the state tests' `with_packs_installed`.
            shell.update(cx, |s, _| {
                let mut list = crate::library::fake::instances();
                for (i, pack) in ["shadery", "shadery-plynne", "split"]
                    .into_iter()
                    .enumerate()
                {
                    list[i + 1].pack = Some(pack.into());
                    // On their pack's version: no move starts by itself here.
                    list[i + 1].minecraft = crate::library::packs::PACKS_MINECRAFT.into();
                }
                s.state.update(Msg::Library(crate::library::Event::Packs(
                    crate::library::packs::ready(),
                )));
                s.state
                    .update(Msg::Library(crate::library::Event::Instances(Ok(list))));
            });
            cx.run_until_parked();
            draw(cx);
            let shown: Vec<usize> = (0..12)
                .filter(|&i| test_host::try_bounds(cx, leak(library_ui::slide_menu(i))).is_some())
                .collect();
            let menus: Vec<usize> = shell.read_with(cx, |s, _| {
                (0..s.state.library.slides().len())
                    .filter(|&i| s.state.has_card_menu(crate::library::ids::slide(i)))
                    .collect()
            });
            let drawn: Vec<usize> = (0..12)
                .filter(|&i| {
                    test_host::try_bounds(
                        cx,
                        leak(widgets::selector(crate::library::ids::slide(i))),
                    )
                    .is_some()
                })
                .collect();
            assert!(
                !shown.is_empty(),
                "no card shows its …: menus {menus:?}, cards drawn {drawn:?}"
            );
            let i = shown[0];
            let sent = rig.fake.sent.borrow().len();
            let dots = test_host::bounds(cx, leak(library_ui::slide_menu(i)));
            cx.simulate_click(dots.center(), Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            shell.read_with(cx, |s, _| {
                assert!(
                    matches!(s.state.modal(), Some(Modal::Card(_))),
                    "{:?}",
                    s.state.modal()
                );
            });
            assert_eq!(rig.fake.sent.borrow().len(), sent, "nothing started");
            cx.simulate_keystrokes("escape");
            draw(cx);
            let right = format!("{}-more-false", library_ui::SLIDER);
            let Some(arrow) = test_host::try_bounds(cx, leak(right)) else {
                return; // every card fits at this size: no arrows to press
            };
            let n = shell.read_with(cx, |s, _| s.state.library.slides().len());
            let focus =
                |cx: &mut VisualTestContext| shell.read_with(cx, |s, _| s.state.focus.current());
            cx.simulate_click(arrow.center(), Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            let after = focus(cx);
            assert_eq!(after.name, crate::library::ids::slide(0).name);
            assert!((after.index as usize) < n);
            let drawn = test_host::try_bounds(cx, leak(widgets::selector(after)));
            assert!(drawn.is_some(), "{after:?} brought into the strip");
            let left = format!("{}-more-true", library_ui::SLIDER);
            let arrow = test_host::bounds(cx, leak(left));
            cx.simulate_click(arrow.center(), Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            assert!(focus(cx).index < after.index, "the left arrow goes back");
        });
    }

    #[test]
    fn a_press_on_a_scrollbar_scrolls_its_list_there() {
        // Audit item 8: the track takes a click or a tap (and a drag along it); the focus stays where it was.
        let (_, msgs) = crate::library::showcase()
            .into_iter()
            .find(|(n, _)| *n == "lib-version-pick")
            .expect("lib-version-pick");
        test_host::run(move |cx| {
            let state = home_in(&msgs, Lang::Pl);
            let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            let focus = shell.read_with(cx, |s, _| s.state.focus.current());
            let offset = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
                shell.read_with(cx, |s, _| s.pick_scroll.offset().y)
            };
            let bar = test_host::bounds(cx, "scrollbar");
            let before = offset(&shell, cx);
            let low = gpui::point(bar.center().x, bar.bottom() - px(2.0));
            cx.simulate_click(low, Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            assert!(offset(&shell, cx) < before, "the list went down");
            let high = gpui::point(bar.center().x, bar.top() + px(1.0));
            cx.simulate_click(high, Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            assert_eq!(offset(&shell, cx), px(0.), "and back to its top");
            shell.read_with(cx, |s, _| {
                assert_eq!(s.state.focus.current(), focus);
                assert!(
                    s.state.modal().is_some(),
                    "a press on the bar is no click outside"
                );
            });
        });
    }

    /// Podzielony ekran's „Gracze” is a row whose value Left and Right change: the hint bar says „Zmień” there, as
    /// it does for Ustawienia's Język (it said only „Nawigacja”).
    #[test]
    fn a_home_tabs_stepper_row_says_change_in_the_hint_bar() {
        use crate::state::HomeTab;
        test_host::run(move |cx| {
            let mut state = state_on(Screen::Home, Lang::Pl, false);
            state.update(Msg::Pointer {
                id: ids::home_tab(HomeTab::Split.index()),
                click: true,
            });
            let players = crate::library::ids::PLAYERS;
            state.update(Msg::Pointer {
                id: players,
                click: true,
            });
            let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            assert_eq!(at(&shell, cx), (Screen::Home, players));
            let hints = shell.read_with(cx, |s, _| s.hints(Screen::Home));
            assert_eq!(
                hints.first(),
                Some(&(NavInput::Move(Dir::Left), Str::Change)),
                "{hints:?}"
            );
        });
    }

    #[test]
    fn a_click_on_a_choice_rows_arrow_steps_once_that_way() {
        // A click on the left arrow stepped forward (a click anywhere on the row did). Every click
        // on `‹` steps back once and on `›` forward once; Podzielony ekran's Gracze (a stepper that stops at its ends)
        // and Ustawienia's Język (a choice that wraps).
        use crate::state::HomeTab;
        test_host::run(move |cx| {
            let mut state = state_on(Screen::Home, Lang::Pl, false);
            state.update(Msg::Pointer {
                id: ids::home_tab(HomeTab::Split.index()),
                click: true,
            });
            let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            let players = crate::library::ids::PLAYERS;
            let n = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
                shell.read_with(cx, |s, _| s.state.library.players)
            };
            let start = n(&shell, cx);
            let arrow = |cx: &mut VisualTestContext, side: &str| {
                let sel = leak(format!("{}-{side}", widgets::selector(players)));
                test_host::bounds(cx, sel).center()
            };
            assert_eq!(start, 2);
            let more = arrow(cx, "more");
            for _ in 0..2 {
                cx.simulate_click(more, Modifiers::none());
                cx.run_until_parked();
                draw(cx);
            }
            assert_eq!(n(&shell, cx), start + 2, "two steps forward");
            let less = arrow(cx, "less");
            cx.simulate_click(less, Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            assert_eq!(n(&shell, cx), start + 1, "one step back");
            let focus = shell.read_with(cx, |s, _| s.state.focus.current());
            assert_eq!(focus, players, "the row keeps the focus");
        });
    }

    #[test]
    fn every_focus_is_shown_whole_in_small_windows() {
        // The any-size net: in a window smaller than a screen's layout, every item the focus can
        // stand on is scrolled into full view inside the body, and nothing runs past the window's right edge.
        use crate::state::HomeTab;
        let sizes = [
            (941.0, 506.0, Lang::Pl),
            (941.0, 1026.0, Lang::En),
            (800.0, 480.0, Lang::En),
            (640.0, 360.0, Lang::Pl),
        ];
        // Graj also after a game that ended with an error: the report's offer stands under the column.
        let screens: Vec<(Screen, Option<HomeTab>, bool)> = HomeTab::ALL
            .into_iter()
            .map(|t| (Screen::Home, Some(t), false))
            .chain([(Screen::Home, Some(HomeTab::Play), true)])
            // Konto with two accounts (a list longer than the column Home's stage is laid out for).
            .chain([(Screen::Account, None, true)])
            .chain(
                [
                    Screen::Settings,
                    Screen::Account,
                    Screen::Steam,
                    Screen::Diagnostics,
                    Screen::About,
                    Screen::Updates,
                    Screen::Library(crate::library::Page::Mods),
                    Screen::Library(crate::library::Page::Versions),
                    Screen::Library(crate::library::Page::Skins),
                    Screen::Library(crate::library::Page::NewGame),
                    Screen::Library(crate::library::Page::ServerForm),
                ]
                .into_iter()
                .map(|s| (s, None, false)),
            )
            .collect();
        test_host::run(move |cx| {
            for (w, h, lang) in sizes {
                for &(screen, tab, crashed) in &screens {
                    let what = format!("{screen:?} {tab:?} crashed={crashed} {lang:?} {w}×{h}");
                    let mut state = state_on(screen, lang, false);
                    if crashed && screen == Screen::Account {
                        state.update(Msg::Backend(BackendEvent::Accounts(
                            ["Gracz_Demo", "Drugi_Gracz"]
                                .iter()
                                .enumerate()
                                .map(|(i, n)| PlayerSummary {
                                    name: (*n).into(),
                                    uuid: i.to_string(),
                                    needs_sign_in: false,
                                })
                                .collect(),
                        )));
                    } else if crashed {
                        state.update(Msg::Backend(BackendEvent::GameStarted));
                        state.update(Msg::Backend(BackendEvent::GameExited {
                            code: Some(1),
                            log: "/x/game.log".into(),
                        }));
                    }
                    if let Some(tab) = tab {
                        state.update(Msg::Pointer {
                            id: ids::home_tab(tab.index()),
                            click: true,
                        });
                    }
                    let (shell, cx, _) = show(cx, state, size(px(w), px(h)), 1.0);
                    let rows = shell.read_with(cx, |s, _| s.state.focus.root().rows().to_vec());
                    for id in rows.concat() {
                        if id.name == ids::home_tab(0).name {
                            continue;
                        }
                        shell.update(cx, |shell, _| {
                            shell.state.focus.top_mut().set(id);
                            shell.keep_focus_in_view();
                        });
                        for _ in 0..4 {
                            draw(cx);
                        }
                        let net = test_host::bounds(cx, BODY_NET);
                        let Some(item) = test_host::try_bounds(cx, leak(widgets::selector(id)))
                        else {
                            panic!("{what}: {id:?} not drawn");
                        };
                        // Up and down: whole in the body (an item taller than the body shows its top). Across:
                        // inside the window (Home's tile may reach into the safe margin, as it always did).
                        let eps = px(1.0);
                        let whole = if item.size.height > net.size.height {
                            item.top() >= net.top() - eps
                        } else {
                            item.top() >= net.top() - eps && item.bottom() <= net.bottom() + eps
                        };
                        assert!(whole, "{what}: {id:?} {item:?} not in view in {net:?}");
                        assert!(
                            item.left() >= -eps && item.right() <= px(w) + eps,
                            "{what}: {id:?} {item:?} past the window's edge"
                        );
                    }
                }
            }
        });
    }

    #[test]
    fn home_tabs_stand_above_every_tab_and_the_library_fits() {
        use crate::state::HomeTab;
        let sizes = HOME_SIZES.into_iter().chain([
            (800.0, 500.0, 1.0),
            (640.0, 480.0, 1.0),
            (640.0, 360.0, 1.0),
            (640.0, 900.0, 1.0),
            (2560.0, 1080.0, 1.0),
            (1024.0, 768.0, 1.0),
        ]);
        test_host::run(move |cx| {
            for (w, h, scale) in sizes {
                for lang in [Lang::Pl, Lang::En] {
                    let viewport = size(px(w), px(h));
                    for tab in HomeTab::ALL {
                        let what = format!("{tab:?} {lang:?} {w}×{h}@{scale}");
                        let mut state = state_on(Screen::Home, lang, false);
                        state.update(Msg::Pointer {
                            id: ids::home_tab(tab.index()),
                            click: true,
                        });
                        let (_, cx, _) = show(cx, state, viewport, scale);
                        let body = test_host::bounds(cx, chrome::BODY);
                        let header = test_host::bounds(cx, chrome::HEADER);
                        let bar = test_host::bounds(cx, library_ui::HOME_TABS);
                        assert!(
                            inside(bar, header),
                            "{what}: bar {bar:?} outside {header:?}"
                        );
                        if let Some(badge) = cx.debug_bounds(chrome::BADGE) {
                            assert!(bar.right() <= badge.left(), "{what}: {bar:?} on the badge");
                        }
                        if let Some(brand) = cx.debug_bounds(chrome::BRAND) {
                            assert!(brand.right() < bar.left(), "{what}: {bar:?} on the brand");
                        }
                        for i in 0..HomeTab::ALL.len() {
                            let t =
                                test_host::bounds(cx, leak(widgets::selector(ids::home_tab(i))));
                            assert!(inside(t, bar), "{what}: tab {i} {t:?}");
                        }
                        let below = match tab {
                            HomeTab::Play => ids::JAVA,
                            HomeTab::Library => crate::library::ids::tile_set(0),
                            HomeTab::Servers => crate::library::ids::SERVER_ADD,
                            HomeTab::Worlds => crate::library::ids::world(0),
                            HomeTab::Split => crate::library::ids::PLAYERS,
                            HomeTab::Profile => ids::account_action(0),
                        };
                        let first = test_host::bounds(cx, leak(widgets::selector(below)));
                        // (In the smallest window Home's column already rises into the
                        // header's height, tabs or not; the bar adds nothing to that.)
                        assert!(
                            bar.bottom() <= first.top() || header.bottom() > first.top(),
                            "{what}: {bar:?} over {first:?}"
                        );
                        if tab == HomeTab::Library {
                            // Polecamy's last tile stands whole under the bar.
                            let last = test_host::bounds(
                                cx,
                                leak(widgets::selector(crate::library::ids::tile_set(2))),
                            );
                            let big = w / scale >= 1280.0 && h / scale >= 800.0;
                            if big {
                                assert!(inside(last, body), "{what}: last row {last:?}");
                            }
                            assert!(last.left() >= body.left(), "{what}");
                        }
                    }
                }
            }
        });
    }

    #[test]
    fn card_screens_stand_where_home_stands() {
        test_host::run(|cx| {
            // And a tall narrow window (940×1030): a centred column left an empty band under the tab bar there.
            for (w, h, scale) in LOGIN_SIZES.into_iter().chain([(940.0, 1030.0, 1.0)]) {
                let viewport = size(px(w), px(h));
                let rem = theme::rem_for_window(viewport, scale);
                for lang in [Lang::Pl, Lang::En] {
                    let at = format!("{lang:?} {w}×{h}@{scale}");
                    let (tile, settings, column, quit, body) = {
                        let (_, cx, _) =
                            show(cx, state_on(Screen::Home, lang, false), viewport, scale);
                        (
                            test_host::bounds(cx, leak(widgets::selector(ids::JAVA))),
                            test_host::bounds(cx, leak(widgets::selector(ids::ACCOUNT))),
                            test_host::bounds(cx, home::COLUMN),
                            test_host::bounds(cx, leak(widgets::selector(ids::QUIT))),
                            test_host::bounds(cx, chrome::BODY),
                        )
                    };
                    assert!(
                        (column.top() - body.top()).abs() <= px(1.0),
                        "{at}: Home's column starts at {:?}, the body at {:?}",
                        column.top(),
                        body.top()
                    );
                    // The row of buttons ends inside the column.
                    assert!(
                        quit.right() <= column.right() + px(1.0),
                        "{at}: Wyjdź {quit:?} leaves the column {column:?}"
                    );
                    let high = home::COLUMN_HIGH_REM * rem;
                    assert!(
                        (column.size.height.as_f32() - high).abs() <= 1.0,
                        "{at}: Home's column is {:?}, the box {high}",
                        column.size.height
                    );
                    let anchored = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
                        (a.left() - b.left()).abs() <= px(1.0)
                            && (a.top() - b.top()).abs() <= px(1.0)
                            && (a.size.width - b.size.width).abs() <= px(1.0)
                    };
                    let gap = settings.top() - tile.bottom();
                    let mut cards: Vec<(String, AppState, &'static str, FocusId)> = Vec::new();
                    for (name, msgs) in login::showcase() {
                        let state = home_in(&msgs, lang);
                        if state.screen() == Screen::Login
                            && login::panel_text(lang, &state.login).is_some()
                        {
                            // „Wstecz” is the first button of the row (review item 18).
                            cards.push((name.to_string(), state, login::PANEL, ids::BACK));
                        }
                    }
                    // Signed in, Konto is a list, not a card (`the_settings_screens_fit_every_size`).
                    let mut nobody = state_on(Screen::Account, lang, false);
                    nobody.update(Msg::Backend(BackendEvent::Accounts(vec![])));
                    cards.push(("account-nobody".into(), nobody, account::PANEL, ids::BACK));
                    cards.push((
                        "busy".into(),
                        state_on(Screen::Busy, lang, false),
                        BUSY,
                        ids::QUIT,
                    ));
                    for (name, state, selector, first) in cards {
                        let what = format!("{name} {at}");
                        let (_, cx, _) = show(cx, state, viewport, scale);
                        let card = test_host::bounds(cx, selector);
                        assert!(anchored(card, tile), "{what}: card {card:?}, tile {tile:?}");
                        assert!(
                            card.bottom() <= tile.bottom() + px(1.0),
                            "{what}: the card ({card:?}) is taller than the tile ({tile:?})"
                        );
                        let button = test_host::bounds(cx, leak(widgets::selector(first)));
                        assert!(
                            (button.left() - settings.left()).abs() <= px(1.0)
                                && (button.top() - card.bottom() - gap).abs() <= px(1.0),
                            "{what}: buttons at {button:?}, the card {card:?}, gap {gap:?}"
                        );
                        // The heading and the text stay inside the card.
                        let title = test_host::bounds(cx, widgets::CARD_TITLE);
                        assert!(inside(title, card), "{what}: {title:?}");
                        let one_line = theme::HEADING.size * theme::HEADING.line * rem;
                        assert!(
                            (title.size.height.as_f32() - one_line).abs() < 1.0,
                            "{what}: the heading wraps"
                        );
                        let text = test_host::bounds(cx, widgets::CARD_TEXT);
                        assert!(inside(text, card), "{what}: the text runs out ({text:?})");
                        // As tall as what it says: its padding and outline under the last
                        // line, no more.
                        let foot = (card.bottom() - text.bottom()).as_f32() / rem;
                        assert!(
                            (foot - (1.5 + 0.125)).abs() < 0.1,
                            "{what}: {foot} rem under the text"
                        );
                        // Nothing on the right but the castle.
                        assert!(cx.debug_bounds(home::ART).is_some(), "{what}: no picture");
                        // The screen shown instead of Home wears Home's header: the
                        // product's name as its logo.
                        assert_eq!(
                            cx.debug_bounds(chrome::BRAND).is_some(),
                            name == "busy",
                            "{what}"
                        );
                    }
                }
            }
        });
    }

    /// Every page of the Steam screen at every size, in both languages, with the longest copy
    /// and the longest names, built like Home: the card starts at the left edge of Home's
    /// tile and at the tile's top, so the heading never moves between states (only a page
    /// listing several long-named accounts may rise, and only until its buttons end on the
    /// body's foot); the castle is beside it; every part and button lies
    /// inside the body, and the card's text never reaches under the picture.
    #[test]
    fn the_steam_pages_fit_every_size() {
        use crate::backend::{SteamAccount, SteamOutcome};
        use pgl_core::steam::shortcut::{UserProblem, UserReport};
        let long = "Najdłuższa_Nazwa_Konta_Steam_32z";
        let account = |id: &str, problem: Option<UserProblem>, duplicates| SteamAccount {
            report: UserReport {
                user_dir: std::path::PathBuf::from("/home/x/.local/share/Steam/userdata").join(id),
                appid: None,
                created: false,
                problem,
            },
            name: Some(long.to_string()),
            duplicates,
        };
        let exe = std::path::PathBuf::from(
            "/home/x/.local/share/playergency-launcher/bin/playergency-launcher",
        );
        let applied = |accounts: Vec<SteamAccount>, flatpak, restarted| SteamOutcome::Applied {
            accounts,
            flatpak,
            restarted,
            exe: exe.clone(),
        };
        let pages = [
            applied(
                vec![account("1", None, 0), account("2", None, 1)],
                false,
                true,
            ),
            applied(
                vec![
                    account("1", None, 0),
                    account("2", Some(UserProblem::CorruptVdf("x".into())), 0),
                    account("3", Some(UserProblem::Io("x".into())), 0),
                    account("4", Some(UserProblem::Io("x".into())), 0),
                    account("5", Some(UserProblem::Io("x".into())), 0),
                ],
                false,
                true,
            ),
            applied(vec![account("1", None, 0)], true, false),
            applied(vec![], false, false),
            SteamOutcome::FlatpakOnly { exe: exe.clone() },
            SteamOutcome::ShutdownTimedOut,
            SteamOutcome::DesktopOnly,
            SteamOutcome::NoSteam,
        ];
        // The pages that may rise: the two that list several accounts with long names (one
        // also with the notes and the launcher's file to add by hand). Every other page starts
        // at the tile's top at every size.
        const RISE: [&str; 2] = ["page 0", "page 1"];
        let sizes = SIZES.into_iter().chain([(3840.0, 2160.0, 1.0)]);
        test_host::run(move |cx| {
            for (w, h, scale) in sizes {
                for lang in [Lang::Pl, Lang::En] {
                    let viewport = size(px(w), px(h));
                    let rem = theme::rem_for_window(viewport, scale);
                    let tile = {
                        let (_, cx, _) =
                            show(cx, state_on(Screen::Home, lang, false), viewport, scale);
                        test_host::bounds(cx, leak(widgets::selector(ids::JAVA)))
                    };
                    let mut states: Vec<(String, AppState)> = Vec::new();
                    for (i, outcome) in pages.iter().enumerate() {
                        let mut state = state_on(Screen::Steam, lang, false);
                        state.update(Msg::Backend(BackendEvent::Steam(outcome.clone())));
                        states.push((format!("page {i}"), state));
                    }
                    let before = state_on(Screen::Steam, lang, false);
                    let mut working = state_on(Screen::Steam, lang, false);
                    working.steam = crate::state::SteamView::Working { closing: true };
                    states.push(("before".into(), before));
                    states.push(("working".into(), working));
                    for (name, state) in states {
                        let what = format!("{name} {lang:?} {w}×{h}@{scale}");
                        let may_rise = RISE.contains(&name.as_str());
                        let items: Vec<FocusId> = state.focus.top().rows().concat();
                        let (_, cx, _) = show(cx, state, viewport, scale);
                        let body = test_host::bounds(cx, chrome::BODY);
                        let card = test_host::bounds(cx, steam::CARD);
                        let headline = test_host::bounds(cx, steam::HEADLINE);
                        assert!(inside(card, body), "{what}: card {card:?} outside {body:?}");
                        assert!(inside(headline, card), "{what}: headline {headline:?}");
                        assert!(
                            (card.left() - tile.left()).abs() <= px(1.),
                            "{what}: {card:?}"
                        );
                        assert!(
                            (card.size.width.as_f32() - steam::CARD_REM * rem).abs() <= 1.0,
                            "{what}: card {card:?}"
                        );
                        let at_tile = (card.top() - tile.top()).abs() <= px(1.);
                        assert!(
                            at_tile || may_rise,
                            "{what}: the card {card:?} does not start where the tile {tile:?} does"
                        );
                        // A page that rose did so only as much as it must: its buttons end on
                        // the body's foot, and it never starts below the tile.
                        if !at_tile {
                            assert!(card.top() < tile.top(), "{what}: {card:?} sank");
                            let foot = items
                                .iter()
                                .map(|id| test_host::bounds(cx, leak(widgets::selector(*id))))
                                .map(|b| b.bottom())
                                .fold(px(0.), |a, b| if b > a { b } else { a });
                            assert!(
                                (foot - body.bottom()).abs() <= px(1.5),
                                "{what}: rose to {card:?} but its buttons end at {foot:?}, not on {body:?}"
                            );
                        }
                        // The castle is beside the card, at the body's bottom right; the page
                        // is solid under the whole card (`home::stage_beside`).
                        let art = test_host::bounds(cx, home::ART_FRAME);
                        let net = test_host::bounds(cx, BODY_NET);
                        assert!(
                            (art.right() - net.right()).abs() <= px(1.)
                                && art.right() > card.right(),
                            "{what}: {art:?} beside {card:?}"
                        );
                        if let Some(path) = cx.debug_bounds(steam::PATH) {
                            assert!(inside(path, card), "{what}: path {path:?}");
                        }
                        for id in items {
                            let b = test_host::bounds(cx, leak(widgets::selector(id)));
                            assert!(inside(b, body), "{what}: {id:?} {b:?} outside {body:?}");
                            assert!(b.top() >= card.bottom(), "{what}: {id:?} over the card");
                        }
                    }
                }
            }
        });
    }

    /// Every state of the sign-in, in both languages and at every size: everything lies whole
    /// inside the frame's body; the QR code is a square of whole device pixels with modules
    /// of at least 4 px and its quiet zone, sized in rem (so it grows with the screen), clear
    /// of the lines beside it; the address, the code (in the largest letters, on one line)
    /// and the countdown are each on one line; a state's panel holds its heading on one line;
    /// the buttons are those the state offers, a gap under what the state shows; every state
    /// starts at the top left corner of Home's tile and has the castle beside it, and the
    /// code and its lines stand on the solid page, clear of the picture.
    /// A sign-in message and its buttons are shorter than Home's column: in a 640×360 window the body scrolled on
    /// past them and said „Więcej poniżej” over nothing. With the buttons in
    /// view nothing is left below, so nothing says so; and the card stands whole above them.
    #[test]
    fn a_small_windows_sign_in_message_has_nothing_more_below() {
        test_host::run(|cx| {
            for lang in [Lang::Pl, Lang::En] {
                for (name, msgs) in login::showcase() {
                    let state = home_in(&msgs, lang);
                    if state.screen() != Screen::Login
                        || login::panel_text(lang, &state.login).is_none()
                    {
                        continue;
                    }
                    let (_, cx, _) = show(cx, state, size(px(640.), px(360.)), 1.0);
                    for _ in 0..4 {
                        cx.run_until_parked();
                        draw(cx);
                    }
                    let body = test_host::bounds(cx, chrome::BODY);
                    let back = test_host::bounds(cx, leak(widgets::selector(ids::BACK)));
                    assert!(inside(back, body), "{name} {lang:?}: {back:?}");
                    assert!(cx.debug_bounds(BODY_MORE).is_none(), "{name} {lang:?}");
                    // The whole card with its buttons: the longest message's top edge was under the header.
                    let card = test_host::bounds(cx, login::PANEL);
                    assert!(
                        inside(card, body),
                        "{name} {lang:?}: the card {card:?} in {body:?}"
                    );
                }
            }
        });
    }

    #[test]
    fn the_sign_in_screen_fits_every_size() {
        use crate::ui::qr;
        test_host::run(|cx| {
            for (w, h, scale) in LOGIN_SIZES {
                let viewport = size(px(w), px(h));
                let rem = theme::rem_for_window(viewport, scale);
                for lang in [Lang::Pl, Lang::En] {
                    // Where Home's tile and its buttons stand: the anchor of every state.
                    let (tile, gap) = {
                        let (_, cx, _) =
                            show(cx, state_on(Screen::Home, lang, false), viewport, scale);
                        let tile = test_host::bounds(cx, leak(widgets::selector(ids::JAVA)));
                        let settings = test_host::bounds(cx, leak(widgets::selector(ids::ACCOUNT)));
                        (tile, settings.top() - tile.bottom())
                    };
                    for (name, msgs) in login::showcase() {
                        let what = format!("{name} {lang:?} {w}×{h}@{scale}");
                        let mut state = home_in(&msgs, lang);
                        if state.screen() != Screen::Login {
                            // The finished sign-in is Home with a toast: drawn below.
                            continue;
                        }
                        // The clock's first tick: the countdown has its time.
                        state.update(Msg::Tick(Instant::now()));
                        let has_code = matches!(state.login, crate::state::LoginView::Code { .. });
                        let has_panel = login::panel_text(lang, &state.login).is_some();
                        let has_step = state.login_step().is_some();
                        let (_, cx, _) = show(cx, state, viewport, scale);
                        let body = test_host::bounds(cx, chrome::BODY);
                        // The screen is the message: nothing is drawn over it.
                        assert!(cx.debug_bounds(MODAL).is_none(), "{what}");

                        // The buttons: the way back always, the step when there is one,
                        // side by side.
                        let back = test_host::bounds(cx, leak(widgets::selector(ids::BACK)));
                        assert!(inside(back, body), "{what}: {back:?}");
                        let step = cx.debug_bounds(leak(widgets::selector(ids::LOGIN_STEP)));
                        assert_eq!(step.is_some(), has_step, "{what}");
                        if let Some(step) = step {
                            assert!(inside(step, body), "{what}: {step:?}");
                            assert_eq!(step.top(), back.top(), "{what}");
                            // „Wstecz” first in the row (review item 18).
                            assert!(back.right() < step.left(), "{what}");
                        }

                        assert_eq!(cx.debug_bounds(qr::QR).is_some(), has_code, "{what}");
                        assert_eq!(cx.debug_bounds(login::PANEL).is_some(), has_panel, "{what}");
                        if has_panel {
                            let panel = test_host::bounds(cx, login::PANEL);
                            assert!(inside(panel, body), "{what}: {panel:?}");
                            assert!(panel.bottom() < back.top(), "{what}");
                            let title = test_host::bounds(cx, login::PANEL_TITLE);
                            let one_line = theme::HEADING.size * theme::HEADING.line * rem;
                            assert!(
                                (title.size.height.as_f32() - one_line).abs() < 1.0,
                                "{what}: the heading wraps"
                            );
                        }
                        // The header says what the state is: an invitation only while a
                        // sign-in is on offer.
                        assert!(cx.debug_bounds(chrome::TITLE).is_some(), "{what}");
                        // What the state shows starts at the top left corner of Home's
                        // tile, and the buttons follow a gap under it, from Home's left
                        // edge („Wstecz” first, review item 18).
                        let stage = test_host::bounds(cx, home::STAGE);
                        assert!(inside(stage, body), "{what}: {stage:?}");
                        let shown = test_host::bounds(cx, home::CARD_SLOT);
                        assert!(
                            (shown.left() - tile.left()).abs() <= px(1.0)
                                && (shown.top() - tile.top()).abs() <= px(1.0),
                            "{what}: {shown:?} does not start where the tile does ({tile:?})"
                        );
                        // „Otwórz w przeglądarce” follows it on a desktop.
                        if let Some(open) =
                            test_host::try_bounds(cx, leak(widgets::selector(ids::LOGIN_OPEN)))
                        {
                            assert_eq!(open.top(), back.top(), "{what}");
                            assert!(back.right() < open.left(), "{what}");
                        }
                        let first = back;
                        assert!(
                            (first.left() - tile.left()).abs() <= px(1.0)
                                && (first.top() - shown.bottom() - gap).abs() <= px(1.0),
                            "{what}: buttons at {first:?}, under {shown:?}, gap {gap:?}"
                        );
                        // The castle is beside every state.
                        let art = test_host::bounds(cx, home::ART);
                        assert!(art.size.width > px(10.0 * rem), "{what}: {art:?}");
                        if !has_code {
                            continue;
                        }

                        // The QR code: a square of `login::QR_REM` at most, as many whole
                        // device pixels a module as fit it.
                        let code = test_host::bounds(cx, qr::QR);
                        let module = login::qr_module(viewport, scale, 29);
                        assert!(module >= px(qr::MIN_MODULE), "{what}: {module:?}");
                        let most = login::QR_REM * rem;
                        let whole = qr::side(29, module).as_f32();
                        let fits = (most * scale / qr::modules(29) as f32).floor();
                        let least = (qr::MIN_MODULE * scale).ceil();
                        assert!(
                            (module.as_f32() * scale - fits.max(least)).abs() < 1e-3,
                            "{what}: a module of {module:?}, {fits} or {least} device px"
                        );
                        // It grows with the screen: at least three quarters of its room
                        // (more than the room only where the smallest module asks for it:
                        // the Deck's small rem).
                        assert!(whole >= 0.75 * most, "{what}: {whole} of {most}");
                        assert!(whole <= most + 0.01 || fits < least, "{what}: {whole}");
                        let device = module.as_f32() * scale;
                        assert!((device - device.round()).abs() < 1e-3, "{what}: {device}");
                        let side = qr::side(29, module);
                        let eps = px(1.0);
                        assert!(
                            (code.size.width - side).abs() < eps
                                && (code.size.height - side).abs() < eps,
                            "{what}: {code:?}, not a square of {side:?}"
                        );
                        assert!(inside(code, body), "{what}: {code:?}");
                        // Its quiet zone is its own: four modules of white inside the square.
                        assert_eq!(qr::modules(29), 29 + 2 * qr::QUIET);

                        // The lines beside it.
                        let steps = test_host::bounds(cx, login::STEPS);
                        assert!(inside(steps, body), "{what}: {steps:?}");
                        assert!(
                            code.right() < steps.left(),
                            "{what}: the lines run into the code"
                        );
                        assert!(steps.bottom().max(code.bottom()) < back.top(), "{what}");
                        // The code and its lines start at the tile's top, and stand on the
                        // solid page: the picture fades in to the right of their column.
                        assert!(
                            (code.top() - tile.top()).abs() <= px(1.0),
                            "{what}: {code:?}"
                        );
                        assert!((steps.top() - tile.top()).abs() <= px(1.0), "{what}");
                        let solid = body.left() + px(login::CODE_REM * rem);
                        assert!(
                            steps.right() <= solid + px(1.0),
                            "{what}: the lines ({steps:?}) run under the picture ({solid:?})"
                        );
                        let line = |style: theme::TextStyle| style.size * style.line * rem;
                        // The line above the address: two lines at most.
                        let scan = test_host::bounds(cx, login::SCAN);
                        assert!(inside(scan, steps), "{what}: {scan:?}");
                        assert!(
                            scan.size.height.as_f32() <= 2.0 * line(theme::BODY) + 1.0,
                            "{what}: the first line takes {:?}",
                            scan.size.height
                        );
                        let address = test_host::bounds(cx, login::ADDRESS);
                        assert!(inside(address, steps), "{what}: {address:?}");
                        assert!(
                            (address.size.height.as_f32() - line(theme::HEADING)).abs() < 1.0,
                            "{what}: the address wraps"
                        );
                        let user_code = test_host::bounds(cx, login::CODE);
                        assert!(inside(user_code, steps), "{what}: {user_code:?}");
                        // On one line of the largest letters (`login::CODE_STYLE`, 3 rem or
                        // more): the panel is one such line and its padding and outline.
                        let padded = line(login::CODE_STYLE) + 2.0 * (0.75 + 0.125) * rem;
                        assert!(
                            (user_code.size.height.as_f32() - padded).abs() < 1.5,
                            "{what}: the code is {:?} tall, one line is {padded}",
                            user_code.size.height
                        );
                        let countdown = test_host::bounds(cx, login::COUNTDOWN);
                        assert!(inside(countdown, steps), "{what}: {countdown:?}");
                        assert!(
                            (countdown.size.height.as_f32() - line(theme::BODY)).abs() < 1.0,
                            "{what}: the countdown wraps"
                        );
                        assert!(user_code.bottom() < countdown.top(), "{what}");
                        assert!(address.bottom() < user_code.top(), "{what}");
                    }

                    // A finished sign-in: Home, with its toast above the bar.
                    let done = login::showcase()
                        .into_iter()
                        .find(|(name, _)| *name == "login-done")
                        .map(|(_, msgs)| home_in(&msgs, lang))
                        .unwrap();
                    let what = format!("login-done {lang:?} {w}×{h}@{scale}");
                    let (_, cx, _) = show(cx, done, viewport, scale);
                    let toast = test_host::bounds(cx, TOAST);
                    let footer = test_host::bounds(cx, chrome::FOOTER);
                    assert!(toast.bottom() <= footer.top(), "{what}: toast over the bar");
                    assert!(
                        cx.debug_bounds(leak(widgets::selector(ids::JAVA)))
                            .is_some()
                    );
                }
            }
        });
    }

    /// The countdown's first frame: whatever the clock last said (a toast ten minutes ago, or
    /// nothing at all), a code that comes in is counted from the moment it comes, so the
    /// line is never empty and never longer than the code's life. A clock that a demo holds
    /// still stays where it is.
    #[test]
    fn the_countdown_is_right_in_its_first_frame() {
        use crate::backend::demo::{FROZEN_CODE_LEFT, Scenario, frozen_clock};
        test_host::run(|cx| {
            let life = Duration::from_secs(900);
            let code = |expires_at: Instant| {
                Msg::Backend(BackendEvent::DeviceCode {
                    uri: "https://www.microsoft.com/link".into(),
                    user_code: "ABCD-EFGH".into(),
                    qr: pgl_core::qr_matrix("https://www.microsoft.com/link").unwrap(),
                    expires_at,
                })
            };
            let asked = |stale: Option<Duration>| {
                let mut state = home_in(&login::showcase()[0].1, Lang::Pl);
                assert_eq!(state.login, crate::state::LoginView::Starting);
                if let Some(ago) = stale {
                    // (On a machine that has been up for less than that, as long ago as
                    // its clock goes.)
                    let now = Instant::now();
                    let then = now.checked_sub(ago).or(now.checked_sub(ago / 100));
                    state.update(Msg::Tick(then.unwrap_or(now)));
                }
                state
            };
            for stale in [None, Some(Duration::from_secs(600))] {
                let state = asked(stale);
                let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
                shell.update_in(cx, |shell, window, cx| {
                    shell.dispatch(code(Instant::now() + life), window, cx);
                });
                // No tick of the clock has come yet: this is the first frame.
                draw(cx);
                let left = shell
                    .read_with(cx, |s, _| login::time_left(&s.state))
                    .unwrap_or_else(|| panic!("{stale:?}: no time, the line is empty"));
                assert!(
                    left <= life && left > life - Duration::from_secs(5),
                    "{stale:?}: {left:?}"
                );
                let text = shell.read_with(cx, |s, _| login::countdown(&s.state));
                assert!(
                    matches!(text.as_deref(), Some(t) if t.ends_with("15:00") || t.ends_with("14:59")),
                    "{stale:?}: {text:?}"
                );
                let line = test_host::bounds(cx, login::COUNTDOWN);
                assert!(line.size.width > px(100.), "{stale:?}: {line:?}");
            }

            // A state that already shows a code when the shell opens (no event passes through
            // the shell): the clock's start is its first tick.
            let mut state = asked(None);
            state.update(code(Instant::now() + life));
            assert_eq!(login::time_left(&state), None);
            let (shell, _, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            let left = shell.read_with(cx, |s, _| login::time_left(&s.state));
            assert!(matches!(left, Some(left) if left <= life), "{left:?}");

            // Held still by a scenario demo: the code's time is the scenario's, to the second,
            // however late the code comes.
            let mut state = asked(None);
            state.begin_scenario(&Scenario::LoginCode, frozen_clock());
            let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            shell.update_in(cx, |shell, window, cx| {
                shell.dispatch(code(frozen_clock() + FROZEN_CODE_LEFT), window, cx);
                shell.dispatch(Msg::Tick(Instant::now() + life), window, cx);
            });
            assert_eq!(
                shell.read_with(cx, |s, _| login::time_left(&s.state)),
                Some(FROZEN_CODE_LEFT)
            );
            assert_eq!(
                shell
                    .read_with(cx, |s, _| login::countdown(&s.state))
                    .as_deref(),
                Some("Kod jest ważny jeszcze\u{a0}14:59")
            );
        });
    }

    /// A mouse swept across the items (through the gaps between them) does not flicker the hint bar: A stays for a
    /// moment after the pointer leaves the item it focused, and goes once the pointer has stayed off it.
    #[test]
    fn a_swept_mouse_does_not_flicker_the_hint_bar() {
        test_host::run(|cx| {
            let state = state_on(Screen::Settings, Lang::Pl, false);
            let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            let id = at(&shell, cx).1;
            let over = test_host::bounds(cx, leak(widgets::selector(id))).center();
            cx.simulate_mouse_move(gpui::point(px(640.), px(790.)), None, Modifiers::none());
            cx.simulate_mouse_move(over, None, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(at(&shell, cx).1, id);
            let accept = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
                shell.read_with(cx, |s, _| {
                    s.hints(Screen::Settings)
                        .iter()
                        .any(|(i, _)| *i == NavInput::Accept)
                })
            };
            assert!(accept(&shell, cx), "A over the item");
            // Off the item, into the empty space beside the rows.
            cx.simulate_mouse_move(gpui::point(px(4.), px(400.)), None, Modifiers::none());
            draw(cx);
            assert!(
                accept(&shell, cx),
                "A right after leaving: a sweep goes on to the next item"
            );
            shell.update(cx, |s, _| {
                s.pointer_left_at = Some(Instant::now() - HINT_SETTLE - Duration::from_millis(1));
            });
            assert!(
                !accept(&shell, cx),
                "no A once the pointer stayed off the item (review item 16)"
            );
        });
    }

    /// The sign-in screen's buttons work with the mouse as with the pad: the step asks for a
    /// new code, and the hint bar promises "A" and "B" on both.
    #[test]
    fn the_sign_in_step_works_with_mouse_and_pad() {
        test_host::run(|cx| {
            let (_, msgs) = login::showcase()
                .into_iter()
                .find(|(name, _)| *name == "login-failed")
                .unwrap();
            let state = home_in(&msgs, Lang::Pl);
            let (shell, cx, rig) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            assert_eq!(at(&shell, cx), (Screen::Login, ids::LOGIN_STEP));
            let hints = shell.read_with(cx, |s, _| s.hints(Screen::Login));
            assert_eq!(
                hints,
                [(NavInput::Accept, Str::Select), (NavInput::Back, Str::Back)]
            );
            // Hovering the way back focuses it; the pad's left goes back to the step.
            let back = test_host::bounds(cx, leak(widgets::selector(ids::BACK))).center();
            // A real move: the pointer enters, then moves onto the button (a first event alone may be GPUI's report of
            // a resting pointer, audit item 4).
            cx.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Modifiers::none());
            cx.simulate_mouse_move(back, None, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(at(&shell, cx).1, ids::BACK);
            cx.simulate_keystrokes("right");
            assert_eq!(at(&shell, cx).1, ids::LOGIN_STEP);
            draw(cx);
            let step = test_host::bounds(cx, leak(widgets::selector(ids::LOGIN_STEP))).center();
            cx.simulate_click(step, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(rig.fake.sent.borrow().last(), Some(&Cmd::StartLogin));
            // Asked again: the focus rests on the waiting card, not on the way back.
            assert_eq!(at(&shell, cx), (Screen::Login, ids::LOGIN_REST));
            // B leaves the sign-in from any state.
            cx.simulate_keystrokes("escape");
            assert_eq!(at(&shell, cx).0, Screen::Home);
            assert_eq!(rig.fake.sent.borrow().last(), Some(&Cmd::CancelLogin));
        });
    }

    /// A dialog open before the mouse ever moved (the Steam offer at start): moving over it wakes the pointer and
    /// hovering its buttons focuses each, though the scrim hides the root's own move listener.
    #[test]
    fn a_dialog_shown_at_start_follows_the_mouse() {
        test_host::run(|cx| {
            let mut state = state_on(Screen::Home, Lang::Pl, false);
            state.open_modal(Modal::OfferSteam);
            let (shell, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            assert_eq!(at(&shell, cx).1, ids::MODAL_YES);
            assert!(!shell.read_with(cx, |s, _| s.state.pointer_live));
            let centre = |cx: &mut VisualTestContext, id: FocusId| {
                test_host::bounds(cx, leak(widgets::selector(id))).center()
            };
            cx.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Modifiers::none());
            for id in [ids::MODAL_NO, ids::MODAL_ALT, ids::MODAL_YES] {
                let p = centre(cx, id);
                cx.simulate_mouse_move(p, None, Modifiers::none());
                cx.run_until_parked();
                assert_eq!(at(&shell, cx).1, id, "hovering {id:?}");
                draw(cx);
            }
        });
    }

    /// The window sizes the first start's setup is drawn at: those of the rig's UI shots (the smallest desktop
    /// window, 800x600, 720p, the Deck, 1080p, 1440p and a 4K TV) at scale 1, and the Deck and a 1080p TV at scale 2.
    const FIRST_START_SIZES: [(f32, f32, f32); 9] = [
        (614.4, 384.0, 1.0),
        (800.0, 600.0, 1.0),
        (1280.0, 720.0, 1.0),
        (1280.0, 800.0, 1.0),
        (1920.0, 1080.0, 1.0),
        (2560.0, 1440.0, 1.0),
        (3840.0, 2160.0, 1.0),
        (614.4, 384.0, 2.0),
        (960.0, 540.0, 2.0),
    ];

    /// Every state of the first start's setup (each step, the sign-in's code, wait, failure and end, gaming mode's
    /// two steps), in both languages and at every size: the header says the step whole (its title, where it stands,
    /// never over it), the card and the answers stand whole across the body, nothing on top of anything, and each
    /// answer, focused, is in view (a short window scrolls to it). Real fonts.
    #[test]
    fn the_first_start_fits_every_window_in_both_languages() {
        use crate::ui::screens::first_start;
        test_host::run(|cx| {
            let mut wrong = Vec::new();
            for (w, h, scale) in FIRST_START_SIZES {
                for lang in [Lang::Pl, Lang::En] {
                    for name in first_start::NAMES {
                        let what = format!("{name} {lang:?} {w}x{h}@{scale}");
                        let settings = AppSettings {
                            lang,
                            ..AppSettings::default()
                        };
                        let state = first_start::showcase(name, &settings).unwrap();
                        let answers = state.setup_buttons();
                        // The VR step's switch stands above its answers: drawn whole, on nothing, reached by Up.
                        let switch = (state.setup())
                            .is_some_and(|s| s.at == crate::settings::SetupStep::Vr)
                            .then_some(crate::library::ids::VR_SUPPORT);
                        let buttons: Vec<FocusId> =
                            switch.into_iter().chain(answers.clone()).collect();
                        let landing = state.focus.current();
                        let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                        for _ in 0..6 {
                            draw(cx);
                        }
                        let body = test_host::bounds(cx, chrome::BODY);
                        let header = test_host::bounds(cx, chrome::HEADER);
                        assert!(cx.debug_bounds(chrome::FOOTER).is_some(), "{what}");
                        let steps = test_host::bounds(cx, chrome::STEPS);
                        if !inside(steps, header) {
                            wrong.push(format!("{what}: the step {steps:?} out of {header:?}"));
                        }
                        if let Some(title) = test_host::try_bounds(cx, chrome::STEPS_TITLE)
                            && title.right() > steps.left() + px(1.0)
                        {
                            wrong.push(format!("{what}: the title {title:?} over the step"));
                        }
                        // What the step shows: its card, the sign-in's panel, or the QR code and the code beside it.
                        let parts: Vec<Bounds<Pixels>> = [
                            FIRST_START_CARD,
                            login::PANEL,
                            login::STEPS,
                            crate::ui::qr::QR,
                        ]
                        .into_iter()
                        .filter_map(|sel| test_host::try_bounds(cx, sel))
                        .collect();
                        if parts.is_empty() {
                            wrong.push(format!("{what}: nothing drawn"));
                        }
                        for part in &parts {
                            if part.left() < body.left() - px(1.0)
                                || part.right() > body.right() + px(1.0)
                            {
                                wrong.push(format!("{what}: {part:?} across {body:?}"));
                            }
                        }
                        for sel in [widgets::CARD_TITLE, widgets::CARD_TEXT] {
                            if let (Some(t), Some(card)) = (
                                test_host::try_bounds(cx, sel),
                                test_host::try_bounds(cx, FIRST_START_CARD)
                                    .or_else(|| test_host::try_bounds(cx, login::PANEL)),
                            ) && !inside(t, card)
                            {
                                wrong.push(format!("{what}: {sel} {t:?} out of its card"));
                            }
                        }
                        let drawn: Vec<(FocusId, Bounds<Pixels>)> = (buttons.iter())
                            .map(|id| {
                                let b = test_host::bounds(cx, leak(widgets::selector(*id)));
                                (*id, b)
                            })
                            .collect();
                        let overlap = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
                            a.left() < b.right() - px(1.0)
                                && b.left() < a.right() - px(1.0)
                                && a.top() < b.bottom() - px(1.0)
                                && b.top() < a.bottom() - px(1.0)
                        };
                        for (i, (id, b)) in drawn.iter().enumerate() {
                            if b.left() < body.left() - px(1.0)
                                || b.right() > body.right() + px(1.0)
                            {
                                wrong.push(format!("{what}: {id:?} {b:?} across {body:?}"));
                            }
                            for part in &parts {
                                if overlap(*b, *part) {
                                    wrong.push(format!("{what}: {id:?} over {part:?}"));
                                }
                            }
                            for (other, ob) in &drawn[i + 1..] {
                                if overlap(*b, *ob) {
                                    wrong.push(format!("{what}: {id:?} over {other:?}"));
                                }
                            }
                        }
                        // The landing answer is in view as the step opens, and so is each answer the keys reach.
                        let in_view = |cx: &mut VisualTestContext| {
                            let id = shell.read_with(cx, |s, _| s.state.focus.current());
                            let b = test_host::bounds(cx, leak(widgets::selector(id)));
                            (id, b, inside(b, body))
                        };
                        let (id, b, seen) = in_view(cx);
                        if id != landing || !seen {
                            wrong.push(format!("{what}: lands on {id:?} at {b:?} (body {body:?})"));
                        }
                        for _ in 0..answers.len() {
                            cx.simulate_keystrokes("left");
                        }
                        for _ in 0..answers.len() {
                            for _ in 0..6 {
                                draw(cx);
                            }
                            let (id, b, seen) = in_view(cx);
                            if !seen {
                                wrong.push(format!("{what}: {id:?} {b:?} not in view ({body:?})"));
                            }
                            cx.simulate_keystrokes("right");
                        }
                        if let Some(switch) = switch {
                            cx.simulate_keystrokes("up");
                            for _ in 0..6 {
                                draw(cx);
                            }
                            let (id, b, seen) = in_view(cx);
                            if id != switch || !seen {
                                wrong.push(format!(
                                    "{what}: Up on {id:?} {b:?}, not the switch in view"
                                ));
                            }
                        }
                    }
                }
            }
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        });
    }

    /// The setup answers every input on each step: the mouse (a hover focuses, a click answers, the back button goes
    /// back), the keys (arrows, Tab, Enter, Esc, Backspace) and the pad, and the hint bar promises what B does on each
    /// step (nothing on the first). The sign-in runs on the account step itself.
    #[test]
    fn the_first_start_follows_the_mouse_the_keys_and_the_pad() {
        use crate::settings::SetupStep;
        use crate::ui::screens::first_start;
        test_host::run(|cx| {
            let settings = AppSettings::default();
            let state = first_start::fresh(&settings, false, false);
            let (shell, cx, rig) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            let step = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
                shell.read_with(cx, |s, _| s.state.setup().map(|x| x.at))
            };
            let centre = |cx: &mut VisualTestContext, id: FocusId| {
                test_host::bounds(cx, leak(widgets::selector(id))).center()
            };
            let hover = |cx: &mut VisualTestContext, id: FocusId| {
                let p = centre(cx, id);
                cx.simulate_mouse_move(p, None, Modifiers::none());
                cx.run_until_parked();
                draw(cx);
            };
            let click = |cx: &mut VisualTestContext, id: FocusId| {
                let p = centre(cx, id);
                cx.simulate_click(p, Modifiers::none());
                cx.run_until_parked();
                draw(cx);
            };
            let backs = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
                shell.read_with(cx, |s, _| {
                    s.hints(Screen::FirstStart)
                        .iter()
                        .any(|(input, _)| *input == NavInput::Back)
                })
            };
            // The language: the guess focused; no B in the bar, and B, Esc, Backspace do nothing.
            assert_eq!(at(&shell, cx), (Screen::FirstStart, ids::LANG_PL));
            assert!(!backs(&shell, cx));
            for key in ["escape", "backspace"] {
                cx.simulate_keystrokes(key);
                assert_eq!(step(&shell, cx), Some(SetupStep::Language), "{key}");
            }
            // A real move wakes the pointer; hovering each language focuses it.
            cx.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Modifiers::none());
            for id in [ids::LANG_EN, ids::LANG_PL] {
                hover(cx, id);
                assert_eq!(at(&shell, cx).1, id, "hovering {id:?}");
            }
            // A click on English: the launcher speaks it at once, on Steam's step, „Dodaj” focused, B in the bar.
            click(cx, ids::LANG_EN);
            assert_eq!(shell.read_with(cx, |s, _| s.state.lang), Lang::En);
            assert_eq!(step(&shell, cx), Some(SetupStep::Steam));
            assert_eq!(at(&shell, cx).1, ids::SETUP_STEAM_ADD);
            assert!(backs(&shell, cx));
            // Tab and the arrows walk the answers; Backspace goes back, Enter answers again.
            cx.simulate_keystrokes("tab");
            assert_eq!(at(&shell, cx).1, ids::SETUP_STEAM_LATER);
            cx.simulate_keystrokes("right");
            assert_eq!(at(&shell, cx).1, ids::SETUP_STEAM_NEVER);
            cx.simulate_keystrokes("backspace");
            assert_eq!(step(&shell, cx), Some(SetupStep::Language));
            assert_eq!(at(&shell, cx).1, ids::LANG_EN);
            cx.simulate_keystrokes("enter");
            assert_eq!(step(&shell, cx), Some(SetupStep::Steam));
            // The mouse's back button goes back as B does.
            draw(cx);
            let p = centre(cx, ids::SETUP_STEAM_LATER);
            cx.simulate_mouse_down(
                p,
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                Modifiers::none(),
            );
            cx.run_until_parked();
            assert_eq!(step(&shell, cx), Some(SetupStep::Language));
            // The pad: A on the focused language, then B back, A again; Right and A on „Później”.
            let pad = |shell: &Entity<Shell>, cx: &mut VisualTestContext, input: NavInput| {
                shell.update_in(cx, |shell, window, cx| {
                    shell.dispatch(Msg::Pad(PadEvent::Nav(input)), window, cx);
                });
                cx.run_until_parked();
                draw(cx);
            };
            pad(&shell, cx, NavInput::Accept);
            assert_eq!(step(&shell, cx), Some(SetupStep::Steam));
            pad(&shell, cx, NavInput::Back);
            assert_eq!(step(&shell, cx), Some(SetupStep::Language));
            pad(&shell, cx, NavInput::Accept);
            pad(&shell, cx, NavInput::Move(Dir::Right));
            assert_eq!(at(&shell, cx).1, ids::SETUP_STEAM_LATER);
            pad(&shell, cx, NavInput::Accept);
            assert_eq!(step(&shell, cx), Some(SetupStep::Account));
            assert_eq!(at(&shell, cx).1, ids::SETUP_SIGN_IN);
            // The account: „Zaloguj się” clicked signs in here; the code comes with the browser's button focused.
            cx.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Modifiers::none());
            click(cx, ids::SETUP_SIGN_IN);
            assert_eq!(rig.fake.sent.borrow().last(), Some(&Cmd::StartLogin));
            assert_eq!(at(&shell, cx).0, Screen::FirstStart);
            shell.update_in(cx, |shell, window, cx| {
                let code = BackendEvent::DeviceCode {
                    uri: "https://www.microsoft.com/link".into(),
                    user_code: "ABCD-EFGH".into(),
                    qr: pgl_core::qr_matrix("https://www.microsoft.com/link").unwrap(),
                    expires_at: Instant::now() + Duration::from_secs(900),
                };
                shell.dispatch(Msg::Backend(code), window, cx);
            });
            draw(cx);
            assert_eq!(at(&shell, cx), (Screen::FirstStart, ids::LOGIN_OPEN));
            assert!(cx.debug_bounds(crate::ui::qr::QR).is_some());
            // Esc calls the sign-in off (the step's start again); hovering „Pomiń” and a click on it: Home's Graj.
            cx.simulate_keystrokes("escape");
            assert_eq!(rig.fake.sent.borrow().last(), Some(&Cmd::CancelLogin));
            assert_eq!(at(&shell, cx), (Screen::FirstStart, ids::SETUP_SIGN_IN));
            draw(cx);
            hover(cx, ids::SETUP_SKIP);
            assert_eq!(at(&shell, cx).1, ids::SETUP_SKIP);
            click(cx, ids::SETUP_SKIP);
            assert_eq!(at(&shell, cx).0, Screen::Home);
            let saved = rig.fake.sent.borrow().iter().rev().find_map(|c| match c {
                Cmd::SaveSettings(a) => Some(a.clone()),
                _ => None,
            });
            assert_eq!(saved.map(|a| a.first_start), Some(None));
            assert!(shell.read_with(cx, |s, _| s.state.modal().is_none()));
        });
    }

    #[test]
    fn the_mouse_focuses_activates_and_respects_unavailable_rows() {
        test_host::run(|cx| {
            let viewport = size(px(1280.), px(720.));
            let state = state_on(Screen::Settings, Lang::Pl, true);
            let (shell, cx, _) = show(cx, state, viewport, 1.0);
            let centre = |cx: &mut VisualTestContext, id: FocusId| {
                test_host::bounds(cx, leak(widgets::selector(id))).center()
            };

            // Hovering focuses (after a real move: a first event alone may be GPUI's report of a resting pointer).
            let about = centre(cx, ids::OPEN_UPDATES);
            cx.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Modifiers::none());
            cx.simulate_mouse_move(about, None, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(at(&shell, cx), (Screen::Settings, ids::OPEN_UPDATES));

            // Steam cannot be changed from gaming mode: a click focuses it and does no more.
            draw(cx);
            let steam = centre(cx, ids::OPEN_STEAM);
            cx.simulate_click(steam, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(at(&shell, cx), (Screen::Settings, ids::OPEN_STEAM));

            // An available row opens its screen.
            draw(cx);
            let diagnostics = centre(cx, ids::OPEN_DIAGNOSTICS);
            cx.simulate_click(diagnostics, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(at(&shell, cx).0, Screen::Diagnostics);
        });
    }

    /// Every state Home can be in, by name: the list the example shoots from.
    fn home_states() -> Vec<(&'static str, Vec<Msg>)> {
        home::showcase()
    }

    /// The sizes Home is drawn at: the three of the shots, the smallest desktop window, the
    /// Deck's panel at scale 1 (16:10, a taller body) and a 4K TV.
    const HOME_SIZES: [(f32, f32, f32); 6] = [
        (614.4, 384.0, 2.0),
        (960.0, 540.0, 2.0),
        (1920.0, 1080.0, 1.0),
        (1120.0, 630.0, 1.0),
        (1280.0, 800.0, 1.0),
        (3840.0, 2160.0, 1.0),
    ];
    /// How far down the tile its third line starts, in rem: the border, the padding, the two
    /// lines beside the icon and the gap.
    const THIRD_LINE_REM: f32 = 0.25 + 1.5 + (2.0 * 1.2 + 1.25 * 1.4) + 1.0;

    fn home_in(state_msgs: &[Msg], lang: Lang) -> AppState {
        let mut state = state_on(Screen::Home, lang, false);
        for msg in state_msgs {
            state.update(msg.clone());
        }
        state
    }

    /// Whatever the Java tile says (nothing yet, sign in, install, update, play, starting, a
    /// Java update, each install phase with its bar, running, a failure over it), it, the
    /// lettering in the header and the buttons under it stay exactly where they are.
    #[test]
    fn the_java_tile_never_changes_size() {
        test_host::run(|cx| {
            for (w, h, scale) in SIZES {
                for lang in [Lang::Pl, Lang::En] {
                    let mut seen = Vec::new();
                    let mut fresh_state = fresh();
                    fresh_state.lang = lang;
                    let states = home_states()
                        .into_iter()
                        .map(|(name, msgs)| (name, home_in(&msgs, lang)))
                        .chain([("checking", fresh_state)]);
                    for (name, state) in states {
                        let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                        let parts = [ids::JAVA, ids::ACCOUNT, ids::SETTINGS, ids::QUIT]
                            .map(|id| test_host::bounds(cx, leak(widgets::selector(id))));
                        // (Where the badge leaves no room for the lettering beside the tabs –
                        // the Deck in the demo – there is none; where it is, it never moves.)
                        let logo = cx.debug_bounds(chrome::BRAND).map(|b| b.origin);
                        let who = test_host::bounds(cx, home::WHO);
                        seen.push((name, parts, logo, who.origin));
                    }
                    let first_logo = seen.iter().find_map(|s| s.2);
                    for (name, parts, logo, who) in &seen {
                        let what = format!("{name} {lang:?} {w}×{h}@{scale}");
                        assert_eq!((parts, who), (&seen[0].1, &seen[0].3), "{what}");
                        if logo.is_some() {
                            assert_eq!(*logo, first_logo, "{what}");
                        }
                    }
                }
            }
        });
    }

    /// A message on Home: under the column and as wide as the tile, on the solid page, at
    /// least a spacing step under the line that says who is signed in, whole inside the body.
    fn home_toast_is_in_its_place(
        cx: &mut VisualTestContext,
        toast: Bounds<Pixels>,
        rem: f32,
        what: &str,
    ) {
        let eps = px(1.0);
        let body = test_host::bounds(cx, chrome::BODY);
        let tile = test_host::bounds(cx, leak(widgets::selector(ids::JAVA)));
        let who = test_host::bounds(cx, home::WHO);
        assert!(inside(toast, body), "{what}: {toast:?} in {body:?}");
        assert!(
            (toast.left() - tile.left()).abs() < eps,
            "{what}: {toast:?}"
        );
        assert!(
            (toast.size.width - tile.size.width).abs() < eps,
            "{what}: {toast:?} is not as wide as the tile"
        );
        let solid = body.left() + px(home::SOLID_REM * rem);
        assert!(toast.right() <= solid + eps, "{what}: over the picture");
        let gap = (toast.top() - who.bottom()).as_f32() / rem;
        assert!(
            gap >= f32::from(home::BELOW_GAP) / 4.0 - 0.1,
            "{what}: {gap} rem under the signed-in line"
        );
    }

    /// Every message that can come up on Home, the longest ones too, fits the room under the
    /// column in both languages at the 16:9 sizes (the least room there is), and at the
    /// Deck's.
    #[test]
    fn every_message_on_home_fits_under_the_column() {
        use pgl_core::launch::LaunchWarning;
        test_host::run(|cx| {
            for (w, h, scale) in [
                (1920.0, 1080.0, 1.0),
                (1120.0, 630.0, 1.0),
                (960.0, 540.0, 2.0),
                (614.4, 384.0, 2.0),
            ] {
                let viewport = size(px(w), px(h));
                let rem = theme::rem_for_window(viewport, scale);
                for lang in [Lang::Pl, Lang::En] {
                    let mut texts = vec![
                        i18n::game_ended(lang, false),
                        i18n::game_ended(lang, true),
                        i18n::logged_in_as(lang, "Gracz_Demo_123456"),
                    ];
                    texts.extend(
                        [LaunchWarning::OptionLeftOut, LaunchWarning::WrapperMissing]
                            .map(|w| i18n::warning_text(lang, w).unwrap_or_default().to_string()),
                    );
                    texts.extend(
                        [
                            Str::CloseGameFirst,
                            Str::OtherJobRunning,
                            Str::JavaCurrent,
                            Str::JavaWasUpdated,
                            Str::RepairDone,
                            Str::VersionsRestored,
                        ]
                        .map(|s| t(lang, s).to_string()),
                    );
                    for text in texts {
                        let what = format!("{text:?} {lang:?} {w}×{h}@{scale}");
                        let mut state = signed_in();
                        state.lang = lang;
                        state.show_toast(text);
                        let (_, cx, _) = show(cx, state, viewport, scale);
                        let toast = test_host::bounds(cx, TOAST);
                        home_toast_is_in_its_place(cx, toast, rem, &what);
                    }
                    // The offer after a crash once its report is written: the file's name
                    // (as long as `diag::write_report` makes them) and "Raport zapisany", in the
                    // same place, whole inside the body.
                    let what = format!("saved report {lang:?} {w}×{h}@{scale}");
                    let mut state = signed_in();
                    state.lang = lang;
                    state.update(Msg::Backend(BackendEvent::GameStarted));
                    state.update(Msg::Backend(BackendEvent::GameExited {
                        code: Some(1),
                        log: "/x/game.log".into(),
                    }));
                    let file = "/home/deck/.local/share/playergency-launcher/logs/\
                                diagnostics-1764115199-2.txt";
                    state.report_written(Ok(std::path::Path::new(file)));
                    assert!(state.saved_report.is_some(), "{what}");
                    let (_, cx, _) = show(cx, state, viewport, scale);
                    let offer = test_host::bounds(cx, home::REPORT_OFFER);
                    let body = test_host::bounds(cx, chrome::BODY);
                    assert!(inside(offer, body), "{what}: {offer:?} in {body:?}");
                    let column = test_host::bounds(cx, home::COLUMN);
                    assert!(near_px(offer.size.width, column.size.width), "{what}");
                    let save = test_host::bounds(cx, leak(widgets::selector(ids::CRASH_REPORT)));
                    assert!(inside(save, offer), "{what}: {save:?}");
                    // Two lines at most: the panel's padding and outline and two body lines.
                    let two =
                        (2.0 * (1.0 + 0.125) + 2.0 * theme::BODY.size * theme::BODY.line) * rem;
                    assert!(offer.size.height.as_f32() <= two + 1.0, "{what}: {offer:?}");
                }
            }
        });
    }

    /// Home at every size, in both languages and in every state: the tile is at least 36 rem
    /// wide, the column lies whole on the solid part of the page, the castle is drawn pixel
    /// for pixel at the body's bottom right, and the tile's lines stay inside it.
    #[test]
    fn home_is_a_stage_at_every_size() {
        test_host::run(|cx| {
            for (w, h, scale) in HOME_SIZES {
                let viewport = size(px(w), px(h));
                let rem = theme::rem_for_window(viewport, scale);
                let window =
                    Bounds::from_corners(gpui::point(px(0.), px(0.)), gpui::point(px(w), px(h)));
                // Every state at the sizes of the shots; at the other sizes the ones that
                // differ in what is drawn (a hint, the bar, a toast): the layout is the same
                // grid, and a full pass at 4K only makes the suite slow.
                let everywhere = ["ready", "installing-assets", "after-game", "after-crash"];
                let all_states = SIZES.contains(&(w, h, scale));
                for lang in [Lang::Pl, Lang::En] {
                    for (name, msgs) in home_states() {
                        if !all_states && !everywhere.contains(&name) {
                            continue;
                        }
                        let what = format!("{name} {lang:?} {w}×{h}@{scale}");
                        let state = home_in(&msgs, lang);
                        let hero = state.hero();
                        let stopping = state.stopping;
                        let (has_modal, has_toast) =
                            (state.modal().is_some(), state.toast.is_some());
                        let offers_report = state.offers_report();
                        let (_, cx, _) = show(cx, state, viewport, scale);
                        let body = test_host::bounds(cx, chrome::BODY);
                        let tile = test_host::bounds(cx, leak(widgets::selector(ids::JAVA)));
                        assert!(
                            tile.size.width.as_f32() >= widgets::TILE_PROGRESS_MIN_REM * rem - 1.0,
                            "{what}: {tile:?}"
                        );
                        assert!(inside(tile, body), "{what}: {tile:?}");

                        // The page is solid under the whole column: the tile's edge never
                        // lies across the picture (its corner cut a torch in half), and
                        // texts that have no fill of their own sit on the page.
                        let solid = body.left() + px(home::SOLID_REM * rem);
                        assert!(
                            tile.right() <= solid + px(1.0),
                            "{what}: the tile reaches over the picture ({tile:?}, solid to {solid:?})"
                        );
                        let column = test_host::bounds(cx, home::COLUMN);
                        assert!(column.right() <= solid + px(1.0), "{what}: {column:?}");
                        let who = test_host::bounds(cx, home::WHO);
                        assert!(inside(who, body), "{what}: {who:?}");
                        assert!(who.right() <= solid, "{what}: runs onto the picture");

                        // The castle: a whole number of device pixels per pixel, in the corner.
                        let art = test_host::bounds(cx, home::ART);
                        let by = brand::castle_scale(rem * scale);
                        let (aw, ah) = brand::CASTLE_SIZE;
                        let eps = px(1.0);
                        assert!(by >= 2, "{what}: the castle is tiny ({by})");
                        assert!(
                            (art.size.width - px((aw * by) as f32 / scale)).abs() < eps
                                && (art.size.height - px((ah * by) as f32 / scale)).abs() < eps,
                            "{what}: {art:?} at ×{by}"
                        );
                        // At the body's right edge, or at the scrollbar's strip where the column is taller than
                        // the body (the net scrolls it).
                        let net = test_host::bounds(cx, BODY_NET);
                        assert!(
                            (art.right() - net.right()).abs() < eps,
                            "{what}: {art:?} in {net:?}"
                        );
                        assert!(
                            (art.bottom() - body.bottom()).abs() < eps,
                            "{what}: {art:?}"
                        );
                        // It fills most of the body's height (all of it on a 16:9 screen, give
                        // or take a strip of sky; a taller screen has more sky above it).
                        assert!(
                            art.size.height >= body.size.height * 0.8,
                            "{what}: {art:?} in {body:?}"
                        );
                        // What is on screen of it never leaves the body, and its top edge
                        // fades into the page from where that part starts: no seam, also
                        // where the picture is taller than the body.
                        let frame = test_host::bounds(cx, home::ART_FRAME);
                        let fade = test_host::bounds(cx, home::ART_FADE);
                        assert!(inside(frame, body), "{what}: {frame:?} in {body:?}");
                        assert!(
                            (frame.top() - art.top().max(body.top())).abs() < eps,
                            "{what}: {frame:?}"
                        );
                        assert!((fade.top() - frame.top()).abs() < eps, "{what}: {fade:?}");
                        assert!(fade.size.height > px(2.0 * rem), "{what}: {fade:?}");

                        // The tile's lines.
                        let java = widgets::selector(ids::JAVA);
                        let part = |cx: &mut VisualTestContext, part: &str| {
                            cx.debug_bounds(leak(format!("{java}-{part}")))
                        };
                        let cta = part(cx, "cta").unwrap();
                        assert!(inside(cta, tile), "{what}: {cta:?}");
                        let one_line = theme::TITLE.size * theme::TITLE.line * rem;
                        assert!(
                            (cta.size.height.as_f32() - one_line).abs() < 1.0,
                            "{what}: the action wraps"
                        );
                        let working = matches!(hero, crate::state::Hero::Installing(_));
                        let one_step = matches!(
                            hero,
                            crate::state::Hero::UpdatingJava(_)
                                | crate::state::Hero::Starting
                                | crate::state::Hero::Launching
                        ) || stopping;
                        // Every work, a Java update and a start too, has its line and a
                        // bar with a part per step; the current part is a fill once there
                        // are files to count, and a piece that travels before that. Never
                        // an empty track. A Java update and a start are one step: no step
                        // counter.
                        assert_eq!(part(cx, "step").is_some(), working, "{what}");
                        let working = working || one_step;
                        assert_eq!(part(cx, "label").is_some(), working, "{what}");
                        assert_eq!(
                            cx.debug_bounds(widgets::PROGRESS_TRACK).is_some(),
                            working,
                            "{what}: the bar"
                        );
                        let measured = match hero {
                            crate::state::Hero::Installing(p)
                            | crate::state::Hero::UpdatingJava(p) => {
                                i18n::progress_fraction(&p).is_some()
                            }
                            _ => false,
                        };
                        assert_eq!(
                            cx.debug_bounds(widgets::PROGRESS_CURRENT).is_some(),
                            working,
                            "{what}: the current step's part"
                        );
                        assert_eq!(
                            cx.debug_bounds(widgets::PROGRESS_FILL).is_some(),
                            measured,
                            "{what}: the fill"
                        );
                        // A part per step, the whole bar across the tile: the install's five
                        // steps, the one of a Java update or of a start.
                        if let Some(bar) = cx.debug_bounds(widgets::PROGRESS_BAR) {
                            assert!(inside(bar, tile), "{what}: {bar:?}");
                            let others = cx.debug_bounds(widgets::PROGRESS_OTHER).is_some();
                            assert_eq!(others, !one_step, "{what}: the other steps");
                        }
                        assert_eq!(
                            cx.debug_bounds(widgets::PROGRESS_WAIT).is_some(),
                            working && !measured,
                            "{what}: the waiting bar"
                        );
                        if let Some(track) = cx.debug_bounds(widgets::PROGRESS_TRACK) {
                            assert!(inside(track, tile), "{what}: {track:?}");
                        }
                        // The third line is in one place, with or without the bar.
                        if let Some(line) = part(cx, "hint").or(part(cx, "label")) {
                            let from_tile = (line.top() - tile.top()).as_f32() / rem;
                            assert!(
                                (from_tile - THIRD_LINE_REM).abs() < 0.2,
                                "{what}: the line is {from_tile} rem down the tile"
                            );
                        }
                        assert_eq!(cx.debug_bounds(MODAL).is_some(), has_modal, "{what}");
                        // A toast on Home hangs under the column: as wide as the tile in
                        // every language, on the solid page (never over the picture), a
                        // spacing step under the signed-in line, and whole inside the body.
                        assert_eq!(cx.debug_bounds(TOAST).is_some(), has_toast, "{what}");
                        if let Some(toast) = cx.debug_bounds(TOAST) {
                            assert!(inside(toast, window), "{what}: {toast:?}");
                            home_toast_is_in_its_place(cx, toast, rem, &what);
                        }
                        // After a game that ended with an error the offer of a report
                        // stands in that same place, its button whole inside it, its
                        // sentence on one line.
                        assert_eq!(
                            cx.debug_bounds(home::REPORT_OFFER).is_some(),
                            offers_report,
                            "{what}"
                        );
                        if let Some(offer) = cx.debug_bounds(home::REPORT_OFFER) {
                            assert!(!has_toast, "{what}: a toast and the offer");
                            home_toast_is_in_its_place(cx, offer, rem, &what);
                            let save = widgets::selector(ids::CRASH_REPORT);
                            let save = test_host::bounds(cx, leak(save));
                            assert!(inside(save, offer), "{what}: {save:?} in {offer:?}");
                            // Its sentence is one line: the panel is as tall as its button,
                            // its padding and its border (2.25 rem; a second line of text
                            // would be a quarter rem taller than the button).
                            let tall = (offer.size.height - save.size.height).as_f32() / rem;
                            assert!(
                                tall < 2.4,
                                "{what}: the offer's sentence wraps ({offer:?}, button {save:?})"
                            );
                        }
                    }
                }
            }
        });
    }

    /// While installing, the bar has a part per step, the current one as full as its files
    /// say, and the phase and the step are two parts on one line, neither cut.
    #[test]
    fn the_install_bar_follows_the_progress() {
        use pgl_core::{Phase, Progress};
        test_host::run(|cx| {
            let progress = Progress {
                phase: Phase::Libraries,
                done: 12,
                total: 40,
                bytes: 0,
            };
            let mut state = state_on(Screen::Home, Lang::Pl, false);
            state.update(Msg::Backend(BackendEvent::Progress(progress)));
            let (_, cx, _) = show(cx, state, size(px(1280.), px(720.)), 1.0);
            let track = test_host::bounds(cx, widgets::PROGRESS_TRACK);
            let fill = test_host::bounds(cx, widgets::PROGRESS_FILL);
            // The share of the files the line beside it counts: 12 of 40.
            let fraction = i18n::progress_fraction(&progress).unwrap();
            assert_eq!(fraction, 0.3);
            assert!(
                (fill.size.width.as_f32() - track.size.width.as_f32() * fraction).abs() < 1.0,
                "{fill:?} of {track:?}"
            );
            let java = widgets::selector(ids::JAVA);
            let label = test_host::bounds(cx, leak(format!("{java}-label")));
            let step = test_host::bounds(cx, leak(format!("{java}-step")));
            assert_eq!(label.top(), step.top());
            assert!(label.right() < step.left());
            // The bar shows the whole install: five parts, the second (libraries) the one
            // being filled, a fifth of the bar from its left edge.
            let bar = test_host::bounds(cx, widgets::PROGRESS_BAR);
            let current = test_host::bounds(cx, widgets::PROGRESS_CURRENT);
            let fifth = bar.size.width.as_f32() / 5.0;
            assert!(
                ((current.left() - bar.left()).as_f32() - fifth).abs() < 0.2 * fifth,
                "{current:?} in {bar:?}"
            );
            assert!(step.right() <= bar.right());
        });
    }

    /// The bottom bar promises "A" on the Java tile only while A starts something.
    #[test]
    fn a_busy_tile_promises_no_a() {
        test_host::run(|cx| {
            for (name, msgs) in home_states() {
                let state = home_in(&msgs, Lang::Pl);
                let modal = state.modal().is_some();
                // A is promised for what the focused item does: the tile only while it has
                // something to start.
                let focus = state.focus.current();
                let acts = state.accepts(focus);
                // While the game runs, A on the tile ends it (asked first).
                let stop = focus == ids::JAVA && state.can_stop() && !modal;
                if focus == ids::JAVA {
                    assert_eq!(acts, state.hero().acts() || state.can_stop(), "{name}");
                }
                // The states in which A on the tile starts something: every resting one,
                // also under a failure message and after a game. While it waits, installs
                // or runs, it starts nothing.
                let resting = [
                    "ready",
                    "ready-first",
                    "ready-long-ago",
                    "ready-account",
                    "ready-settings",
                    "ready-quit",
                    "signed-out",
                    "install",
                    "update",
                    "repair",
                    "failure",
                    "after-game",
                    "after-crash",
                    "after-crash-report",
                    "warning",
                ]
                .contains(&name)
                    // Home ready under the long dialogs (opened only by `showcase_finish`, not here).
                    || settings::LONG_DIALOGS.contains(&name);
                assert_eq!(state.hero().acts(), resting, "{name}");
                let (shell, cx, _) = show(cx, state, size(px(1280.), px(720.)), 1.0);
                let promised = shell.read_with(cx, |s, _| {
                    s.hints(s.state.screen())
                        .iter()
                        .any(|(input, _)| *input == NavInput::Accept)
                });
                assert_eq!(promised, acts || modal, "{name}");
                // The row is never empty: A where it starts something; where it does not
                // (the tile at work) the D-pad, which leads to the items that do; and
                // while the game has the pad, words that say so.
                let (hints, note) = shell.read_with(cx, |s, _| {
                    (s.hints(s.state.screen()), s.note(s.state.screen()))
                });
                let running = shell.read_with(cx, |s, _| s.state.game_running);
                assert!(!hints.is_empty() || note.is_some(), "{name}: an empty row");
                assert_eq!(
                    note,
                    (running && !stop).then_some(Str::GameHasControls),
                    "{name}"
                );
                assert_eq!(hints.is_empty(), running && !stop, "{name}");
                if stop {
                    assert_eq!(hints, [(NavInput::Accept, Str::StopGame)], "{name}");
                }
                if !running && !acts && !modal {
                    assert_eq!(
                        hints,
                        [(NavInput::Move(Dir::Down), Str::Navigate)],
                        "{name}"
                    );
                }
                draw(cx);
                // Under a message the page's own row is dimmed and empty: the message
                // draws the hints, lit, in its place.
                let row = test_host::bounds(cx, if modal { MODAL_HINTS } else { chrome::HINTS });
                // A glyph and a word at least ("A Graj").
                assert!(row.size.width > px(3.0 * 16.0), "{name}: {row:?}");
                assert_eq!(
                    cx.debug_bounds(chrome::NOTE).is_some(),
                    running && !stop,
                    "{name}"
                );
            }
        });
    }

    /// The bottom bar promises "A" only where A does something.
    #[test]
    fn hints_promise_only_what_happens() {
        test_host::run(|cx| {
            let viewport = size(px(1280.), px(720.));
            let has_accept = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
                shell.read_with(cx, |s, _| {
                    s.hints(s.state.screen())
                        .iter()
                        .any(|(input, _)| *input == NavInput::Accept)
                })
            };
            let state = state_on(Screen::Settings, Lang::Pl, true);
            let (shell, cx, _) = show(cx, state, viewport, 1.0);
            assert!(has_accept(&shell, cx));
            cx.simulate_keystrokes("down down down");
            assert_eq!(at(&shell, cx).1, ids::OPEN_STEAM);
            assert!(!has_accept(&shell, cx), "an unavailable row ignores A");
            cx.simulate_keystrokes("down enter enter");
            assert!(shell.read_with(cx, |s, _| s.state.grid));
            assert!(!has_accept(&shell, cx), "a grid tile ignores A");
            // The grid has its own way back on screen, and it is drawn.
            draw(cx);
            let back = test_host::bounds(cx, leak(widgets::selector(ids::BACK)));
            assert!(inside(back, test_host::bounds(cx, chrome::BODY)));
            cx.simulate_keystrokes("up");
            assert_eq!(at(&shell, cx).1, ids::BACK);
            assert!(has_accept(&shell, cx));
            cx.simulate_click(back.center(), Modifiers::none());
            cx.run_until_parked();
            assert!(!shell.read_with(cx, |s, _| s.state.grid));
            assert_eq!(at(&shell, cx), (Screen::Diagnostics, ids::DIAG_GRID));
        });
    }

    /// The grid keeps its focused tile in view while the focus walks down all 20 rows, and
    /// shows whole rows only: every row is whole inside the grid's window or not in it at
    /// all, at every step, and the line under the grid says how many rows are left out,
    /// below until the last page and above on it.
    #[test]
    fn the_grid_scrolls_with_the_focus() {
        test_host::run(|cx| {
            for (w, h, scale) in [
                (614.4, 384.0, 2.0),
                (1920.0, 1080.0, 1.0),
                (1280.0, 800.0, 1.0),
            ] {
                let what = format!("{w}×{h}@{scale}");
                let mut state = state_on(Screen::Diagnostics, Lang::Pl, false);
                state.update(Msg::Nav(NavInput::Accept));
                assert!(state.grid);
                let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                // The rows in the window, each whole; none cut by its edge.
                let whole_rows = |cx: &mut VisualTestContext, step: usize| -> Vec<usize> {
                    let grid = test_host::bounds(cx, diagnostics::GRID);
                    (0..GRID_ROWS)
                        .filter(|row| {
                            let id = ids::grid((row * GRID_COLS) as u32);
                            let tile = test_host::bounds(cx, leak(widgets::selector(id)));
                            let out = tile.bottom() <= grid.top() + px(0.5)
                                || tile.top() >= grid.bottom() - px(0.5);
                            assert!(
                                out || inside(tile, grid),
                                "{what}, step {step}: row {row} {tile:?} is cut by {grid:?}"
                            );
                            !out
                        })
                        .collect()
                };
                let more = |cx: &mut VisualTestContext| {
                    cx.debug_bounds(diagnostics::GRID_MORE).is_some()
                        || cx.debug_bounds(diagnostics::GRID_MORE_ABOVE).is_some()
                };
                draw(cx);
                let first_page = whole_rows(cx, 0);
                let shown = first_page.len();
                assert!((2..GRID_ROWS).contains(&shown), "{what}: {shown} rows");
                assert_eq!(first_page, (0..shown).collect::<Vec<_>>(), "{what}");
                assert!(more(cx), "{what}: nothing says that rows are left out");
                let body = test_host::bounds(cx, chrome::BODY);
                let cue = test_host::bounds(cx, diagnostics::GRID_MORE);
                let grid = test_host::bounds(cx, diagnostics::GRID);
                assert!(
                    inside(cue, body) && cue.top() >= grid.bottom(),
                    "{what}: {cue:?}"
                );
                for step in 1..GRID_ROWS {
                    cx.simulate_keystrokes("down");
                    draw(cx);
                    draw(cx);
                    let rows = whole_rows(cx, step);
                    assert_eq!(rows.len(), shown, "{what}, step {step}: {rows:?}");
                    assert!(
                        rows.contains(&step),
                        "{what}: the focused row {step} in {rows:?}"
                    );
                    assert!(more(cx), "{what}, step {step}");
                    // The line under the grid counts the rows left out below, the line over
                    // it the rows left out above; each is there only while it has any.
                    let (above, below) = (rows[0], GRID_ROWS - 1 - rows[shown - 1]);
                    assert_eq!(
                        cx.debug_bounds(diagnostics::GRID_MORE).is_some(),
                        below > 0,
                        "{what}, step {step}"
                    );
                    assert_eq!(
                        cx.debug_bounds(diagnostics::GRID_MORE_ABOVE).is_some(),
                        above > 0,
                        "{what}, step {step}"
                    );
                    if let Some(up) = cx.debug_bounds(diagnostics::GRID_MORE_ABOVE) {
                        let grid = test_host::bounds(cx, diagnostics::GRID);
                        assert!(
                            inside(up, body) && up.bottom() <= grid.top(),
                            "{what}: {up:?} over {grid:?}"
                        );
                    }
                    let said = shell.read_with(cx, |s, _| {
                        let rem = s.rem();
                        let scrolled = -s.scroll.offset().y.as_f32() / rem;
                        diagnostics::grid_rows_left(scrolled, shown, GRID_ROWS)
                    });
                    assert_eq!(said, (above, below), "{what}, step {step}");
                }
                let last_row = ids::grid(((GRID_ROWS - 1) * GRID_COLS) as u32);
                assert_eq!(at(&shell, cx).1, last_row);
                let tile = test_host::bounds(cx, leak(widgets::selector(last_row)));
                assert!(inside(tile, body), "{what}: {tile:?} outside {body:?}");
            }
        });
    }

    // ---- settings, Zaawansowane, account, About ----

    /// A short message is drawn on Zaawansowane whatever the screen shows: beside "Wstecz"
    /// in the list's foot, and, while the screen is one card with nothing to tune, over the
    /// bottom of the screen as on every other card screen. Never dropped.
    #[test]
    fn a_toast_is_drawn_on_zaawansowane_with_and_without_rows() {
        test_host::run(|cx| {
            let viewport = size(px(1920.), px(1080.));
            for name in [
                "advanced-no-settings",
                "advanced-unreadable",
                "advanced-heap",
            ] {
                let mut state = showcased(name, Lang::Pl);
                let rows = !state.advanced_rows().is_empty();
                state.show_toast(i18n::game_ended(Lang::Pl, true));
                let (_, cx, _) = show(cx, state, viewport, 1.0);
                let toast = cx
                    .debug_bounds(TOAST)
                    .unwrap_or_else(|| panic!("{name}: the toast is not drawn"));
                let body = test_host::bounds(cx, chrome::BODY);
                let footer = test_host::bounds(cx, chrome::FOOTER);
                assert!(toast.bottom() <= footer.top(), "{name}: {toast:?}");
                assert!(toast.size.width > px(240.), "{name}: {toast:?}");
                let foot = cx.debug_bounds(advanced::FOOT);
                assert_eq!(foot.is_some(), rows, "{name}");
                match foot {
                    // With rows: in the foot, beside "Wstecz".
                    Some(foot) => assert!(inside(toast, foot), "{name}: {toast:?} in {foot:?}"),
                    // The card alone: over the bottom of the screen, clear of the card and
                    // of its button.
                    None => {
                        let card = test_host::bounds(cx, advanced::MESSAGE);
                        let back = test_host::bounds(cx, leak(widgets::selector(ids::BACK)));
                        assert!(inside(toast, body), "{name}: {toast:?}");
                        assert!(
                            !toast.intersects(&card) && !toast.intersects(&back),
                            "{name}: {toast:?} over {card:?} or {back:?}"
                        );
                    }
                }
            }
        });
    }

    /// The sizes Profil and Skórka are held to: the Deck's 1280×800 (as a desktop window and as gaming mode
    /// reports it, 614.4×384 at 200 %), TVs, a tall narrow window and a short one at 200 %.
    const PROFILE_SIZES: [(f32, f32, f32); 8] = [
        (1280.0, 800.0, 1.0),
        (614.4, 384.0, 2.0),
        (1900.0, 1030.0, 1.0),
        (1896.0, 1026.0, 1.0),
        (940.0, 1030.0, 1.0),
        (1920.0, 1080.0, 1.0),
        (3840.0, 2160.0, 1.0),
        (960.0, 540.0, 2.0),
    ];

    /// Profil never scrolls where it has two columns (the Deck: a code opened inside its card
    /// pushed the page under the fold, where a pad cannot reach): in every state the whole page – the account
    /// card, the name card, the linking card with its buttons – stands inside the body, a QR code opens in a
    /// dialog that stands whole inside the window with every piece of its address inside it, and the page behind
    /// it has not moved. In one column (a narrow window) the dialog still fits; the page there scrolls by its
    /// focus rows, its last row the last thing on it.
    #[test]
    fn profil_fits_the_body_and_its_qr_codes_open_in_a_dialog() {
        test_host::run(|cx| {
            for (w, h, scale) in PROFILE_SIZES {
                let rem = theme::rem_for_window(size(px(w), px(h)), scale);
                let wide = w / rem >= account::PROFILE_WIDE_REM;
                for lang in [Lang::Pl, Lang::En] {
                    let mut cards = None;
                    for name in [
                        "profile-right",
                        "profile-capes",
                        "profile-name-qr",
                        "profile-link-qr",
                    ] {
                        let what = format!("{name} {lang:?} {w}×{h}@{scale}");
                        // The longest name there is: 16 letters, the widest ones.
                        let mut state = showcased(name, lang);
                        state.update(Msg::Backend(BackendEvent::Accounts(vec![PlayerSummary {
                            name: "W".repeat(16),
                            uuid: "0".into(),
                            needs_sign_in: false,
                        }])));
                        let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                        let body = test_host::bounds(cx, chrome::BODY);
                        let card = test_host::bounds(cx, account::PANEL);
                        let name_card = test_host::bounds(cx, account::NAME_CARD);
                        let link = test_host::bounds(cx, account::LINK_SECTION);
                        // The page starts at the body's top and is the same in every state: nothing grows.
                        let here = (card, name_card, link);
                        assert_eq!(*cards.get_or_insert(here), here, "{what}: the page moved");
                        if wide {
                            for (part, at) in [("card", card), ("name", name_card), ("link", link)]
                            {
                                assert!(inside(at, body), "{what}: {part} {at:?} outside {body:?}");
                            }
                            assert!(link.left() > card.right(), "{what}: two columns");
                            for id in [
                                ids::account_action(0),
                                crate::library::ids::OPEN_SKINS,
                                ids::PROFILE_ACCOUNTS,
                                ids::ACCOUNT_NAME,
                                ids::account_link(0),
                                ids::account_link_server(0),
                            ] {
                                let at = test_host::bounds(cx, leak(widgets::selector(id)));
                                assert!(inside(at, body), "{what}: {id:?} {at:?} outside {body:?}");
                            }
                        }
                        // The 16-letter name's room: the name stands whole inside the card.
                        let title = test_host::bounds(cx, account::NAME);
                        assert!(
                            inside(title, card),
                            "{what}: the name {title:?} in {card:?}"
                        );
                        let dialog = cx.debug_bounds(account::QR_DIALOG);
                        if !name.ends_with("-qr") {
                            assert!(dialog.is_none(), "{what}: a dialog");
                            continue;
                        }
                        let window =
                            gpui::Bounds::new(gpui::point(px(0.0), px(0.0)), size(px(w), px(h)));
                        let panel = test_host::bounds(cx, MODAL);
                        assert!(
                            inside(panel, window),
                            "{what}: the dialog {panel:?} in {window:?}"
                        );
                        let code = test_host::bounds(cx, account::NAME_QR);
                        let close = test_host::bounds(cx, leak(widgets::selector(ids::MODAL_OK)));
                        assert!(
                            inside(code, panel),
                            "{what}: the code {code:?} in {panel:?}"
                        );
                        assert!(
                            inside(close, panel),
                            "{what}: Zamknij {close:?} in {panel:?}"
                        );
                        let mut parts = 0;
                        while let Some(part) = cx.debug_bounds(leak(account::url_part(parts))) {
                            assert!(
                                inside(part, panel),
                                "{what}: address piece {parts} {part:?} leaves the dialog {panel:?}"
                            );
                            parts += 1;
                        }
                        assert!(parts >= 4, "{what}: {parts} address pieces drawn");
                    }
                }
            }
        });
    }

    /// Profil's card draws the skin's figure once the skins are read (the 3D picture, wearing the worn cape), in
    /// its own box inside the card; signed out there is no name card and no figure.
    #[test]
    fn profils_card_shows_the_skins_figure() {
        test_host::run(|cx| {
            for (w, h, scale) in [
                (1280.0, 800.0, 1.0),
                (614.4, 384.0, 2.0),
                (1920.0, 1080.0, 1.0),
            ] {
                let what = format!("{w}×{h}@{scale}");
                let (shell, cx, _) = show(
                    cx,
                    showcased("profile-capes", Lang::Pl),
                    size(px(w), px(h)),
                    scale,
                );
                let figure = test_host::bounds(cx, account::FIGURE);
                let card = test_host::bounds(cx, account::PANEL);
                assert!(inside(figure, card), "{what}: {figure:?} in {card:?}");
                let key =
                    shell.read_with(cx, |s, _| s.skin_picture.as_ref().map(|(k, _)| k.clone()));
                let key = key.unwrap_or_else(|| panic!("{what}: no picture"));
                assert_eq!(key.cape.as_deref(), Some("showcase-cape-0"), "{what}");
                let (_, cx, _) = show(
                    cx,
                    showcased("profile-signed-out", Lang::Pl),
                    size(px(w), px(h)),
                    scale,
                );
                assert!(cx.debug_bounds(account::FIGURE).is_none(), "{what}");
                assert!(cx.debug_bounds(account::NAME_CARD).is_none(), "{what}");
            }
        });
    }

    /// Skórka's two lists under one switch: „Skórka” and „Peleryna” stand above the list on both, the preview
    /// stays in its place when the switch changes, and its figure wears the cape picked in the cape list (else the
    /// one worn). The capes are rows like the skins (same left edge, same width, same height), „Brak peleryny”
    /// first; „Zastosuj” stands in the list (the list scrolls by focus, never the page). An account without capes
    /// has the line that says so and no row; a failed change shows its toast.
    #[test]
    fn skorka_switches_between_skins_and_capes_under_one_preview() {
        test_host::run(|cx| {
            use crate::library::ids as lid;
            let lib_state = |name: &str, lang: Lang| {
                let (_, msgs) = crate::library::showcase()
                    .into_iter()
                    .find(|(n, _)| *n == name)
                    .unwrap_or_else(|| panic!("no state named {name}"));
                home_in(&msgs, lang)
            };
            for (w, h, scale) in PROFILE_SIZES {
                for lang in [Lang::Pl, Lang::En] {
                    let what = format!("{lang:?} {w}×{h}@{scale}");
                    let (shell, cx, _) = show(
                        cx,
                        lib_state("lib-skins-cape", lang),
                        size(px(w), px(h)),
                        scale,
                    );
                    let sel = |id| leak(widgets::selector(id));
                    let tabs = (
                        test_host::bounds(cx, sel(lid::tab(0))),
                        test_host::bounds(cx, sel(lid::tab(1))),
                    );
                    let preview = test_host::bounds(cx, library_ui::SKIN_PREVIEW);
                    let skin_row = test_host::bounds(cx, sel(lid::skin(0)));
                    let body = test_host::bounds(cx, chrome::BODY);
                    assert!(
                        inside(tabs.0, body) && inside(tabs.1, body),
                        "{what}: {tabs:?}"
                    );
                    assert!(tabs.1.left() > tabs.0.right(), "{what}: side by side");
                    assert!(
                        skin_row.top() > tabs.0.bottom(),
                        "{what}: the list under the switch"
                    );
                    let worn = shell.read_with(cx, |s, _| {
                        s.skin_picture.as_ref().and_then(|(k, _)| k.cape.clone())
                    });
                    assert!(worn.is_some(), "{what}: the figure wears the worn cape");

                    let (shell, cx, _) = show(
                        cx,
                        lib_state("lib-skins-capes", lang),
                        size(px(w), px(h)),
                        scale,
                    );
                    let tabs_now = (
                        test_host::bounds(cx, sel(lid::tab(0))),
                        test_host::bounds(cx, sel(lid::tab(1))),
                    );
                    assert_eq!(tabs_now, tabs, "{what}: the switch stays");
                    // Beside the list the preview does not move at all; under it (a narrow window) it keeps its
                    // size and its left edge, and stands right under the list, however long that is.
                    let now = test_host::bounds(cx, library_ui::SKIN_PREVIEW);
                    assert_eq!(now.size, preview.size, "{what}: the preview's size");
                    if preview.left() > skin_row.right() {
                        assert_eq!(now.origin, preview.origin, "{what}: the preview stays");
                    } else {
                        assert_eq!(now.left(), preview.left(), "{what}: the preview's edge");
                    }
                    let first = test_host::bounds(cx, sel(lid::cape(0)));
                    assert!((first.left() - skin_row.left()).abs() < px(1.0), "{what}");
                    assert!(
                        (first.size.width - skin_row.size.width).abs() < px(1.0)
                            && (first.size.height - skin_row.size.height).abs() < px(1.0),
                        "{what}: a cape row {first:?} is a skin row {skin_row:?}"
                    );
                    // The focused row (the picked cape) is in view, whatever scrolled.
                    let picked = test_host::bounds(cx, sel(lid::cape(3)));
                    assert!(inside(picked, body), "{what}: the focused row {picked:?}");
                    let key = shell.read_with(cx, |s, _| {
                        s.skin_picture.as_ref().and_then(|(k, _)| k.cape.clone())
                    });
                    assert_eq!(
                        key.as_deref(),
                        Some("showcase-cape-2"),
                        "{what}: the picked cape"
                    );
                    assert!(
                        cx.debug_bounds(library_ui::SKIN_PREVIEW_CAPE).is_some(),
                        "{what}: the preview names the cape"
                    );
                    // Beside the list (two columns of the page), the preview stands whole in the body: nothing of
                    // it waits under a fold a pad cannot reach.
                    let now = test_host::bounds(cx, library_ui::SKIN_PREVIEW);
                    if now.left() > first.right() {
                        assert!(inside(now, body), "{what}: the preview {now:?} in {body:?}");
                    }

                    let (_, cx, _) = show(
                        cx,
                        lib_state("lib-skins-capes-none", lang),
                        size(px(w), px(h)),
                        scale,
                    );
                    assert!(
                        cx.debug_bounds(sel(lid::cape(0))).is_none(),
                        "{what}: no row"
                    );
                    assert!(cx.debug_bounds(sel(lid::CAPE_APPLY)).is_none(), "{what}");
                    assert!(cx.debug_bounds(sel(lid::tab(1))).is_some(), "{what}");

                    let (_, cx, _) = show(
                        cx,
                        lib_state("lib-skins-cape-error", lang),
                        size(px(w), px(h)),
                        scale,
                    );
                    assert!(
                        cx.debug_bounds(TOAST).is_some(),
                        "{what}: the failure is said"
                    );
                }
            }
        });
    }

    /// The audit behind `focus::Layer::set_columns` („to get to the right side you have to
    /// press down”), on every showcase state at the Deck's 1280×800, looked at as drawn (the bounds), so a new
    /// screen laid out in columns is caught here whatever its rows say:
    /// - a focus row drawn wholly to the right of another one, level with it or lower (two columns: in one column
    ///   every row starts at the same left edge), is reached with Right from the left row's last item, and Left
    ///   from its first item moves too;
    /// - an item with another focusable item level with it on its right (or left) never leaves Right (Left) doing
    ///   nothing.
    ///
    /// A row whose Left and Right change its value (a choice, a stepper) is not asked.
    #[test]
    fn left_and_right_reach_what_is_drawn_beside() {
        test_host::run(|cx| {
            let states = (home::showcase().into_iter())
                .chain(login::showcase())
                .chain(settings::showcase())
                .chain(crate::library::showcase());
            let mut stuck = std::collections::BTreeSet::new();
            let (mut asked, mut columns) = (0, 0);
            for (name, msgs) in states {
                // The real services' states need the example's fixture folder.
                if name.starts_with("real-") {
                    continue;
                }
                let viewport = size(px(1280.0), px(800.0));
                let mut state = home_in(&msgs, Lang::Pl);
                settings::showcase_finish(name, &mut state);
                let (shell, cx, _) = show(cx, state, viewport, 1.0);
                let (state, rows) = shell.read_with(cx, |s, _| {
                    (s.state.clone(), s.state.focus.top().rows().to_vec())
                });
                let on = state.screen();
                let window = Bounds::new(gpui::point(px(0.0), px(0.0)), viewport);
                let mut at = |id: FocusId| {
                    let b = cx.debug_bounds(leak(widgets::selector(id)))?;
                    (inside(b, window) && b.size.height > px(0.0)).then_some(b)
                };
                // Home's tab bar shows the tab beside (its own tests walk it).
                let rows: Vec<Vec<(FocusId, Bounds<Pixels>)>> = (rows.iter())
                    .filter(|row| row[0].name != ids::home_tab(0).name)
                    .filter_map(|row| row.iter().map(|id| Some((*id, at(*id)?))).collect())
                    .collect();
                let mut ask = |id: FocusId, dir: Dir, beside: FocusId| {
                    let mut state = state.clone();
                    if !state.focus.top_mut().set(id) || state.steps(id) {
                        return;
                    }
                    asked += 1;
                    state.update(Msg::Nav(NavInput::Move(dir)));
                    if state.focus.current() == id && state.screen() == on {
                        stuck.insert(format!(
                            "{name}: {dir:?} on {} (beside it: {})",
                            id.name, beside.name
                        ));
                    }
                };
                // Rows drawn side by side.
                for left in &rows {
                    let (last, edge) = left[left.len() - 1];
                    for right in &rows {
                        let (first, start) = right[0];
                        // (A row wholly above the left one is the block before it, not its neighbour: Konto's
                        // cards hold their buttons at their right end, above the footer's row.)
                        if start.left() >= edge.right() - px(1.0)
                            && start.bottom() > edge.top()
                            && (right.iter()).all(|(_, b)| b.left() >= edge.right() - px(1.0))
                            && (left.iter()).all(|(_, b)| b.right() <= start.left() + px(1.0))
                        {
                            columns += 1;
                            ask(last, Dir::Right, first);
                            ask(first, Dir::Left, last);
                        }
                    }
                }
                // Items level with each other.
                let drawn: Vec<(FocusId, Bounds<Pixels>)> = rows.concat();
                for (id, at) in &drawn {
                    let level = |b: &Bounds<Pixels>| {
                        let shared = at.bottom().min(b.bottom()) - at.top().max(b.top());
                        shared >= at.size.height.min(b.size.height) * 0.5
                    };
                    for dir in [Dir::Right, Dir::Left] {
                        let beside = drawn.iter().find(|(other, b)| {
                            let that_side = match dir {
                                Dir::Right => b.left() >= at.right() - px(1.0),
                                _ => b.right() <= at.left() + px(1.0),
                            };
                            other != id && that_side && level(b)
                        });
                        if let Some((beside, _)) = beside {
                            ask(*id, dir, *beside);
                        }
                    }
                }
            }
            assert!(asked > 500, "only {asked} items were asked");
            assert!(
                columns > 0,
                "no state drawn in columns was seen (Profil is one)"
            );
            let stuck: Vec<_> = stuck.into_iter().collect();
            assert!(
                stuck.is_empty(),
                "the focus does not move on:\n{}",
                stuck.join("\n")
            );
        });
    }

    /// Every dialog as the update's: a long list of what is missing, a pack's plan of forty
    /// mods, a removal with two dozen dependencies, a mod conflict with many notes, a long message – at every size
    /// and in both languages the panel stands whole inside the window above the hints' line, its title and every
    /// answer inside it, the text between them and as wide as its window. Where the text is longer than that
    /// window it scrolls: the hints say so, Down (the pad's and the keys') walks it to its very end without moving
    /// the title, the answers or the panel, and Up walks back to the start. Where it fits, nothing scrolls and no
    /// hint says it could. (`name`: one of the dialogs; it scrolls in at least `at_least` of its windows.)
    fn a_long_dialog_fits_every_window_and_scrolls_by_the_pad(name: &'static str, at_least: usize) {
        test_host::run(move |cx| {
            let mut scrolled = 0;
            for (w, h, scale) in PROFILE_SIZES.into_iter().chain([(640.0, 360.0, 1.0)]) {
                for lang in [Lang::Pl, Lang::En] {
                    let what = format!("{name} {lang:?} {w}×{h}@{scale}");
                    let viewport = size(px(w), px(h));
                    let mut state = showcased(name, lang);
                    settings::showcase_finish(name, &mut state);
                    assert!(state.modal().is_some(), "{what}: no dialog");
                    let answers: Vec<FocusId> = state.focus.top().rows().concat();
                    let (shell, cx, _) = show(cx, state, viewport, scale);
                    let frames = |cx: &mut VisualTestContext| {
                        for _ in 0..4 {
                            cx.run_until_parked();
                            draw(cx);
                        }
                    };
                    frames(cx);
                    let window = Bounds::new(gpui::point(px(0.0), px(0.0)), viewport);
                    let sel = |id| leak(widgets::selector(id));
                    let panel = test_host::bounds(cx, MODAL);
                    let hints = test_host::bounds(cx, MODAL_HINTS);
                    assert!(inside(panel, window), "{what}: the panel {panel:?}");
                    assert!(
                        panel.bottom() <= hints.top() + px(1.0),
                        "{what}: the panel {panel:?} over the hints {hints:?}"
                    );
                    let title = cx.debug_bounds(widgets::DIALOG_TITLE);
                    let text = test_host::bounds(cx, widgets::DIALOG_TEXT);
                    let placed = |cx: &mut VisualTestContext| {
                        (answers.iter())
                            .map(|id| test_host::bounds(cx, sel(*id)))
                            .collect::<Vec<_>>()
                    };
                    let at_first = placed(cx);
                    for (id, b) in answers.iter().zip(&at_first) {
                        assert!(inside(*b, panel), "{what}: {id:?} {b:?} in {panel:?}");
                        assert!(
                            text.bottom() <= b.top() + px(1.0),
                            "{what}: text over {id:?}"
                        );
                    }
                    if let Some(title) = title {
                        assert!(inside(title, panel), "{what}: the title {title:?}");
                        assert!(
                            text.top() >= title.bottom() - px(1.0),
                            "{what}: text over the title"
                        );
                    }
                    assert!(inside(text, panel), "{what}: the text {text:?}");
                    let read = |cx: &mut VisualTestContext| {
                        shell.read_with(cx, |s, _| {
                            (
                                s.notes_scroll.offset().y,
                                s.notes_scroll.max_offset().y,
                                s.hints(s.state.screen()),
                            )
                        })
                    };
                    let (at, max, said) = read(cx);
                    assert_eq!(at, px(0.0), "{what}: the text starts at its top");
                    let says = said.contains(&(NavInput::Move(Dir::Down), Str::Scroll));
                    assert_eq!(says, max > px(0.5), "{what}: the hint and the overflow");
                    if max <= px(0.5) {
                        continue;
                    }
                    // A text that scrolls shows at least two of its lines at a time (in a 640×360 window the
                    // answers, each on its own line, left it a sliver).
                    let rem = theme::rem_for_window(viewport, scale);
                    let two = px(2.0 * theme::BODY.size * theme::BODY.line * rem);
                    assert!(
                        text.size.height >= two - px(1.0),
                        "{what}: the text's window {:?} is under two lines (panel {panel:?}, title {title:?}, \
                             answers {:?})",
                        text.size.height,
                        cx.debug_bounds(widgets::DIALOG_ANSWERS),
                    );
                    scrolled += 1;
                    let press = |dir: Dir, cx: &mut VisualTestContext| {
                        shell.update_in(cx, |shell, window, cx| {
                            shell.dispatch(Msg::Nav(NavInput::Move(dir)), window, cx);
                        });
                        frames(cx);
                    };
                    for _ in 0..60 {
                        press(Dir::Down, cx);
                    }
                    let (at, max, _) = read(cx);
                    assert!(
                        (at + max).abs() <= px(1.0),
                        "{what}: Down ends at {at:?} of {max:?}"
                    );
                    assert_eq!(placed(cx), at_first, "{what}: the answers moved");
                    assert_eq!(
                        test_host::bounds(cx, MODAL),
                        panel,
                        "{what}: the panel moved"
                    );
                    if let Some(title) = title {
                        assert_eq!(
                            cx.debug_bounds(widgets::DIALOG_TITLE),
                            Some(title),
                            "{what}: the title moved"
                        );
                    }
                    for _ in 0..60 {
                        press(Dir::Up, cx);
                    }
                    assert_eq!(read(cx).0, px(0.0), "{what}: Up ends at the top");
                }
            }
            // The Deck's size and the small ones at least: the long texts are longer than the window there.
            assert!(
                scrolled >= at_least,
                "{name} scrolled in only {scrolled} windows"
            );
        });
    }

    /// One test a dialog, so they run side by side; together every one of [`settings::LONG_DIALOGS`].
    macro_rules! long_dialogs {
        ($($test:ident: $name:literal, $at_least:literal;)*) => {
            $(#[test]
            fn $test() {
                a_long_dialog_fits_every_window_and_scrolls_by_the_pad($name, $at_least);
            })*

            #[test]
            fn every_long_dialog_has_its_test() {
                assert_eq!([$($name),*], settings::LONG_DIALOGS);
            }
        };
    }

    long_dialogs! {
        the_long_missing_dialog_fits_every_window_and_scrolls: "dialog-long-missing", 14;
        the_long_mods_dialog_fits_every_window_and_scrolls: "dialog-long-mods", 16;
        the_long_plan_dialog_fits_every_window_and_scrolls: "dialog-long-plan", 16;
        the_long_remove_dialog_fits_every_window_and_scrolls: "dialog-long-remove", 10;
        the_long_info_dialog_fits_every_window_and_scrolls: "dialog-long-info", 16;
    }

    /// The update's dialog with a long note (a real release's, thirteen sentences): at every size, in both languages,
    /// the panel stands whole inside the window above the hints' line, its title and both answers inside it, and
    /// every line of the notes inside the notes' own window from side to side. Where the notes are longer than
    /// that window they scroll: the hints say so, Down (the pad's and the keys') walks them to their very end and
    /// on the way every line has stood whole in view, the answers never moving; Up walks back to the start. Where
    /// they fit, nothing scrolls and no hint says it could. A short note is one plain line, no list mark.
    #[test]
    fn a_long_update_note_fits_every_window_and_scrolls_by_the_pad() {
        test_host::run(|cx| {
            let mut scrolled = 0;
            for (w, h, scale) in PROFILE_SIZES.into_iter().chain([(640.0, 360.0, 1.0)]) {
                for lang in [Lang::Pl, Lang::En] {
                    let what = format!("{lang:?} {w}×{h}@{scale}");
                    let viewport = size(px(w), px(h));
                    let (shell, cx, _) =
                        show(cx, showcased("update-offer-long", lang), viewport, scale);
                    let frames = |cx: &mut VisualTestContext| {
                        for _ in 0..4 {
                            cx.run_until_parked();
                            draw(cx);
                        }
                    };
                    frames(cx);
                    let window = Bounds::new(gpui::point(px(0.0), px(0.0)), viewport);
                    let sel = |id| leak(widgets::selector(id));
                    let panel = test_host::bounds(cx, MODAL);
                    let hints = test_host::bounds(cx, MODAL_HINTS);
                    assert!(
                        inside(panel, window),
                        "{what}: the panel {panel:?} in {window:?}"
                    );
                    assert!(
                        panel.bottom() <= hints.top() + px(1.0),
                        "{what}: the panel {panel:?} over the hints {hints:?}"
                    );
                    let title = test_host::bounds(cx, widgets::DIALOG_TITLE);
                    let answers = (
                        test_host::bounds(cx, sel(ids::MODAL_YES)),
                        test_host::bounds(cx, sel(ids::MODAL_NO)),
                    );
                    let notes = test_host::bounds(cx, UPDATE_NOTES);
                    for (part, at) in [
                        ("title", title),
                        ("Aktualizuj", answers.0),
                        ("Później", answers.1),
                        ("notes", notes),
                    ] {
                        assert!(inside(at, panel), "{what}: {part} {at:?} in {panel:?}");
                    }
                    assert!(
                        notes.top() >= title.bottom(),
                        "{what}: notes under the title"
                    );
                    assert!(
                        notes.bottom() <= answers.0.top(),
                        "{what}: notes above the answers"
                    );
                    let count = i18n::note_lines(match lang {
                        Lang::Pl => settings::LONG_NOTES_PL,
                        Lang::En => settings::LONG_NOTES_EN,
                    })
                    .len();
                    assert_eq!(count, 13, "{what}");
                    let mut whole = vec![false; count];
                    // A window lower than the grid's least (640×360 at scale 1) has a notes' window lower than the
                    // longest note: that note is read in parts, its first and its last line each seen in view
                    // (Down moves less than the window, so no part between is skipped).
                    let low = h < 400.0;
                    let mut ends = vec![(false, false); count];
                    let mut look = |cx: &mut VisualTestContext, whole: &mut Vec<bool>| {
                        for (i, seen) in whole.iter_mut().enumerate() {
                            let line = test_host::bounds(cx, leak(format!("{UPDATE_NOTE}-{i}")));
                            assert!(
                                line.left() >= notes.left() - px(1.0)
                                    && line.right() <= notes.right() + px(1.0),
                                "{what}: line {i} {line:?} wider than {notes:?}"
                            );
                            assert!(
                                low || line.size.height <= notes.size.height,
                                "{what}: line {i} is taller than the notes' window"
                            );
                            let shows = |y: Pixels| {
                                y >= notes.top() - px(1.0) && y <= notes.bottom() + px(1.0)
                            };
                            ends[i].0 |= shows(line.top());
                            ends[i].1 |= shows(line.bottom());
                            *seen |= inside(line, notes) || (low && ends[i].0 && ends[i].1);
                        }
                    };
                    look(cx, &mut whole);
                    let read = |cx: &mut VisualTestContext| {
                        shell.read_with(cx, |s, _| {
                            (
                                s.notes_scroll.offset().y,
                                s.notes_scroll.max_offset().y,
                                s.hints(s.state.screen()),
                            )
                        })
                    };
                    let (at, max, said) = read(cx);
                    assert_eq!(at, px(0.0), "{what}: the notes start at their top");
                    let says = said.contains(&(NavInput::Move(Dir::Down), Str::Scroll));
                    assert_eq!(says, max > px(0.5), "{what}: the hint and the overflow");
                    let press = |dir: Dir, cx: &mut VisualTestContext| {
                        shell.update_in(cx, |shell, window, cx| {
                            shell.dispatch(Msg::Nav(NavInput::Move(dir)), window, cx);
                        });
                        frames(cx);
                    };
                    eprintln!(
                        "{what}: panel {:?}, notes {:?} + {max:?} to scroll",
                        panel.size, notes.size.height
                    );
                    if max > px(0.5) {
                        scrolled += 1;
                        for _ in 0..40 {
                            press(Dir::Down, cx);
                            look(cx, &mut whole);
                        }
                        let (at, max, _) = read(cx);
                        assert!(
                            (at + max).abs() <= px(1.0),
                            "{what}: Down ends at {at:?} of {max:?}"
                        );
                        let now = (
                            test_host::bounds(cx, sel(ids::MODAL_YES)),
                            test_host::bounds(cx, sel(ids::MODAL_NO)),
                        );
                        assert_eq!(now, answers, "{what}: the answers moved");
                        assert_eq!(
                            test_host::bounds(cx, MODAL),
                            panel,
                            "{what}: the panel moved"
                        );
                        let focus = shell.read_with(cx, |s, _| s.state.focus.current());
                        assert_eq!(
                            focus,
                            ids::MODAL_YES,
                            "{what}: the focus stays on Aktualizuj"
                        );
                        for _ in 0..40 {
                            press(Dir::Up, cx);
                        }
                        assert_eq!(read(cx).0, px(0.0), "{what}: Up ends at the top");
                    }
                    assert!(
                        whole.iter().all(|w| *w),
                        "{what}: lines never whole in view: {whole:?}"
                    );

                    // A short note: one plain line, nothing to scroll, the panel as high as its text.
                    let (shell, cx, _) = show(cx, showcased("update-offer", lang), viewport, scale);
                    frames(cx);
                    let short = test_host::bounds(cx, MODAL);
                    assert!(inside(short, window), "{what}: the short panel");
                    assert!(
                        short.size.height < panel.size.height,
                        "{what}: {short:?} {panel:?}"
                    );
                    // (In a 640×360 window both are as wide as the window.)
                    assert!(
                        short.size.width < panel.size.width || low,
                        "{what}: a short note in the wide panel {short:?}"
                    );
                    let gap = |cx: &mut VisualTestContext| {
                        test_host::bounds(cx, sel(ids::MODAL_YES)).top()
                            - test_host::bounds(cx, widgets::DIALOG_TITLE).bottom()
                    };
                    let with_text = gap(cx);

                    let max = shell.read_with(cx, |s, _| s.notes_scroll.max_offset().y);
                    assert!(max <= px(0.5), "{what}: a short note scrolls");
                    assert!(
                        cx.debug_bounds(leak(format!("{UPDATE_NOTE}-2"))).is_some(),
                        "{what}"
                    );

                    // No notes at all (a Flatpak's offer from the portal): the title and the answers, no hole
                    // where the notes would be.
                    let mut state = showcased("update-offer", lang);
                    state.update(Msg::Update(crate::update::Event::Available {
                        version: "0.2.0".into(),
                        changelog_pl: String::new(),
                        changelog_en: String::new(),
                        size: 5,
                    }));
                    assert_eq!(state.modal(), Some(&Modal::UpdateOffer), "{what}");
                    let (_, cx, _) = show(cx, state, viewport, scale);
                    frames(cx);
                    let bare = test_host::bounds(cx, MODAL);
                    assert!(inside(bare, window), "{what}: the bare panel");
                    assert!(
                        cx.debug_bounds(UPDATE_NOTES).is_none(),
                        "{what}: an empty notes block"
                    );
                    for id in [ids::MODAL_YES, ids::MODAL_NO] {
                        assert!(
                            inside(test_host::bounds(cx, sel(id)), bare),
                            "{what}: {id:?}"
                        );
                    }
                    assert!(
                        gap(cx) < with_text,
                        "{what}: a hole where the notes would be"
                    );
                }
            }
            assert!(scrolled > 0, "no size made the long note scroll");
        });
    }

    /// „Zastosuj” on a cape keeps the focus: the answer (the change made, or refused) has the skins read again, and
    /// that list arriving must not take the focus to the list's first row, as a page's first load does.
    #[test]
    fn the_focus_stays_on_zastosuj_through_a_cape_change() {
        test_host::run(|cx| {
            use crate::backend::{SkinAction, SkinFailure};
            use crate::library::ids as lid;
            let (_, msgs) = crate::library::showcase()
                .into_iter()
                .find(|(n, _)| *n == "lib-skins-capes")
                .expect("the state");
            for answer in [Ok(()), Err(SkinFailure::Unavailable)] {
                let what = format!("{answer:?}");
                let viewport = size(px(1280.0), px(800.0));
                let (shell, cx, _) = show(cx, home_in(&msgs, Lang::Pl), viewport, 1.0);
                let press = |msg: Msg, cx: &mut VisualTestContext| {
                    shell.update_in(cx, |shell, window, cx| shell.dispatch(msg, window, cx));
                    for _ in 0..4 {
                        cx.run_until_parked();
                        draw(cx);
                    }
                    shell.read_with(cx, |s, _| s.state.focus.current())
                };
                let mut at = press(Msg::Nav(NavInput::Move(Dir::Down)), cx);
                for _ in 0..20 {
                    if at == lid::CAPE_APPLY {
                        break;
                    }
                    at = press(Msg::Nav(NavInput::Move(Dir::Down)), cx);
                }
                assert_eq!(at, lid::CAPE_APPLY, "{what}: Down reaches Zastosuj");
                let at = press(Msg::Nav(NavInput::Accept), cx);
                assert_eq!(at, lid::CAPE_APPLY, "{what}: sent");
                assert!(
                    shell.read_with(cx, |s, _| s.state.library.cape_busy),
                    "{what}: the change is on its way"
                );
                let answer = Msg::Backend(BackendEvent::Skin(SkinAction::CapeSet, answer));
                let at = press(answer, cx);
                assert_eq!(at, lid::CAPE_APPLY, "{what}: the answer moved the focus");
                let b = test_host::bounds(cx, leak(widgets::selector(lid::CAPE_APPLY)));
                assert!(inside(b, test_host::bounds(cx, chrome::BODY)), "{what}");
            }
        });
    }

    /// Ustawienia in a window under the grid's minimum (640×360 at scale 1): every row's name is as wide as in a
    /// window that holds the grid, at the smaller rem, or goes on to a second line: nothing cut to „Jęz…” or
    /// „Podzielony ek…”.
    #[test]
    fn ustawienias_names_stay_whole_in_a_narrow_window() {
        use crate::library::ids as lid;
        let names = [
            ids::OPEN_ACCOUNT,
            ids::LANGUAGE,
            ids::OPEN_UPDATES,
            ids::OPEN_STEAM,
            ids::OPEN_DIAGNOSTICS,
            ids::OPEN_ADVANCED,
            lid::PAD_SUPPORT,
            lid::SPLIT_SUPPORT,
            lid::LAN_SUPPORT,
            lid::VR_SUPPORT,
            ids::DISCORD,
        ];
        test_host::run(move |cx| {
            let mut cut = Vec::new();
            // Gaming mode: „Dodaj do Steam” unavailable, its reason and the word in place of its arrow.
            for (lang, gaming) in [Lang::Pl, Lang::En]
                .map(|l| [(l, false), (l, true)])
                .concat()
            {
                let mut widths = Vec::new();
                for (w, h) in [(1280.0, 800.0), (640.0, 360.0)] {
                    let viewport = size(px(w), px(h));
                    let (_, cx, _) =
                        show(cx, state_on(Screen::Settings, lang, gaming), viewport, 1.0);
                    for _ in 0..3 {
                        cx.run_until_parked();
                        draw(cx);
                    }
                    let rem = theme::rem_for_window(viewport, 1.0);
                    widths.push(names.map(|id| {
                        let b =
                            test_host::bounds(cx, leak(format!("{}-label", widgets::selector(id))));
                        (b.size.width.as_f32() / rem, b.size.height.as_f32() / rem)
                    }));
                }
                for (i, id) in names.iter().enumerate() {
                    let ((wide, line), (narrow, high)) = (widths[0][i], widths[1][i]);
                    // Whole on one line, or (a switch's name) on to a second line.
                    if narrow < wide - 0.1 && high < 1.5 * line {
                        cut.push(format!(
                            "{lang:?} gaming {gaming} {id:?}: {narrow:.2} rem of {wide:.2}"
                        ));
                    }
                }
            }
            assert!(cut.is_empty(), "names cut at 640×360:\n{}", cut.join("\n"));
        });
    }

    /// „Dzienniki i awarie” in a window narrower than the grid (640×360 at scale 1): its buttons stand in the body,
    /// the caption beside them goes under them instead of wrapping a letter to a line (which pushed the log far
    /// below the body, out of reach), and the cause and the log's first lines are in reach of the body's scroll.
    #[test]
    fn the_game_log_stays_in_reach_in_a_narrow_window() {
        test_host::run(|cx| {
            for (w, h, scale) in [(640.0, 360.0, 1.0), (1280.0, 800.0, 1.0)] {
                for lang in [Lang::Pl, Lang::En] {
                    for name in ["advanced-logs-crash", "advanced-logs-launcher"] {
                        let what = format!("{name} {lang:?} {w}×{h}@{scale}");
                        let mut state = showcased(name, lang);
                        settings::showcase_finish(name, &mut state);
                        let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                        for _ in 0..4 {
                            cx.run_until_parked();
                            draw(cx);
                        }
                        let body = test_host::bounds(cx, chrome::BODY);
                        let reach = body.bottom()
                            + shell.read_with(cx, |s, _| s.body_scroll.max_offset().y);
                        let back = test_host::bounds(cx, leak(widgets::selector(ids::BACK)));
                        assert!(inside(back, body), "{what}: Wstecz {back:?} in {body:?}");
                        for id in [ids::LOG_PREV, ids::LOG_NEXT, ids::LOG_FOLDER] {
                            if let Some(b) = cx.debug_bounds(leak(widgets::selector(id))) {
                                assert!(
                                    b.left() >= body.left() - px(1.0)
                                        && b.right() <= body.right() + px(1.0)
                                        && b.top() < reach,
                                    "{what}: {id:?} {b:?} in {body:?}"
                                );
                            }
                        }
                        let lines = test_host::bounds(cx, GAME_LOG);
                        assert!(
                            lines.size.height > px(0.0) && lines.top() < reach,
                            "{what}: the log {lines:?}, reach {reach:?}"
                        );
                    }
                }
            }
        });
    }

    fn showcased(name: &str, lang: Lang) -> AppState {
        let (_, msgs) = (home::showcase().into_iter())
            .chain(settings::showcase())
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no state named {name}"));
        home_in(&msgs, lang)
    }

    fn part(id: FocusId, name: &str) -> &'static str {
        leak(format!("{}-{name}", widgets::selector(id)))
    }

    /// The first row of Zaawansowane that is on screen.
    fn drawn_first(rows: &[advanced::Row], cx: &mut VisualTestContext) -> Bounds<Pixels> {
        (rows.iter())
            .find_map(|row| cx.debug_bounds(leak(widgets::selector(row.id))))
            .expect("a row is drawn")
    }

    /// The rows of Zaawansowane that are on screen, each whole inside the list.
    fn whole_rows(cx: &mut VisualTestContext, what: &str) -> Vec<FocusId> {
        let list = test_host::bounds(cx, advanced::LIST);
        let drawn: Vec<FocusId> = (ids::TUNING.into_iter())
            .filter(|id| {
                let Some(row) = cx.debug_bounds(leak(widgets::selector(*id))) else {
                    return false;
                };
                assert!(
                    inside(row, list),
                    "{what}: {id:?} {row:?} is cut by {list:?}"
                );
                true
            })
            .collect();
        assert!(!drawn.is_empty(), "{what}: no row is drawn");
        drawn
    }

    /// Every state of the settings, Zaawansowane, the account and About, in both languages
    /// and at every size: the focused item lies whole inside the frame's body from the first
    /// frame; a message and a toast stay on the screen. Zaawansowane shows whole rows only
    /// (none cut by the list's edge), the focused one among them, with a bar while rows are
    /// left out, "Wstecz" under the list and a message beside it, over no row; its rows are
    /// one size (but a list of values, whose row grows) with their arrows under each other,
    /// each explanation on one line, and "Przywróć domyślne" inside its row, clear of the
    /// value. The settings fit without scrolling. The account's
    /// card holds its name on one line, its buttons under it. About shows every part, and its QR
    /// code is a square of whole device pixels beside the text.
    /// Review 1.0 item 17 (and profil2's note): every row of Zaawansowane but a list of values keeps its explanation on
    /// one line, so every row is one height, also in a narrow window (940×1030: MangoHud's and the Java row's text
    /// wrapped there); and the screen names the game it is about.
    #[test]
    fn zaawansowane_rows_are_one_line_in_a_narrow_window_too() {
        test_host::run(|cx| {
            for (w, h, scale) in [
                (940.0, 1030.0, 1.0),
                (1280.0, 800.0, 1.0),
                (960.0, 540.0, 2.0),
            ] {
                let viewport = size(px(w), px(h));
                let rem = theme::rem_for_window(viewport, scale);
                // Every Zaawansowane state in the narrow window (each help text there is: system Javas, MangoHud
                // missing or in gaming mode…); two of them at the other sizes.
                let names: Vec<&str> = match w {
                    940.0 => (settings::showcase().into_iter())
                        .map(|(n, _)| n)
                        .filter(|n| n.starts_with("advanced-"))
                        .collect(),
                    _ => vec!["advanced-heap", "advanced-java"],
                };
                for lang in [Lang::Pl, Lang::En] {
                    for &name in &names {
                        // The two main states walk down every row; the others are drawn where they stand.
                        let count = match name {
                            "advanced-heap" | "advanced-java" => {
                                advanced::rows(&showcased(name, lang)).len()
                            }
                            _ => 1,
                        };
                        for step in 0..count {
                            let what = format!("{name} {lang:?} {w}×{h}@{scale} step {step}");
                            let mut state = showcased(name, lang);
                            if state.instance.is_some() {
                                assert!(
                                    state.advanced_game(lang).is_some(),
                                    "{what}: no game name"
                                );
                            }
                            for _ in 0..step {
                                state.update(Msg::Nav(NavInput::Move(Dir::Down)));
                            }
                            let rows = advanced::rows(&state);
                            let (_, cx, _) = show(cx, state, viewport, scale);
                            for row in &rows {
                                if matches!(
                                    row.kind,
                                    advanced::Kind::Option {
                                        value: widgets::OptionValue::List(_),
                                        ..
                                    }
                                ) {
                                    continue;
                                }
                                let Some(b) =
                                    test_host::try_bounds(cx, leak(widgets::selector(row.id)))
                                else {
                                    continue;
                                };
                                assert!(
                                    (b.size.height.as_f32() - advanced::ROW_HIGH_REM * rem).abs()
                                        < 1.0,
                                    "{what}: {:?} is {} px tall, a row is {}",
                                    row.text.label,
                                    b.size.height.as_f32(),
                                    advanced::ROW_HIGH_REM * rem
                                );
                            }
                        }
                    }
                }
            }
        });
    }

    /// A saved report's „Otwórz folder” stands under „Zapisz raport” and over „Wstecz”, inside the body, at every
    /// size and in both languages (with the report's line at the foot).
    #[test]
    fn a_saved_reports_folder_button_stands_in_the_column() {
        test_host::run(|cx| {
            for (w, h, scale) in LOGIN_SIZES {
                for lang in [Lang::Pl, Lang::En] {
                    let what = format!("{lang:?} {w}×{h}@{scale}");
                    let (_, msgs) = settings::showcase()
                        .into_iter()
                        .find(|(n, _)| *n == "diagnostics-report")
                        .expect("diagnostics-report");
                    let mut state = home_in(&msgs, lang);
                    state.report_written(Ok(std::path::Path::new(settings::SHOWCASE_REPORT)));
                    assert_eq!(state.screen(), Screen::Diagnostics, "{what}");
                    let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                    let body = test_host::bounds(cx, chrome::BODY);
                    let at = |cx: &mut VisualTestContext, id: FocusId| {
                        test_host::bounds(cx, leak(widgets::selector(id)))
                    };
                    let report = at(cx, ids::DIAG_REPORT);
                    let folder = at(cx, ids::DIAG_REPORT_FOLDER);
                    let back = at(cx, ids::BACK);
                    for b in [report, folder, back] {
                        assert!(inside(b, body), "{what}: {b:?} {body:?}");
                    }
                    assert!(
                        report.bottom() <= folder.top() && folder.bottom() <= back.top(),
                        "{what}: {report:?} {folder:?} {back:?}"
                    );
                    let status = test_host::bounds(cx, DIAG_STATUS);
                    assert!(back.bottom() <= status.top(), "{what}: {status:?}");
                    cx.update(|window, _| window.remove_window());
                    cx.run_until_parked();
                }
            }
        });
    }

    #[test]
    fn the_settings_screens_fit_every_size() {
        use crate::ui::qr;
        test_host::run(|cx| {
            for (w, h, scale) in LOGIN_SIZES {
                let viewport = size(px(w), px(h));
                let rem = theme::rem_for_window(viewport, scale);
                let window =
                    Bounds::from_corners(gpui::point(px(0.), px(0.)), gpui::point(px(w), px(h)));
                let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(1.0);
                // Every state on the Deck (16:10) and on a 1080p TV (16:9); at the other sizes,
                // which are the same two grids with other pixels, one state of each kind (a
                // full pass at every size takes a minute and a half and draws the same rows).
                let all = [(614.4, 2.0), (1920.0, 1.0)].contains(&(w, scale));
                let kinds = [
                    "settings",
                    "advanced-heap",
                    "advanced-java",
                    "advanced-jvm-args-long",
                    "advanced-version",
                    "advanced-back",
                    "advanced-gaming-mode",
                    "advanced-no-settings",
                    "advanced-unreadable",
                    "advanced-toast",
                    "advanced-version-reset",
                    "confirm-repair",
                    "account-in",
                    "account-out",
                    "about",
                ];
                for lang in [Lang::Pl, Lang::En] {
                    for (name, msgs) in settings::showcase() {
                        if !all && !kinds.contains(&name) {
                            continue;
                        }
                        let what = format!("{name} {lang:?} {w}×{h}@{scale}");
                        let state = home_in(&msgs, lang);
                        let screen = state.screen();
                        let update_rows = state.rows_for(Screen::Updates).concat();
                        // The offer, „gotowa” and the message of an update the portal refused.
                        let state_is_update_modal =
                            matches!(state.modal(), Some(Modal::UpdateOffer | Modal::UpdateReady))
                                || (name.starts_with("update-")
                                    && matches!(state.modal(), Some(Modal::Info(_))));
                        let focus = state.focus.root().current();
                        let answers: Vec<FocusId> = match state.modal() {
                            Some(_) => state.focus.top().rows().concat(),
                            None => Vec::new(),
                        };
                        let has_toast = state.toast.is_some();
                        let rows = advanced::rows(&state);
                        let section = advanced::section(&state);
                        let message = state.advanced_message().is_some();
                        let log_view = state.log_open;
                        let accounts = state.accounts.len();
                        let (_, cx, _) = show(cx, state, viewport, scale);
                        let body = test_host::bounds(cx, chrome::BODY);
                        let of = |cx: &mut VisualTestContext, id: FocusId| {
                            test_host::bounds(cx, leak(widgets::selector(id)))
                        };
                        let focused = of(cx, focus);
                        assert!(inside(focused, body), "{what}: {focus:?} {focused:?}");
                        // The bar's longest promise (change, restore the default, back) stays
                        // on the footer's line.
                        let footer = test_host::bounds(cx, chrome::FOOTER);
                        let hints = test_host::bounds(cx, chrome::HINTS);
                        assert!(
                            footer.right() < hints.left()
                                && (footer.center().y - hints.center().y).abs() < px(1.0),
                            "{what}: {footer:?} {hints:?}"
                        );

                        assert_eq!(cx.debug_bounds(MODAL).is_some(), !answers.is_empty());
                        if !answers.is_empty() {
                            let modal = test_host::bounds(cx, MODAL);
                            assert!(inside(modal, window), "{what}: {modal:?}");
                            for id in answers {
                                let b = of(cx, id);
                                assert!(inside(b, modal), "{what}: {id:?} {b:?}");
                            }
                        }
                        assert_eq!(cx.debug_bounds(TOAST).is_some(), has_toast, "{what}");
                        if has_toast {
                            let toast = test_host::bounds(cx, TOAST);
                            assert!(inside(toast, window), "{what}: {toast:?}");
                            let footer = test_host::bounds(cx, chrome::FOOTER);
                            assert!(toast.bottom() <= footer.top(), "{what}: toast over the bar");
                        }

                        match screen {
                            Screen::Settings => {
                                let items = [
                                    ids::OPEN_ACCOUNT,
                                    ids::LANGUAGE,
                                    ids::OPEN_STEAM,
                                    ids::DISCORD,
                                    ids::OPEN_ADVANCED,
                                    ids::OPEN_DIAGNOSTICS,
                                    ids::OPEN_UPDATES,
                                    crate::library::ids::PAD_SUPPORT,
                                    crate::library::ids::SPLIT_SUPPORT,
                                    crate::library::ids::LAN_SUPPORT,
                                    crate::library::ids::VR_SUPPORT,
                                    ids::BACK,
                                    ids::QUIT,
                                ];
                                for id in items {
                                    let b = of(cx, id);
                                    assert!(inside(b, body), "{what}: {id:?} {b:?}");
                                }
                                // Two fixed columns (review item 12): every item of a column has the
                                // column's edges and a row's height; the columns' lines stand level.
                                let left = [
                                    ids::OPEN_ACCOUNT,
                                    ids::LANGUAGE,
                                    ids::OPEN_UPDATES,
                                    ids::OPEN_STEAM,
                                    ids::OPEN_DIAGNOSTICS,
                                    ids::OPEN_ADVANCED,
                                ]
                                .map(|id| of(cx, id));
                                let right = [
                                    crate::library::ids::PAD_SUPPORT,
                                    crate::library::ids::SPLIT_SUPPORT,
                                    crate::library::ids::LAN_SUPPORT,
                                    crate::library::ids::VR_SUPPORT,
                                    ids::DISCORD,
                                ]
                                .map(|id| of(cx, id));
                                for column in [&left[..], &right[..]] {
                                    for b in column {
                                        assert!(
                                            near(b.left(), column[0].left())
                                                && near(b.right(), column[0].right()),
                                            "{what}: {b:?} out of its column {:?}",
                                            column[0]
                                        );
                                    }
                                }
                                for (l, r) in left.iter().zip(&right) {
                                    assert!(near(l.top(), r.top()), "{what}: {l:?} {r:?}");
                                    assert!(l.right() < r.left(), "{what}: {l:?} {r:?}");
                                }
                                // The quit item stands on the way back's line, at the far
                                // right of the rows, and the line is set apart from them.
                                let (back, quit) = (of(cx, ids::BACK), of(cx, ids::QUIT));
                                assert_eq!(back.top(), quit.top(), "{what}");
                                assert!(back.right() < quit.left(), "{what}");
                                let about = right[0];
                                assert!(near(quit.right(), about.right()), "{what}: {quit:?}");
                                let apart = (back.top() - left[5].bottom()).as_f32() / rem;
                                assert!(apart >= 1.4, "{what}: {apart} rem under the rows");
                                // The rows run the width of the frame's grid: from the
                                // header's left edge to where the bar's hints end.
                                let header = test_host::bounds(cx, chrome::HEADER);
                                assert!(
                                    near(left[0].left(), header.left())
                                        && near(about.right(), hints.right())
                                        && near(about.right(), body.right()),
                                    "{what}: rows {about:?}, the grid {body:?}"
                                );
                            }
                            // „Dzienniki i awarie”: the lines (and the cause over them) inside the body.
                            Screen::Advanced if log_view => {
                                let lines = test_host::bounds(cx, GAME_LOG);
                                assert!(inside(lines, body), "{what}: {lines:?}");
                                if cx.debug_bounds(LOG_CAUSE).is_some() {
                                    let cause = test_host::bounds(cx, LOG_CAUSE);
                                    assert!(inside(cause, body), "{what}: {cause:?}");
                                    assert!(cause.bottom() <= lines.top(), "{what}");
                                }
                            }
                            // Nothing to tune and nothing to offer: one card in the place
                            // of Home's tile, the way back under it, the castle beside it.
                            Screen::Advanced if rows.is_empty() => {
                                assert!(message, "{what}");
                                assert_eq!(focus, ids::BACK, "{what}");
                                let card = test_host::bounds(cx, advanced::MESSAGE);
                                let slot = test_host::bounds(cx, home::CARD_SLOT);
                                let back = of(cx, ids::BACK);
                                assert!(inside(card, body), "{what}: {card:?}");
                                assert!(
                                    near(card.left(), body.left())
                                        && near(card.top(), slot.top())
                                        && near(card.size.width, px(home::HERO_REM * rem)),
                                    "{what}: {card:?}"
                                );
                                // Near what it belongs to: a gap under the card.
                                assert!(
                                    near(back.top() - card.bottom(), px(1.5 * rem))
                                        && near(back.left(), card.left()),
                                    "{what}: {back:?} under {card:?}"
                                );
                                let title = test_host::bounds(cx, widgets::CARD_TITLE);
                                let text = test_host::bounds(cx, widgets::CARD_TEXT);
                                assert!(inside(title, card) && inside(text, card), "{what}");
                                assert!(cx.debug_bounds(home::ART).is_some(), "{what}: no picture");
                                assert!(cx.debug_bounds(advanced::LIST).is_none(), "{what}");
                            }
                            Screen::Advanced => {
                                // The list has the room above the foot; "Wstecz" stands in
                                // the foot, on screen whatever the list shows.
                                let list = test_host::bounds(cx, advanced::LIST);
                                let foot = test_host::bounds(cx, advanced::FOOT);
                                assert!(
                                    inside(list, body) && inside(foot, body),
                                    "{what}: {list:?} {foot:?} in {body:?}"
                                );
                                assert!(list.bottom() <= foot.top(), "{what}");
                                let back = of(cx, ids::BACK);
                                assert!(inside(back, foot), "{what}: {back:?}");
                                // Without settings one message says why, above what is left.
                                assert_eq!(
                                    cx.debug_bounds(advanced::MESSAGE).is_some(),
                                    message,
                                    "{what}"
                                );
                                if message {
                                    let note = test_host::bounds(cx, advanced::MESSAGE);
                                    assert!(inside(note, body), "{what}: {note:?}");
                                    assert!(note.bottom() <= list.top() + px(1.0), "{what}");
                                }
                                // The list runs the width of the frame's grid (its bar's
                                // room included): the header's left edge to the hints' end.
                                assert!(
                                    near(list.left(), body.left())
                                        && near(list.right(), body.right())
                                        && near(list.right(), hints.right()),
                                    "{what}: the list {list:?}, the grid {body:?}"
                                );
                                // A list of one or two rows does not take the screen: its
                                // foot, with the way back, stands right under it.
                                if rows.len() + usize::from(section.is_some()) <= 2 {
                                    assert!(
                                        near(foot.top() - list.bottom(), px(0.5 * rem)),
                                        "{what}: {foot:?} under {list:?}"
                                    );
                                    let last = of(cx, rows[rows.len() - 1].id);
                                    assert!(
                                        (list.bottom() - last.bottom()).abs() <= px(2.0),
                                        "{what}: {list:?} is not its rows ({last:?})"
                                    );
                                }

                                // What the list holds, in order: the rows, and among them
                                // the section that stands for the screen settings while
                                // they cannot be changed (`None` in a pair is the section).
                                let mut items: Vec<Option<usize>> =
                                    (0..rows.len()).map(Some).collect();
                                if let Some((above, _)) = &section {
                                    items.insert(*above, None);
                                }
                                assert_eq!(
                                    items.len(),
                                    advanced::item_count(&showcased(name, lang))
                                );
                                // Whole items only: one is drawn whole inside the list or
                                // not at all, the drawn ones follow each other from the
                                // list's top, and no further one would fit.
                                let all_drawn: Vec<(usize, Option<usize>, Bounds<Pixels>)> =
                                    (items.iter())
                                        .enumerate()
                                        .filter_map(|(at, item)| {
                                            let selector = match item {
                                                Some(i) => leak(widgets::selector(rows[*i].id)),
                                                None => advanced::SECTION,
                                            };
                                            cx.debug_bounds(selector).map(|b| (at, *item, b))
                                        })
                                        .collect();
                                assert!(!all_drawn.is_empty(), "{what}: nothing in the list");
                                for (at, _, b) in &all_drawn {
                                    assert!(
                                        inside(*b, list),
                                        "{what}: item {at} {b:?} is cut by {list:?}"
                                    );
                                }
                                // (While the list does not fit, its top keeps a line for "more
                                // above": the rows, and the bar, start under it.)
                                let rows_top = cx
                                    .debug_bounds(advanced::BAR)
                                    .map_or(list.top(), |bar| bar.top());
                                assert!(near(all_drawn[0].2.top(), rows_top), "{what}");
                                for pair in all_drawn.windows(2) {
                                    assert_eq!(pair[1].0, pair[0].0 + 1, "{what}");
                                    assert!(
                                        near(pair[1].2.top() - pair[0].2.bottom(), px(0.5 * rem)),
                                        "{what}: items {pair:?}"
                                    );
                                }
                                // The section: among the rows, as wide as they are, its
                                // heading on the rows' left edge and on one line, and no
                                // control (it is not a row, and the focus never rests there).
                                if let Some((_, _, b)) =
                                    all_drawn.iter().find(|(_, item, _)| item.is_none())
                                {
                                    let row = drawn_first(&rows, cx);
                                    assert!(
                                        near(b.left(), row.left())
                                            && near(b.size.width, row.size.width),
                                        "{what}: the section {b:?}, a row {row:?}"
                                    );
                                    let title = test_host::bounds(cx, advanced::SECTION_TITLE);
                                    let line = theme::LABEL.size * theme::LABEL.line * rem;
                                    assert!(
                                        (title.size.height.as_f32() - line).abs() < 1.0,
                                        "{what}: the section's heading wraps"
                                    );
                                    assert!(
                                        near(title.left(), row.left() + px(1.5 * rem)),
                                        "{what}: {title:?} against {row:?}"
                                    );
                                    assert_ne!(focused, *b, "{what}");
                                }
                                let whole_list = all_drawn.len() == items.len();
                                let last_item = all_drawn[all_drawn.len() - 1].0;
                                let drawn: Vec<(usize, Bounds<Pixels>)> = (all_drawn.iter())
                                    .filter_map(|(_, item, b)| item.map(|i| (i, *b)))
                                    .collect();
                                assert!(!drawn.is_empty(), "{what}: no row");
                                for (i, b) in &drawn {
                                    assert!(
                                        inside(*b, list),
                                        "{what}: row {i} {b:?} is cut by {list:?}"
                                    );
                                }
                                let (first_drawn, last_drawn) =
                                    (drawn[0].0, drawn[drawn.len() - 1].0);
                                if let Some(i) = rows.iter().position(|row| row.id == focus) {
                                    assert!(
                                        (first_drawn..=last_drawn).contains(&i),
                                        "{what}: the focused row {i} is not shown"
                                    );
                                }
                                // Two borders, the padding, the label's line and one line of
                                // explanation.
                                let one_line = (2.0 * (0.25 + 0.75)
                                    + theme::LABEL.size * theme::LABEL.line
                                    + theme::CAPTION.size * theme::CAPTION.line)
                                    * rem;
                                assert!((one_line - advanced::ROW_HIGH_REM * rem).abs() < 0.01);
                                // (A row with a list of values is taller than one line:
                                // how much room it needs is not known here.)
                                let next_is_list = matches!(
                                    items.get(last_item + 1),
                                    Some(Some(i)) if matches!(
                                        rows[*i].kind,
                                        advanced::Kind::Option {
                                            value: widgets::OptionValue::List(_),
                                            ..
                                        }
                                    )
                                );
                                if last_item + 1 < items.len() && !next_is_list {
                                    let last = all_drawn[all_drawn.len() - 1].2;
                                    let room = list.bottom() - last.bottom();
                                    assert!(
                                        room.as_f32() < 0.5 * rem + one_line,
                                        "{what}: {room:?} left under the last item"
                                    );
                                }
                                // The bar says that the list goes on, and where it stands.
                                let whole = whole_list;
                                assert_eq!(
                                    cx.debug_bounds(advanced::BAR).is_some(),
                                    !whole,
                                    "{what}"
                                );
                                assert_eq!(
                                    cx.debug_bounds(advanced::THUMB).is_some(),
                                    !whole,
                                    "{what}"
                                );
                                if !whole {
                                    let bar = test_host::bounds(cx, advanced::BAR);
                                    let thumb = test_host::bounds(cx, advanced::THUMB);
                                    assert!(inside(bar, list), "{what}: {bar:?}");
                                    assert!(inside(thumb, bar), "{what}: {thumb:?}");
                                    assert!(drawn[0].1.right() < bar.left(), "{what}");
                                    // Under the line kept for "more above".
                                    assert!(near(bar.bottom(), list.bottom()), "{what}");
                                    assert!(bar.top() > list.top(), "{what}: {bar:?}");
                                    assert!(
                                        thumb.size.height < bar.size.height
                                            && thumb.size.height >= px(rem),
                                        "{what}: {thumb:?}"
                                    );
                                    assert_eq!(
                                        near(thumb.top(), bar.top()),
                                        all_drawn[0].0 == 0,
                                        "{what}: {thumb:?}"
                                    );
                                    assert_eq!(
                                        near(thumb.bottom(), bar.bottom()),
                                        last_item + 1 == items.len(),
                                        "{what}: {thumb:?}"
                                    );
                                }
                                // While rows are left out below (and no message stands in
                                // the foot) the foot's right end says so, on the line of
                                // "Wstecz"; rows left out above are said at the list's top.
                                assert_eq!(
                                    cx.debug_bounds(advanced::MORE).is_some(),
                                    last_item + 1 < items.len() && !has_toast,
                                    "{what}"
                                );
                                assert_eq!(
                                    cx.debug_bounds(advanced::MORE_ABOVE).is_some(),
                                    all_drawn[0].0 > 0,
                                    "{what}"
                                );
                                if let Some(up) = cx.debug_bounds(advanced::MORE_ABOVE) {
                                    assert!(inside(up, list), "{what}: {up:?} in {list:?}");
                                    assert!(up.bottom() <= drawn[0].1.top(), "{what}: {up:?}");
                                }
                                if let Some(more) = cx.debug_bounds(advanced::MORE) {
                                    assert!(inside(more, foot), "{what}: {more:?} in {foot:?}");
                                    assert!(back.right() < more.left(), "{what}");
                                    assert!(
                                        (more.center().y - back.center().y).abs() <= px(1.0),
                                        "{what}: {more:?} beside {back:?}"
                                    );
                                }
                                // A message stands in the foot beside "Wstecz": over no row.
                                if has_toast {
                                    let toast = test_host::bounds(cx, TOAST);
                                    assert!(inside(toast, foot), "{what}: {toast:?}");
                                    assert!(back.right() < toast.left(), "{what}");
                                    for (i, b) in &drawn {
                                        assert!(!toast.intersects(b), "{what}: over row {i}");
                                    }
                                }

                                let mut arrows: Option<(Pixels, Pixels)> = None;
                                for (i, b) in drawn {
                                    let row = &rows[i];
                                    let id = row.id;
                                    let first = drawn_first(&rows, cx);
                                    let advanced::Kind::Option { value, restore } = &row.kind
                                    else {
                                        assert!(
                                            near(b.size.height, px(one_line)),
                                            "{what}: {id:?}"
                                        );
                                        continue;
                                    };
                                    assert!(
                                        near(b.size.width, first.size.width)
                                            && near(b.left(), first.left()),
                                        "{what}: {id:?} {b:?} is not {first:?}"
                                    );
                                    // Every row is one height, its explanation on one line;
                                    // only a list of values makes its row taller, and every
                                    // value of it is whole inside the row.
                                    if let widgets::OptionValue::List(items) = value {
                                        assert!(b.size.height > px(one_line), "{what}: {id:?}");
                                        let values = test_host::bounds(cx, part(id, "list"));
                                        assert!(inside(values, b), "{what}: {values:?} in {b:?}");
                                        for n in 0..items.len() {
                                            let item = part(id, leak(format!("item-{n}")));
                                            let item = test_host::bounds(cx, item);
                                            assert!(inside(item, values), "{what}: value {n}");
                                        }
                                    } else {
                                        assert!(
                                            (b.size.height.as_f32() - one_line).abs() < 1.5,
                                            "{what}: {id:?} is {:?}, one line of help is \
                                             {one_line}",
                                            b.size.height
                                        );
                                    }
                                    let pill = cx.debug_bounds(part(id, "restore"));
                                    assert_eq!(pill.is_some(), *restore, "{what}: {id:?}");
                                    let less = cx.debug_bounds(part(id, "less"));
                                    let more = cx.debug_bounds(part(id, "more"));
                                    // Arrows only on a row that can take a step: none on one
                                    // that is unavailable or at both ends.
                                    let steps = matches!(
                                        value,
                                        widgets::OptionValue::Steps { less, more, .. }
                                            if *less || *more
                                    ) && row.text.is_available();
                                    assert_eq!(less.is_some(), steps, "{what}: {id:?}");
                                    assert_eq!(more.is_some(), steps, "{what}: {id:?}");
                                    // The value's column starts where the arrows of the
                                    // stepped rows stand.
                                    let column = b.right()
                                        - px((1.25 + 0.25 + widgets::OPTION_VALUE_REM) * rem);
                                    if let (Some(less), Some(more)) = (less, more) {
                                        let (l, m) =
                                            *arrows.get_or_insert((less.left(), more.left()));
                                        assert!(
                                            near(less.left(), l) && near(more.left(), m),
                                            "{what}: {id:?} arrows at {less:?} {more:?}"
                                        );
                                        assert!(near(less.left(), column), "{what}: {id:?}");
                                        assert!(less.right() < more.left(), "{what}: {id:?}");
                                        assert!(
                                            more.right() <= b.right() && less.left() >= b.left(),
                                            "{what}: {id:?}"
                                        );
                                    }
                                    if let Some(pill) = pill {
                                        assert!(
                                            pill.left() >= b.left()
                                                && pill.top() >= b.top()
                                                && pill.bottom() <= b.bottom()
                                                && pill.right() <= column,
                                            "{what}: {id:?} {pill:?} in {b:?}, value from {column:?}"
                                        );
                                    }
                                }
                            }
                            // The list: every card inside the body, its buttons inside it (the
                            // primary's has no „Ustaw jako główne”), the footer under the last.
                            Screen::Account if accounts > 0 => {
                                let mut last = body.top();
                                for i in 0..accounts {
                                    let row = test_host::bounds(
                                        cx,
                                        leak(format!("{}-{i}", account::ROW)),
                                    );
                                    assert!(inside(row, body), "{what}: row {i} {row:?}");
                                    assert!(row.top() >= last, "{what}: row {i}");
                                    last = row.bottom();
                                    let name = test_host::bounds(
                                        cx,
                                        leak(format!("{}-{i}", account::NAME_ROW)),
                                    );
                                    let one_line = theme::HEADING.size * theme::HEADING.line * rem;
                                    assert!(
                                        (name.size.height.as_f32() - one_line).abs() < 1.0,
                                        "{what}: name {i} wraps"
                                    );
                                    let remove = of(cx, ids::account_remove(i as u32));
                                    assert!(inside(name, row), "{what}: name {i} {name:?}");
                                    // Beside the name, or (no room) on the line under it.
                                    assert!(
                                        name.right() < remove.left()
                                            || name.bottom() <= remove.top(),
                                        "{what}: name {i}"
                                    );
                                    assert!(inside(remove, row), "{what}: {remove:?} in {row:?}");
                                    if i > 0 {
                                        let primary = of(cx, ids::account_primary(i as u32));
                                        assert!(inside(primary, row), "{what}: {primary:?}");
                                        assert!(primary.right() < remove.left(), "{what}");
                                    }
                                }
                                let add = of(cx, ids::ACCOUNT_ADD);
                                let back = of(cx, ids::BACK);
                                assert!(inside(back, body), "{what}: {back:?}");
                                assert!(last < add.top(), "{what}");
                                assert!(near(add.top(), back.top()), "{what}");
                                // „Wstecz” first on the row (review item 18).
                                assert!(back.right() < add.left(), "{what}");
                            }
                            Screen::Account => {
                                let panel = test_host::bounds(cx, account::PANEL);
                                assert!(inside(panel, body), "{what}: {panel:?}");
                                assert_eq!(accounts.max(1), 1);
                                let name = test_host::bounds(cx, account::NAME);
                                assert!(inside(name, panel), "{what}: {name:?}");
                                let one_line = theme::HEADING.size * theme::HEADING.line * rem;
                                assert!(
                                    (name.size.height.as_f32() - one_line).abs() < 1.0,
                                    "{what}: the name wraps"
                                );
                                // The card's buttons stand under it, side by side, as Home's.
                                let action = of(cx, ids::ACCOUNT_ACTION);
                                let back = of(cx, ids::BACK);
                                assert!(inside(back, body), "{what}: {back:?}");
                                assert!(panel.bottom() < action.top(), "{what}");
                                assert!(near(action.top(), back.top()), "{what}");
                                assert!(back.right() < action.left(), "{what}");
                            }
                            // The update messages over Home: their answers are checked above with every
                            // message's.
                            Screen::Home if state_is_update_modal => {}
                            // Aktualizacje: its rows, the status line and the buttons, all in the body.
                            Screen::Updates => {
                                for id in update_rows.iter().copied() {
                                    let b = of(cx, id);
                                    assert!(inside(b, body), "{what}: {id:?} {b:?}");
                                }
                                let status = test_host::bounds(cx, UPDATE_STATUS);
                                assert!(inside(status, body), "{what}: status {status:?}");
                            }
                            Screen::About => {
                                let parts = [
                                    about::LOGO,
                                    about::VERSION,
                                    about::AUTHOR,
                                    about::LICENCES,
                                    about::DISCLAIMER,
                                ];
                                let site = test_host::bounds(cx, about::SITE);
                                assert!(inside(site, body), "{what}: {site:?}");
                                // On the frame's grid: flush with the body's right edge.
                                assert!(near(site.right(), body.right()), "{what}: {site:?}");
                                let mut last = body.top();
                                for selector in parts {
                                    let b = test_host::bounds(cx, selector);
                                    assert!(inside(b, body), "{what}: {selector} {b:?}");
                                    assert!(b.top() >= last, "{what}: {selector} overlaps");
                                    assert!(b.right() < site.left(), "{what}: {selector}");
                                    last = b.bottom();
                                }
                                let back = of(cx, ids::BACK);
                                assert!(back.top() >= last, "{what}");
                                // The code: whole device pixels, never under 4 px a module.
                                let matrix = about::site_qr().expect("the address encodes");
                                let code = test_host::bounds(cx, qr::QR);
                                let module = qr::module_px(viewport, scale, matrix.width);
                                assert!(module >= px(qr::MIN_MODULE), "{what}: {module:?}");
                                let device = module.as_f32() * scale;
                                assert!((device - device.round()).abs() < 1e-3, "{what}");
                                let side = qr::side(matrix.width, module);
                                assert!(
                                    near(code.size.width, side) && near(code.size.height, side),
                                    "{what}: {code:?}, not a square of {side:?}"
                                );
                                assert!(inside(code, site), "{what}: {code:?}");
                            }
                            // Sterowanie padem's showcase states: the picture in the body (every view is
                            // checked in `the_pad_controls_page_fits_every_screen`).
                            Screen::Library(crate::library::Page::PadControls) => {
                                let b = test_host::bounds(cx, pad_ui::PAD_PICTURE);
                                assert!(inside(b, body), "{what}: {b:?}");
                            }
                            // „Opcje uruchamiania” and „Zrzuty ekranu” (from Zaawansowane): the focused row in the body
                            // (above); the picture shown big, when one is, too.
                            Screen::Library(
                                crate::library::Page::LaunchOpts
                                | crate::library::Page::Screenshots,
                            ) => {}
                            // Home's Profil tab (its focused row is in the body, above).
                            Screen::Home if name.starts_with("profile-") => {}
                            // Diagnostyka (its saved report's „Otwórz folder”:
                            // `a_saved_reports_folder_button_stands_in_the_column`).
                            Screen::Diagnostics => {}
                            other => panic!("{what}: on {other:?}"),
                        }
                        // Hundreds of windows are drawn here; each is closed when it has been
                        // looked at, or every later draw would lay them all out again.
                        cx.update(|window, _| window.remove_window());
                        cx.run_until_parked();
                    }
                }
            }
        });
    }

    /// The list of Zaawansowane is longer than the screen: the focused row is whole in view
    /// all the way down and all the way up again.
    #[test]
    fn zaawansowane_scrolls_with_the_focus() {
        test_host::run(|cx| {
            for (w, h, scale) in SIZES {
                let state = showcased("advanced-heap", Lang::Pl);
                let rows: Vec<FocusId> = state.focus.top().rows().concat();
                let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                let walk: Vec<(&str, FocusId)> = (rows.iter().skip(1).map(|id| ("down", *id)))
                    .chain(rows.iter().rev().skip(1).map(|id| ("up", *id)))
                    .collect();
                let mut shown = whole_rows(cx, "at the start");
                for (key, id) in walk {
                    cx.simulate_keystrokes(key);
                    // One frame: the list is right in the frame that shows the new focus.
                    draw(cx);
                    assert_eq!(at(&shell, cx), (Screen::Advanced, id));
                    let what = format!("{w}×{h}@{scale} {key} to {id:?}");
                    let body = test_host::bounds(cx, chrome::BODY);
                    let row = test_host::bounds(cx, leak(widgets::selector(id)));
                    assert!(inside(row, body), "{what}: {row:?} outside {body:?}");
                    let now = whole_rows(cx, &what);
                    if id != ids::BACK {
                        assert!(now.contains(&id), "{what}: not among {now:?}");
                    }
                    // The list moves only when the focused row would leave it, and then no
                    // further than brings that row in: to its foot on the way down, to its
                    // top on the way up. On "Wstecz", under it, the list shows its end (the
                    // rows that only show a value take no focus: this is how they are seen).
                    if id == ids::BACK {
                        assert_eq!(now.last(), Some(&ids::ADV_VERSION), "{what}: {now:?}");
                    } else if shown.contains(&id) {
                        assert_eq!(now, shown, "{what}: the list moved");
                    } else if key == "down" {
                        assert_eq!(now.last(), Some(&id), "{what}: {now:?}");
                    } else {
                        assert_eq!(now.first(), Some(&id), "{what}: {now:?}");
                    }
                    shown = now;
                }
            }
        });
    }

    /// The mouse wheel over the list moves it by a whole row, and the list stays there: it
    /// does not jump back to the row that was focused. (The row that came under the pointer
    /// takes the focus, as everything under the pointer does.) Keys then go on from there.
    #[test]
    fn the_wheel_moves_zaawansowane_by_whole_rows() {
        test_host::run(|cx| {
            let state = showcased("advanced-heap", Lang::Pl);
            let (shell, cx, _) = show(cx, state, size(px(1920.), px(1080.)), 1.0);
            let before = whole_rows(cx, "before");
            let over_the_list = test_host::bounds(cx, advanced::LIST).center();
            cx.simulate_event(ScrollEvent {
                position: over_the_list,
                delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -1.0)),
                ..ScrollEvent::default()
            });
            cx.run_until_parked();
            draw(cx);
            let after = whole_rows(cx, "after one notch");
            assert_eq!(after.len(), before.len());
            assert_eq!(after[0], before[1], "one row down");
            assert!(!after.contains(&ids::ADV_HEAP), "the first row has left");
            let (screen, focus) = at(&shell, cx);
            assert_eq!(screen, Screen::Advanced);
            assert!(after.contains(&focus), "{focus:?} is not among {after:?}");
            cx.simulate_keystrokes("down");
            draw(cx);
            let (_, focus) = at(&shell, cx);
            let then = whole_rows(cx, "after a key");
            assert!(then.contains(&focus), "{focus:?} is not among {then:?}");
        });
    }

    /// A list is scrolled no further than its focused row needs, whatever sizes the window
    /// went through before (it opens at one size and is given another, as on Wayland): with
    /// the second row focused the first is on screen too.
    #[test]
    fn a_list_starts_from_its_top_after_a_change_of_size() {
        test_host::run(|cx| {
            for (w, h, scale) in LOGIN_SIZES {
                let state = showcased("advanced-gamemode", Lang::Pl);
                let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                assert_eq!(at(&shell, cx), (Screen::Advanced, ids::ADV_GAMEMODE));
                let body = test_host::bounds(cx, chrome::BODY);
                for id in [ids::ADV_HEAP, ids::ADV_GAMEMODE] {
                    let row = test_host::bounds(cx, leak(widgets::selector(id)));
                    assert!(
                        inside(row, body),
                        "{w}×{h}@{scale}: {id:?} {row:?} outside {body:?}"
                    );
                }
                // The first row is the first drawn: nothing is said to be above it.
                let first = |cx: &mut VisualTestContext| {
                    let body = test_host::bounds(cx, chrome::BODY);
                    let heap = test_host::bounds(cx, leak(widgets::selector(ids::ADV_HEAP)));
                    cx.debug_bounds(advanced::MORE_ABOVE).is_none()
                        && heap.top() >= body.top()
                        && heap.top() - body.top() < heap.size.height
                };
                assert!(first(cx), "{w}×{h}@{scale}");
                // And a smaller window after a larger one.
                cx.simulate_resize(size(px(w * 0.8), px(h * 0.8)));
                cx.run_until_parked();
                draw(cx);
                draw(cx);
                assert!(first(cx), "{w}×{h}@{scale}, then smaller");
            }
        });
    }

    /// The mouse on a tuning row: the arrows step, "Przywróć domyślne" restores, and a click
    /// anywhere else on the row only focuses it (a stray click resets nothing). A row that
    /// cannot be changed here takes no click at all.
    #[test]
    fn the_mouse_on_a_tuning_row_changes_only_what_it_points_at() {
        test_host::run(|cx| {
            let viewport = size(px(1920.), px(1080.));
            let (shell, cx, rig) = show(cx, showcased("advanced-heap", Lang::Pl), viewport, 1.0);
            let tuning = |cx: &mut VisualTestContext| {
                shell.read_with(cx, |s, _| s.state.tuning.clone().expect("a draft"))
            };
            let click = |cx: &mut VisualTestContext, selector: &'static str| {
                draw(cx);
                let at = test_host::bounds(cx, selector).center();
                cx.simulate_click(at, Modifiers::none());
                cx.run_until_parked();
            };
            let start = tuning(cx);
            assert_eq!(
                start.java_heap_mb, None,
                "the showcase's memory is at its default"
            );

            // The row itself: focused, nothing changed.
            click(cx, leak(widgets::selector(ids::ADV_GAMEMODE)));
            assert_eq!(at(&shell, cx), (Screen::Advanced, ids::ADV_GAMEMODE));
            assert_eq!(tuning(cx), start);

            // Its arrows step.
            click(cx, part(ids::ADV_HEAP, "more"));
            assert_eq!(at(&shell, cx).1, ids::ADV_HEAP);
            assert_eq!(tuning(cx).java_heap_mb, Some(8704));
            click(cx, part(ids::ADV_HEAP, "less"));
            assert_eq!(tuning(cx).java_heap_mb, Some(8192));
            click(cx, part(ids::ADV_GAMEMODE, "more"));
            assert_eq!(tuning(cx).gamemode, pgl_core::GameModePref::Off);

            // "Przywróć domyślne" restores its own row; then it is gone.
            click(cx, part(ids::ADV_HEAP, "restore"));
            let restored = tuning(cx);
            assert_eq!(restored.java_heap_mb, None);
            assert_eq!(
                restored.gamemode,
                pgl_core::GameModePref::Off,
                "no other row was touched"
            );
            draw(cx);
            assert!(cx.debug_bounds(part(ids::ADV_HEAP, "restore")).is_none());
            assert!(
                cx.debug_bounds(part(ids::ADV_GAMEMODE, "restore"))
                    .is_some()
            );

            // The hint bar names what A does there, and only while it does something.
            let accept = |cx: &mut VisualTestContext| {
                shell.read_with(cx, |s, _| {
                    s.hints(s.state.screen())
                        .into_iter()
                        .find(|(input, _)| *input == NavInput::Accept)
                        .map(|(_, label)| label)
                })
            };
            assert_eq!(accept(cx), None, "the memory is at its default");
            // Left and Right are promised on a row that has steps.
            let hints = shell.read_with(cx, |s, _| s.hints(s.state.screen()));
            assert_eq!(
                hints,
                [
                    (NavInput::Move(Dir::Left), Str::Change),
                    (NavInput::Back, Str::Back)
                ]
            );
            cx.simulate_keystrokes("right");
            assert_eq!(accept(cx), Some(Str::RestoreDefault));
            cx.simulate_keystrokes("enter");
            assert_eq!(tuning(cx), restored);
            assert_eq!(accept(cx), None);

            // Leaving saves what was changed, once.
            cx.simulate_keystrokes("escape");
            let saves: Vec<Cmd> = (rig.fake.sent.borrow().iter())
                .filter(|cmd| matches!(cmd, Cmd::SaveInstance(_)))
                .cloned()
                .collect();
            assert_eq!(
                saves,
                [Cmd::SaveInstance(
                    restored.apply(&settings::showcase_config())
                )]
            );

            // Steam's gaming mode: no screen settings and no section in their place; the row after the memory is
            // the next one.
            let state = showcased("advanced-gaming-mode", Lang::Pl);
            let (shell, cx, _) = show(cx, state, viewport, 1.0);
            draw(cx);
            assert!(cx.debug_bounds(advanced::SECTION).is_none());
            assert_eq!(at(&shell, cx), (Screen::Advanced, ids::ADV_HEAP));
            cx.simulate_keystrokes("down");
            assert_eq!(at(&shell, cx).1, ids::ADV_GAMEMODE);
        });
    }

    /// SIGTERM's way out (final review I2): the signal thread's ask makes the shell hand
    /// Zaawansowane's change to the backend, then it is answered; the window's close from
    /// that screen saves the same before it quits.
    #[gpui::test]
    fn a_signal_or_the_close_saves_what_advanced_holds(cx: &mut TestAppContext) {
        let saves = |rig: &Rig| -> usize {
            (rig.fake.sent.borrow().iter())
                .filter(|cmd| matches!(cmd, Cmd::SaveInstance(_)))
                .count()
        };
        let (shell, cx, rig) = open(cx, showcased("advanced-heap", Lang::Pl));
        assert_eq!(at(&shell, cx).0, Screen::Advanced);
        let tuning =
            |cx: &mut VisualTestContext| shell.read_with(cx, |s, _| s.state.tuning.clone());
        let before = tuning(cx);
        cx.simulate_keystrokes("right");
        assert_ne!(tuning(cx), before, "a change to save");
        let (ask, asks) = async_channel::bounded(1);
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.drain_terminations(asks, window, cx));
        });
        let (done, answered) = std::sync::mpsc::sync_channel(1);
        ask.send_blocking(done).unwrap();
        cx.run_until_parked();
        assert!(answered.try_recv().is_ok(), "the signal thread is answered");
        assert_eq!(saves(&rig), 1);
        assert_eq!(
            rig.shutdowns.load(Ordering::SeqCst),
            0,
            "the signal shuts down"
        );

        let (shell, cx, rig) = open(cx, showcased("advanced-heap", Lang::Pl));
        cx.simulate_keystrokes("right");
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.close_requested(window, cx)));
        cx.run_until_parked();
        assert_eq!(saves(&rig), 1);
        assert_eq!(rig.shutdowns.load(Ordering::SeqCst), 1);
    }

    /// The quit item closes the launcher cleanly (the backend is shut down first, off the UI
    /// thread, as for a signal); while a game runs it says „Najpierw zamknij grę.” and quits
    /// nothing. B on Home never quits.
    #[gpui::test]
    fn the_quit_item_quits_cleanly_and_never_during_a_game(cx: &mut TestAppContext) {
        let (shell, cx, rig) = open(cx, signed_in());
        cx.simulate_keystrokes("down right right");
        assert_eq!(at(&shell, cx), (Screen::Home, ids::QUIT));
        cx.simulate_keystrokes("escape backspace");
        cx.run_until_parked();
        assert_eq!(
            rig.shutdowns.load(Ordering::SeqCst),
            0,
            "B on Home never quits"
        );

        // The backend says a game runs (the state has not heard of it yet).
        rig.fake.running.set(true);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(rig.shutdowns.load(Ordering::SeqCst), 0);
        assert!(!shell.read_with(cx, |s, _| s.closing));
        assert_eq!(
            shell.read_with(cx, |s, _| s.state.toast.clone()).as_deref(),
            Some("Najpierw zamknij grę.")
        );

        rig.fake.running.set(false);
        cx.simulate_keystrokes("enter enter");
        cx.run_until_parked();
        assert_eq!(rig.shutdowns.load(Ordering::SeqCst), 1, "one shutdown");
        assert!(shell.read_with(cx, |s, _| s.closing));

        // The same item in the settings.
        let (shell, cx, rig) = open(cx, signed_in());
        cx.simulate_keystrokes("down right enter");
        assert_eq!(at(&shell, cx).0, Screen::Settings);
        // Down past the five rows (Diagnostyka and Aktualizacje share one) and the support switches' row, then
        // Right to the quit item.
        cx.simulate_keystrokes("down down down down down down right right");
        assert_eq!(at(&shell, cx), (Screen::Settings, ids::QUIT));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(rig.shutdowns.load(Ordering::SeqCst), 1);
    }

    /// Changing the language draws the whole screen in the other language at the next frame
    /// (the header's badge, the name of every row, the hint bar and the footer, each as wide
    /// as its text, are then exactly where a launcher opened in English has them, and none
    /// is as wide as the Polish one was) and asks the backend to save it.
    #[test]
    fn language_toggle_rerenders_and_saves() {
        test_host::run(|cx| {
            let viewport = size(px(1280.), px(720.));
            let rows = [
                ids::OPEN_ACCOUNT,
                ids::LANGUAGE,
                ids::OPEN_STEAM,
                ids::OPEN_ADVANCED,
                ids::OPEN_DIAGNOSTICS,
                ids::OPEN_UPDATES,
            ];
            // Parts as wide as their text, from every region of the screen.
            let parts: Vec<&'static str> = [chrome::BADGE, chrome::HINTS, chrome::FOOTER]
                .into_iter()
                .chain(rows.map(|id| part(id, "label")))
                .collect();
            let measure = |cx: &mut VisualTestContext| -> Vec<Bounds<Pixels>> {
                draw(cx);
                (parts.iter().map(|part| test_host::bounds(cx, part))).collect()
            };
            // The same screen opened in English, the language row focused.
            let mut state = state_on(Screen::Settings, Lang::En, false);
            state.update(Msg::Nav(NavInput::Move(Dir::Down)));
            let (_, cx, _) = show(cx, state, viewport, 1.0);
            let english = measure(cx);

            let state = state_on(Screen::Settings, Lang::Pl, false);
            let (shell, cx, rig) = show(cx, state, viewport, 1.0);
            cx.simulate_keystrokes("down");
            let polish = measure(cx);
            for ((part, pl), en) in parts.iter().zip(&polish).zip(&english) {
                assert_ne!(
                    pl.size.width, en.size.width,
                    "{part} is as wide in both languages: it would prove nothing"
                );
            }

            cx.simulate_keystrokes("right");
            assert_eq!(at(&shell, cx), (Screen::Settings, ids::LANGUAGE));
            assert_eq!(shell.read_with(cx, |s, _| s.state.lang), Lang::En);
            let after = measure(cx);
            for ((part, now), en) in parts.iter().zip(&after).zip(&english) {
                assert_eq!(now, en, "{part} is not as in a launcher opened in English");
            }
            let saved = AppSettings {
                lang: Lang::En,
                ..AppSettings::default()
            };
            assert_eq!(
                rig.fake.sent.borrow().last(),
                Some(&Cmd::SaveSettings(saved))
            );
        });
    }
}
