//! The installer's and the uninstaller's window, in the launcher's look: the castle and the PLAYERGENCY lettering at
//! the top, the launcher's type scale, buttons and toggles, the author's footer. Mouse, Tab/arrows, Enter and Esc.
//! The work runs on a thread of its own and reports its steps here.

use std::path::PathBuf;

use gpui::{
    App, AppContext as _, Bounds, ClickEvent, Context, FocusHandle, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, PathPromptOptions, Render,
    StatefulInteractiveElement as _, Styled as _, TitlebarOptions, Window, WindowBounds,
    WindowOptions, actions, div, img, linear_color_stop, linear_gradient, px, rgb, rgba, size,
};

use super::engine::{Removed, Step};
use super::plan::{self, Action};
use super::run::{Job, Outcome, SetupCtx, UninstCtx};
use crate::focus::FocusId;
use crate::i18n::{Lang, Str, fill, t};
use crate::theme::{self, TextStyleExt as _, space};
use crate::ui::{brand, widgets};

actions!(setup, [NextItem, PrevItem, Activate, Cancel]);

const KEY_CONTEXT: &str = "Setup";
/// The window, in logical pixels; the layout is on a 60×37.5 rem canvas (one rem 16 px here).
pub const WINDOW: (f32, f32) = (960., 600.);
const CANVAS_REM: (f32, f32) = (60., 37.5);
/// The castle band's height, in rem.
const BAND_REM: f32 = 10.;
/// How long "Zamknij launcher i kontynuuj" waits for the launcher to quit (it shuts its backend down first).
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

pub fn bind_keys(cx: &mut App) {
    let ctx = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("tab", NextItem, ctx),
        KeyBinding::new("right", NextItem, ctx),
        KeyBinding::new("down", NextItem, ctx),
        KeyBinding::new("shift-tab", PrevItem, ctx),
        KeyBinding::new("left", PrevItem, ctx),
        KeyBinding::new("up", PrevItem, ctx),
        KeyBinding::new("enter", Activate, ctx),
        KeyBinding::new("space", Activate, ctx),
        KeyBinding::new("escape", Cancel, ctx),
    ]);
}

/// Which program this window is.
pub enum Kind {
    Setup(SetupCtx),
    Uninstall(UninstCtx),
}

/// The screens.
#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    Welcome,
    Where,
    Working,
    Done,
    /// The launcher holds its data folder: close it first (`refused`: it was asked and did not close).
    Running {
        refused: bool,
    },
    /// The launcher was asked to close; waiting for its data folder.
    Closing,
    Failed(String),
    UninstConfirm,
    UninstWorking,
    UninstDone(Removed),
    UninstFailed(String),
}

/// What a button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Do {
    Next,
    Back,
    Cancel,
    Install,
    Change,
    DefaultPlace,
    Desktop,
    Keep,
    Launch,
    Close,
    Retry,
    Uninstall,
    /// Asks the running launcher to close, then goes on.
    CloseLauncher,
    /// Back to "where" for another folder.
    OtherFolder,
}

pub struct SetupView {
    kind: Kind,
    screen: Screen,
    /// The screen to go back to from Running (Retry).
    before_running: Screen,
    focus_handle: FocusHandle,
    focused: usize,
    desktop: bool,
    keep_data: bool,
    step: Step,
    fraction: f32,
    /// A preview (`--preview`): nothing is done, every button closes.
    preview: bool,
}

/// Opens the window and runs until it closes.
pub fn run(kind: Kind, screen: Screen, preview: bool, progress: Option<(Step, f32)>) {
    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx| {
            if let Err(e) = theme::load_fonts(cx) {
                eprintln!("fonts: {e}");
            }
            cx.set_app_identity(plan::APP_USER_MODEL_ID, plan::PRODUCT);
            bind_keys(cx);
            let title = match &kind {
                Kind::Setup(c) => t(c.lang, Str::SetupWindowTitle),
                Kind::Uninstall(c) => t(c.lang, Str::UninstWindowTitle),
            };
            let bounds = Bounds::centered(None, size(px(WINDOW.0), px(WINDOW.1)), cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some(title.into()),
                        ..Default::default()
                    }),
                    is_resizable: false,
                    app_id: Some(plan::APP_USER_MODEL_ID.into()),
                    ..Default::default()
                },
                move |window, cx| {
                    cx.new(|cx| {
                        let focus_handle = cx.focus_handle();
                        window.focus(&focus_handle, cx);
                        let desktop = match &kind {
                            Kind::Setup(c) => c.desktop.unwrap_or(true),
                            Kind::Uninstall(_) => true,
                        };
                        let (step, fraction) = progress.unwrap_or((Step::Files, 0.0));
                        let mut view = SetupView {
                            kind,
                            before_running: screen.clone(),
                            screen,
                            focus_handle,
                            focused: 0,
                            desktop,
                            keep_data: true,
                            step,
                            fraction,
                            preview,
                        };
                        // The primary action (last) has the focus, as on every later screen.
                        view.focused = view.items().len().saturating_sub(1);
                        view
                    })
                },
            );
            if let Err(e) = opened {
                eprintln!("setup: window: {e:#}");
                cx.quit();
            }
            cx.activate(true);
        });
}

impl SetupView {
    fn lang(&self) -> Lang {
        match &self.kind {
            Kind::Setup(c) => c.lang,
            Kind::Uninstall(c) => c.lang,
        }
    }

    fn setup(&self) -> Option<&SetupCtx> {
        match &self.kind {
            Kind::Setup(c) => Some(c),
            Kind::Uninstall(_) => None,
        }
    }

    /// The screen's buttons, in focus order, the primary one last.
    fn items(&self) -> Vec<(Do, Str)> {
        let action = self.setup().map(|c| c.action.clone());
        match &self.screen {
            Screen::Welcome => match action {
                Some(Action::Install) => {
                    vec![(Do::Cancel, Str::SetupCancel), (Do::Next, Str::SetupNext)]
                }
                Some(Action::Upgrade { .. }) => {
                    vec![
                        (Do::Cancel, Str::SetupCancel),
                        (Do::Install, Str::SetupUpdate),
                    ]
                }
                Some(Action::Repair) => vec![
                    (Do::Cancel, Str::SetupCancel),
                    (Do::Install, Str::SetupRepair),
                ],
                Some(Action::Newer { .. }) | None => vec![(Do::Close, Str::SetupClose)],
            },
            Screen::Where => vec![
                (Do::Change, Str::SetupChange),
                (Do::DefaultPlace, Str::SetupDefaultPlace),
                (Do::Desktop, Str::SetupDesktop),
                (Do::Back, Str::SetupBack),
                (Do::Install, Str::SetupInstall),
            ],
            Screen::Working | Screen::UninstWorking => vec![],
            Screen::Done => vec![(Do::Close, Str::SetupClose), (Do::Launch, Str::SetupLaunch)],
            // The close button also goes on at once when the player closed the launcher meanwhile.
            Screen::Running { .. } => vec![
                (Do::Cancel, Str::SetupCancel),
                (Do::CloseLauncher, Str::SetupCloseLauncher),
            ],
            Screen::Closing => vec![],
            // A failure always offers the next step: another try, and for a folder Windows refused or a full disk
            // another folder.
            Screen::Failed(e) => {
                let mut v = vec![(Do::Close, Str::SetupClose)];
                // Only a fresh install chose its folder (an update or a repair stays where the entry points).
                if matches!(action, Some(Action::Install))
                    && matches!(
                        plan::fail_cause(e),
                        plan::FailCause::Denied | plan::FailCause::DiskFull
                    )
                {
                    v.push((Do::OtherFolder, Str::SetupOtherFolder));
                }
                v.push((Do::Retry, Str::SetupRetry));
                v
            }
            Screen::UninstFailed(_) => {
                vec![(Do::Close, Str::SetupClose), (Do::Retry, Str::SetupRetry)]
            }
            Screen::UninstDone(_) => vec![(Do::Close, Str::SetupClose)],
            Screen::UninstConfirm => vec![
                (Do::Keep, Str::UninstKeep),
                (Do::Cancel, Str::SetupCancel),
                (Do::Uninstall, Str::UninstButton),
            ],
        }
    }

    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        // The primary action (last) has the focus on a new screen.
        self.focused = self.items().len().saturating_sub(1);
    }

    fn press(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview {
            cx.quit();
            return;
        }
        match what {
            Do::Next => self.show(Screen::Where),
            Do::Back => self.show(Screen::Welcome),
            Do::Cancel | Do::Close => {
                if matches!(self.screen, Screen::Running { .. }) {
                    let back = self.before_running.clone();
                    self.show(back);
                    if matches!(self.screen, Screen::Welcome | Screen::UninstConfirm) {
                        cx.notify();
                        return;
                    }
                }
                cx.quit();
            }
            Do::Desktop => self.desktop = !self.desktop,
            Do::Keep => self.keep_data = !self.keep_data,
            Do::DefaultPlace => {
                if let Kind::Setup(c) = &mut self.kind {
                    c.places.dir = c.default_dir.clone();
                }
            }
            Do::Change => self.pick_folder(window, cx),
            Do::Install | Do::Retry if self.setup().is_some() => self.start(window, cx),
            Do::Uninstall | Do::Retry => self.start(window, cx),
            Do::Install => {}
            Do::CloseLauncher => self.close_launcher(window, cx),
            Do::OtherFolder => self.show(Screen::Where),
            Do::Launch => {
                if let Some(c) = self.setup()
                    && let Err(e) = super::run::launch(&c.places.dir.join(plan::EXE))
                {
                    super::run::log(&format!("launch: {e}"));
                }
                cx.quit();
            }
        }
        cx.notify();
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang();
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t(lang, Str::SetupPickFolder).into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = answer.await
                && let Some(picked) = paths.into_iter().next()
            {
                let _ = this.update(cx, |view, cx| {
                    if let Kind::Setup(c) = &mut view.kind {
                        c.places.dir = plan::chosen_dir(&picked);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Starts the work: refuses while the launcher runs, else a thread does the job and reports here.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if super::run::launcher_running() {
            if !matches!(self.screen, Screen::Running { .. } | Screen::Closing) {
                self.before_running = self.screen.clone();
            }
            let refused = self.screen == Screen::Closing;
            self.show(Screen::Running { refused });
            return;
        }
        let job = match &self.kind {
            Kind::Setup(c) => Job::Install(c.job(Some(self.desktop))),
            Kind::Uninstall(c) => Job::Uninstall(c.clone(), !self.keep_data),
        };
        let uninstall = matches!(job, Job::Uninstall(..));
        self.step = if uninstall {
            Step::RemoveProgram
        } else {
            Step::Files
        };
        self.fraction = 0.0;
        self.show(if uninstall {
            Screen::UninstWorking
        } else {
            Screen::Working
        });
        let (tx, rx) = async_channel::unbounded::<Msg>();
        std::thread::spawn(move || {
            let ptx = tx.clone();
            let result = super::run::do_job(job, &mut |s, f| {
                let _ = ptx.send_blocking(Msg::Progress(s, f));
            });
            let _ = tx.send_blocking(Msg::Finished(result));
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let fed = this.update(cx, |view, cx| {
                    view.on_msg(msg);
                    cx.notify();
                });
                if fed.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Progress(step, fraction) => {
                self.step = step;
                self.fraction = fraction;
            }
            Msg::Finished(Ok(Outcome::Installed)) => self.show(Screen::Done),
            Msg::Finished(Ok(Outcome::Removed(r))) => self.show(Screen::UninstDone(r)),
            Msg::Finished(Err(e)) => {
                super::run::log(&format!("failed: {e}"));
                let failed = if self.setup().is_some() {
                    Screen::Failed(e)
                } else {
                    Screen::UninstFailed(e)
                };
                self.show(failed);
            }
        }
    }

    /// "Zamknij launcher i kontynuuj": asks the launcher to close (never forced), waits for its data folder up to
    /// [`CLOSE_WAIT`], then starts the work; a launcher that stays (a game runs) brings the running screen back with
    /// the reason.
    fn close_launcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Screen::Closing);
        let (tx, rx) = async_channel::bounded::<bool>(1);
        std::thread::spawn(move || {
            if let Err(e) = super::sys::close_launcher() {
                super::run::log(&format!("close the launcher: {e}"));
            }
            let until = std::time::Instant::now() + CLOSE_WAIT;
            let mut free = !super::run::launcher_running();
            while !free && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(250));
                free = !super::run::launcher_running();
            }
            super::run::log(&format!("close the launcher: closed {free}"));
            let _ = tx.send_blocking(free);
        });
        cx.spawn_in(window, async move |this, cx| {
            if rx.recv().await.is_ok() {
                let _ = this.update_in(cx, |view, window, cx| {
                    // `start` goes on when the folder is free, or shows the running screen with the reason.
                    view.start(window, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn move_focus(&mut self, by: isize) {
        let n = self.items().len();
        if n > 0 {
            self.focused = (self.focused as isize + by).rem_euclid(n as isize) as usize;
        }
    }
}

enum Msg {
    Progress(Step, f32),
    Finished(Result<Outcome, String>),
}

/// Step i of n on the setup's path (no step line on the uninstaller's).
fn step_of(screen: &Screen, action: &Action) -> Option<(usize, usize)> {
    let short = !matches!(action, Action::Install);
    let n = if short { 2 } else { 3 };
    match screen {
        Screen::Welcome if matches!(action, Action::Newer { .. }) => None,
        Screen::Welcome => Some((1, n)),
        Screen::Where => Some((2, 3)),
        Screen::Working => Some((n, n)),
        _ => None,
    }
}

/// `s` with its middle replaced by an ellipsis when longer than `max` characters, so a path keeps its last folder
/// (the product's) in sight.
fn middle_ellipsis(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        return s.to_string();
    }
    let tail = max * 2 / 3;
    let head = max - tail - 1;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

/// A path that wraps at its separators: a zero-width space after each one. Without it the line breaker finds no break
/// in a long Windows path but the one after `C:`, leaving the drive alone on the first line (seen on Windows).
fn breakable_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        out.push(c);
        if c == '\\' || c == '/' {
            out.push('\u{200B}');
        }
    }
    out
}

fn text(style: theme::TextStyle, colour: u32, s: impl Into<gpui::SharedString>) -> gpui::Div {
    div().text(style).text_color(rgb(colour)).child(s.into())
}

impl SetupView {
    fn band(&self, window: &Window) -> gpui::Div {
        let scale_factor = window.scale_factor().max(0.5);
        let band_px = BAND_REM * window.rem_size().as_f32() * scale_factor;
        let width_px = window.viewport_size().width.as_f32() * scale_factor;
        let (cw, ch) = brand::CASTLE_SIZE;
        // A whole number of device pixels per picture pixel, enough to fill the band's width and height.
        let by = ((width_px / cw as f32).max(band_px / ch as f32))
            .ceil()
            .max(1.0) as u32;
        let art = brand::castle(by).map(|image| {
            img(image)
                .absolute()
                .right_0()
                .bottom_0()
                .w(px(cw as f32 * by as f32 / scale_factor))
                .h(px(ch as f32 * by as f32 / scale_factor))
        });
        let clear = rgba(theme::BG << 8);
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(gpui::rems(BAND_REM))
            .overflow_hidden()
            .bg(rgb(theme::BG))
            .children(art)
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(clear, 0.35),
                linear_color_stop(rgb(theme::BG), 1.),
            )))
            .child(
                div()
                    .absolute()
                    .left(space(12))
                    .bottom(space(2))
                    .flex()
                    .items_center()
                    .gap(space(3))
                    .child(brand::logo_mark(space(10)))
                    .child(brand::logo_text(space(6)))
                    .child(text(theme::HEADING, theme::MUTED, brand::PRODUCT_WORD)),
            )
    }

    fn button(
        &self,
        index: usize,
        what: Do,
        label: Str,
        primary: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let lang = self.lang();
        let focused = index == self.focused;
        let b = widgets::button(FocusId::at("setup", index as u32), focused, t(lang, label));
        let b = if primary && !focused {
            b.border_color(rgb(theme::BRAND)).bg(rgb(theme::PRIMARY))
        } else {
            b
        };
        b.on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            view.focused = index;
            view.press(what, window, cx);
        }))
        .into_any_element()
    }

    fn toggle(
        &self,
        index: usize,
        what: Do,
        label: Str,
        help: Str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let lang = self.lang();
        let state = t(lang, if on { Str::On } else { Str::Off });
        widgets::toggle(
            FocusId::at("setup", index as u32),
            index == self.focused,
            widgets::RowText::new(t(lang, label)).help(t(lang, help)),
            on,
            state,
        )
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            view.focused = index;
            view.press(what, window, cx);
        }))
        .into_any_element()
    }

    /// The screen's title, its text, and what it shows between them and the buttons.
    fn content(&self, cx: &mut Context<Self>) -> (String, Vec<gpui::AnyElement>) {
        let lang = self.lang();
        let mut body: Vec<gpui::AnyElement> = Vec::new();
        let para = |s: String| text(theme::BODY, theme::MUTED, s).into_any_element();
        let version = crate::release_version();
        let title = match (&self.screen, &self.kind) {
            (Screen::Welcome, Kind::Setup(c)) => match &c.action {
                Action::Install => {
                    body.push(para(t(lang, Str::SetupWelcomeText).into()));
                    body.push(
                        text(
                            theme::LABEL,
                            theme::INK,
                            fill(t(lang, Str::SetupVersion), &[version]),
                        )
                        .into_any_element(),
                    );
                    body.push(
                        text(theme::CAPTION, theme::MUTED, t(lang, Str::SetupLicence))
                            .into_any_element(),
                    );
                    t(lang, Str::SetupWelcomeTitle).to_string()
                }
                Action::Upgrade { from } => {
                    body.push(para(fill(
                        t(lang, Str::SetupUpgradeText),
                        &[&from.to_string(), version],
                    )));
                    body.push(self.place_line(c));
                    t(lang, Str::SetupUpgradeTitle).to_string()
                }
                Action::Repair => {
                    body.push(para(fill(t(lang, Str::SetupRepairText), &[version])));
                    body.push(self.place_line(c));
                    t(lang, Str::SetupRepairTitle).to_string()
                }
                Action::Newer { installed } => {
                    body.push(para(fill(
                        t(lang, Str::SetupNewerText),
                        &[&installed.to_string(), version],
                    )));
                    t(lang, Str::SetupNewerTitle).to_string()
                }
            },
            (Screen::Where, Kind::Setup(c)) => {
                body.push(para(fill(
                    t(lang, Str::SetupWhereText),
                    &[&plan::shown_size(c.size)],
                )));
                // The whole path (the caption size fits the usual one on a line; a longer one wraps, never cut
                // in the middle of a usual path), the buttons that change it beside it.
                body.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(space(3))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(space(4))
                                .py(space(2))
                                .rounded(theme::radius())
                                .border(theme::thin())
                                .border_color(rgb(theme::LINE))
                                .bg(rgb(theme::SURFACE))
                                .text(theme::CAPTION)
                                .child(breakable_path(&middle_ellipsis(
                                    &c.places.dir.display().to_string(),
                                    140,
                                ))),
                        )
                        .child(self.button(0, Do::Change, Str::SetupChange, false, cx))
                        .child(self.button(1, Do::DefaultPlace, Str::SetupDefaultPlace, false, cx))
                        .into_any_element(),
                );
                body.push(self.toggle(
                    2,
                    Do::Desktop,
                    Str::SetupDesktop,
                    Str::SetupDesktopHelp,
                    self.desktop,
                    cx,
                ));
                t(lang, Str::SetupWhereTitle).to_string()
            }
            (Screen::Working, Kind::Setup(c)) => {
                body.push(self.steps(&[Step::Files, Step::Shortcuts, Step::Register]));
                t(
                    lang,
                    if matches!(c.action, Action::Install) {
                        Str::SetupInstalling
                    } else {
                        Str::SetupUpdating
                    },
                )
                .to_string()
            }
            (Screen::Done, Kind::Setup(c)) => {
                let s = if matches!(c.action, Action::Install) {
                    t(lang, Str::SetupDoneText).to_string()
                } else {
                    fill(t(lang, Str::SetupUpdatedText), &[version])
                };
                body.push(para(s));
                body.push(self.place_line(c));
                t(lang, Str::SetupDoneTitle).to_string()
            }
            (Screen::Running { refused }, _) => {
                if *refused {
                    body.push(
                        widgets::notice(widgets::Notice::Warning, t(lang, Str::SetupCloseRefused))
                            .into_any_element(),
                    );
                } else {
                    body.push(para(t(lang, Str::SetupRunning).into()));
                }
                t(lang, Str::SetupRunningTitle).to_string()
            }
            (Screen::Closing, _) => {
                body.push(para(t(lang, Str::SetupClosing).into()));
                t(lang, Str::SetupRunningTitle).to_string()
            }
            (Screen::Failed(e), _) | (Screen::UninstFailed(e), _) => {
                // What happened and what to do, in plain words; the system's own text small below (and in the log).
                let why = match plan::fail_cause(e) {
                    plan::FailCause::Denied => Str::SetupFailDenied,
                    plan::FailCause::InUse => Str::SetupFailInUse,
                    plan::FailCause::DiskFull => Str::SetupFailDiskFull,
                    plan::FailCause::OldTestInstall => Str::SetupFailOldTest,
                    plan::FailCause::Other => Str::SetupFailOther,
                };
                body.push(widgets::notice(widgets::Notice::Error, t(lang, why)).into_any_element());
                body.push(
                    text(
                        theme::CAPTION,
                        theme::MUTED,
                        fill(t(lang, Str::SetupDetails), &[e]),
                    )
                    .into_any_element(),
                );
                t(
                    lang,
                    if self.setup().is_some() {
                        Str::SetupFailedTitle
                    } else {
                        Str::UninstFailedTitle
                    },
                )
                .to_string()
            }
            (Screen::UninstConfirm, Kind::Uninstall(c)) => {
                body.push(para(t(lang, Str::UninstText).into()));
                body.push(
                    text(
                        theme::CAPTION,
                        theme::MUTED,
                        c.places.dir.display().to_string(),
                    )
                    .into_any_element(),
                );
                body.push(self.toggle(
                    0,
                    Do::Keep,
                    Str::UninstKeep,
                    Str::UninstKeepHelp,
                    self.keep_data,
                    cx,
                ));
                if !self.keep_data {
                    body.push(
                        widgets::notice(widgets::Notice::Warning, t(lang, Str::UninstRemoveWarn))
                            .into_any_element(),
                    );
                }
                t(lang, Str::UninstTitle).to_string()
            }
            (Screen::UninstWorking, _) => {
                let steps: &[Step] = if self.keep_data {
                    &[Step::RemoveProgram]
                } else {
                    &[Step::RemoveProgram, Step::RemoveData]
                };
                body.push(self.steps(steps));
                t(lang, Str::UninstWorking).to_string()
            }
            (Screen::UninstDone(r), _) => {
                body.push(para(
                    t(
                        lang,
                        if r.data {
                            Str::UninstDoneAll
                        } else {
                            Str::UninstDoneKept
                        },
                    )
                    .into(),
                ));
                t(lang, Str::UninstDoneTitle).to_string()
            }
            _ => String::new(),
        };
        (title, body)
    }

    fn place_line(&self, c: &SetupCtx) -> gpui::AnyElement {
        text(
            theme::CAPTION,
            theme::MUTED,
            breakable_path(&c.places.dir.display().to_string()),
        )
        .into_any_element()
    }

    /// The job's steps as a list with the bar of the current one.
    fn steps(&self, steps: &[Step]) -> gpui::AnyElement {
        let lang = self.lang();
        let current = steps.iter().position(|s| *s == self.step).unwrap_or(0);
        let name = |s: Step| match s {
            Step::Files => Str::SetupStepFiles,
            Step::Shortcuts => Str::SetupStepShortcuts,
            Step::Register => Str::SetupStepRegister,
            Step::RemoveProgram => Str::UninstStepFiles,
            Step::RemoveData => Str::UninstStepData,
        };
        div()
            .flex()
            .flex_col()
            .gap(space(3))
            .child(widgets::progress_steps(
                current,
                steps.len(),
                Some(self.fraction),
                false,
            ))
            .children(steps.iter().enumerate().map(|(i, s)| {
                let colour = if i < current {
                    theme::TEXT_OK
                } else if i == current {
                    theme::INK
                } else {
                    theme::DIMMED
                };
                let mark = if i < current { "✓" } else { "•" };
                div()
                    .flex()
                    .gap(space(3))
                    .text(theme::BODY)
                    .text_color(rgb(colour))
                    .child(div().w(space(4)).child(mark))
                    .child(t(lang, name(*s)))
            }))
            .into_any_element()
    }
}

impl Render for SetupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let rem = (viewport.width.as_f32() / CANVAS_REM.0)
            .min(viewport.height.as_f32() / CANVAS_REM.1)
            .max(8.0);
        window.set_rem_size(px(rem));
        let lang = self.lang();
        let (title, body) = self.content(cx);
        let step = self
            .setup()
            .and_then(|c| step_of(&self.screen, &c.action))
            .map(|(i, n)| fill(t(lang, Str::SetupStep), &[&i.to_string(), &n.to_string()]));
        // The buttons of the bottom row: the screen's items after those drawn in the body.
        let items = self.items();
        let in_body = match self.screen {
            Screen::Where => 3,
            Screen::UninstConfirm => 1,
            _ => 0,
        };
        let last = items.len().saturating_sub(1);
        let buttons: Vec<gpui::AnyElement> = items
            .iter()
            .enumerate()
            .skip(in_body)
            .map(|(i, (what, label))| self.button(i, *what, *label, i == last, cx))
            .collect();
        div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|view, _: &NextItem, _, cx| {
                view.move_focus(1);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &PrevItem, _, cx| {
                view.move_focus(-1);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &Activate, window, cx| {
                if let Some((what, _)) = view.items().get(view.focused).copied() {
                    view.press(what, window, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &Cancel, window, cx| {
                // Esc never stops the work half way.
                if !matches!(
                    view.screen,
                    Screen::Working | Screen::UninstWorking | Screen::Closing
                ) {
                    let what = if matches!(
                        view.screen,
                        Screen::Welcome
                            | Screen::Where
                            | Screen::UninstConfirm
                            | Screen::Running { .. }
                    ) {
                        Do::Cancel
                    } else {
                        Do::Close
                    };
                    view.press(what, window, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::INK))
            .font_family(theme::FONT_FAMILY)
            .text(theme::BODY)
            .child(self.band(window))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .px(space(12))
                    .pt(space(4))
                    .pb(space(5))
                    .gap(space(3))
                    .children(step.map(|s| text(theme::CAPTION, theme::MUTED, s)))
                    .child(text(theme::TITLE, theme::INK, title))
                    .child(div().flex().flex_col().gap(space(3)).children(body))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pt(space(3))
                            .border_t(theme::hairline())
                            .border_color(rgb(theme::LINE))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(space(2))
                                    .text(theme::CAPTION)
                                    .text_color(rgb(theme::MUTED))
                                    .child(brand::bwitek_mark(space(5)))
                                    .child(t(lang, Str::Footer)),
                            )
                            // The row keeps a button's height when a screen has none (progress), so the line stays put.
                            .child(
                                div()
                                    .flex()
                                    .gap(space(3))
                                    .min_h(space(13))
                                    .children(buttons),
                            ),
                    ),
            )
    }
}

/// The install folder the window starts with (`run`): kept for the preview's sample state.
pub fn sample_dir() -> PathBuf {
    PathBuf::from(r"C:\Users\gracz\AppData\Local\Programs\Playergency Launcher")
}

#[cfg(test)]
mod tests {
    use super::{breakable_path, middle_ellipsis};

    #[test]
    fn a_path_breaks_after_its_separators_only() {
        let p = breakable_path(r"C:\Users\gracz\Playergency Launcher");
        assert_eq!(
            p.replace('\u{200B}', ""),
            r"C:\Users\gracz\Playergency Launcher"
        );
        assert_eq!(p.matches('\u{200B}').count(), 3);
        assert!(p.starts_with("C:\\\u{200B}Users"), "{p:?}");
    }

    #[test]
    fn a_long_path_keeps_its_ends() {
        assert_eq!(middle_ellipsis(r"C:\Gry", 46), r"C:\Gry");
        let long = r"C:\Users\gracz\AppData\Local\Programs\Playergency Launcher";
        let short = middle_ellipsis(long, 34);
        assert_eq!(short.chars().count(), 34);
        assert!(short.starts_with(r"C:\Users"), "{short}");
        assert!(short.ends_with(r"\Playergency Launcher"), "{short}");
        assert!(short.contains('…'));
    }
}
