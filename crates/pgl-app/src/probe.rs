//! The screen hand-over probe.
//!
//! The diagnostics screen asks the backend (`Cmd::HandoverProbe`) to start this binary again
//! with `--handover-probe`, exactly the way a game is started (in a process group of its own,
//! under `gamemoderun` when present). The child opens a full-screen window with its own pad
//! thread, echoes the pad events it gets and quits on A or after 20 s; the parent then
//! re-activates its own window. On the Deck this shows whether a child takes over gamescope's
//! screen and input, and gives them back.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use gpui::{
    App, AppContext as _, Bounds, Context, FontWeight, IntoElement, ParentElement as _, Render,
    Styled as _, Task, TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, rems, rgb,
    size,
};
use pgl_core::Layout;
use pgl_core::launch::{Arg, LaunchPlan};

use crate::input::{NavInput, PadEvent, pad};
use crate::theme;

/// The probe gives up and returns the screen after this long.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// The argument that starts the probe.
pub const PROBE_ARG: &str = "--handover-probe";

const EVENTS_SHOWN: usize = 10;

/// The plan the diagnostics screen hands to `launch::spawn`: `gamemoderun <exe> --handover-probe`
/// when GameMode is installed, else `<exe> --handover-probe`, in the data root.
pub fn handover_plan(exe: &Path, gamemoderun: Option<&Path>, root: &Path) -> LaunchPlan {
    let probe = Arg::Plain(PROBE_ARG.into());
    let (program, args) = match gamemoderun {
        Some(gm) => (
            gm.to_path_buf(),
            vec![Arg::Plain(exe.to_string_lossy().into_owned()), probe],
        ),
        None => (exe.to_path_buf(), vec![probe]),
    };
    LaunchPlan {
        program,
        args,
        cwd: root.into(),
        warnings: vec![],
        env: Vec::new(),
        redact: Vec::new(),
        user_env: Vec::new(),
    }
}

/// `logs/handover-probe-<unix nanos>.log`: a fresh name each time, because `launch::spawn`
/// opens the log with `create_new`.
pub fn handover_log_path(layout: &Layout, unix_nanos: u128) -> PathBuf {
    layout
        .logs()
        .join(format!("handover-probe-{unix_nanos}.log"))
}

/// True when GameMode's preload library is in `LD_PRELOAD` (what `gamemoderun` sets).
pub fn gamemode_active(ld_preload: Option<&str>) -> bool {
    ld_preload.is_some_and(|v| v.contains("libgamemodeauto"))
}

/// Entry point of `--handover-probe`: a full-screen window that quits on A or after 20 s.
pub fn run(cx: &mut App) {
    if let Err(e) = theme::load_fonts(cx) {
        eprintln!("fonts: {e}");
    }
    let gamemode = gamemode_active(std::env::var("LD_PRELOAD").ok().as_deref());
    // The probe reads the pad the way the launcher does, and echoes every raw event.
    let (tx, pads) = async_channel::unbounded();
    let flag = |on: bool| Arc::new(AtomicBool::new(on));
    if let Err(e) = pad::spawn(tx, flag(false), flag(false), flag(true), flag(false)) {
        eprintln!("gilrs thread: {e}");
    }
    let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Fullscreen(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("{} – test przejścia do gry", crate::APP_TITLE).into()),
                ..Default::default()
            }),
            app_id: Some(crate::APP_ID.into()),
            ..Default::default()
        },
        |_, cx| cx.new(|cx| ProbeView::new(gamemode, pads, cx)),
    );
    if let Err(e) = opened {
        eprintln!("window: {e}");
        cx.quit();
        return;
    }
    cx.activate(true);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(PROBE_TIMEOUT).await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// The probe's only view.
pub struct ProbeView {
    gamemode: bool,
    events: VecDeque<String>,
    _drain: Task<()>,
}

impl ProbeView {
    fn new(
        gamemode: bool,
        pads: async_channel::Receiver<PadEvent>,
        cx: &mut Context<Self>,
    ) -> Self {
        let drain = cx.spawn(async move |this, cx| {
            while let Ok(msg) = pads.recv().await {
                if this.update(cx, |v, cx| v.on_pad(msg, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            gamemode,
            events: VecDeque::new(),
            _drain: drain,
        }
    }

    fn on_pad(&mut self, event: PadEvent, cx: &mut Context<Self>) {
        let line = match event {
            PadEvent::Nav(NavInput::Accept) | PadEvent::NavOf(_, NavInput::Accept) => {
                cx.quit();
                return;
            }
            PadEvent::Nav(_)
            | PadEvent::NavOf(..)
            | PadEvent::Look(_)
            | PadEvent::Osk(_)
            | PadEvent::KeysOf(..)
            | PadEvent::ClickOf(_)
            | PadEvent::Drives(..) => return,
            PadEvent::Raw(text) => text,
            PadEvent::Connected(info, accepted) => format!(
                "podłączony: {}{}",
                info.label(),
                if accepted { "" } else { " (pominięty)" }
            ),
            PadEvent::Disconnected(info) => format!("odłączony: {}", info.label()),
            PadEvent::Unavailable(e) => format!("pady niedostępne: {e}"),
        };
        self.events.push_front(line);
        self.events.truncate(EVENTS_SHOWN);
        cx.notify();
    }
}

impl Render for ProbeView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(theme::rem_for_window(
            window.viewport_size(),
            window.scale_factor(),
        )));
        let gamemode = if self.gamemode {
            div()
                .text_color(rgb(theme::LIVE))
                .child("GameMode: aktywny")
        } else {
            div()
                .text_color(rgb(theme::MUTED))
                .child("GameMode: nieaktywny")
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(rems(1.5))
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::INK))
            .font_family(theme::FONT_FAMILY)
            .text_size(rems(1.))
            .child(
                div()
                    .text_size(rems(2.))
                    .font_weight(FontWeight::BOLD)
                    .child("Test przejścia do gry – naciśnij A, aby wrócić"),
            )
            .child(gamemode)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems(0.25))
                    .text_size(rems(0.875))
                    .text_color(rgb(theme::MUTED))
                    .children(self.events.iter().cloned()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_runs_through_gamemoderun_when_present() {
        let exe = Path::new("/home/deck/playergency-launcher");
        let root = Path::new("/home/deck/.local/share/playergency-launcher");
        let plain = |p: &LaunchPlan| -> Vec<String> {
            p.args
                .iter()
                .map(|a| match a {
                    Arg::Plain(s) => s.clone(),
                    Arg::Secret(_) => panic!("no secret in the probe plan"),
                })
                .collect()
        };

        let with = handover_plan(exe, Some(Path::new("/usr/bin/gamemoderun")), root);
        assert_eq!(with.program, Path::new("/usr/bin/gamemoderun"));
        assert_eq!(
            plain(&with),
            ["/home/deck/playergency-launcher", "--handover-probe"]
        );
        assert_eq!(with.cwd, root);
        assert!(with.warnings.is_empty());

        let without = handover_plan(exe, None, root);
        assert_eq!(without.program, exe);
        assert_eq!(plain(&without), ["--handover-probe"]);
        assert_eq!(without.cwd, root);
    }

    #[test]
    fn log_path_is_fresh_per_run() {
        let layout = Layout::new("/data");
        assert_eq!(
            handover_log_path(&layout, 1_764_000_000_123_456_789),
            Path::new("/data/logs/handover-probe-1764000000123456789.log")
        );
    }

    #[test]
    fn gamemode_seen_through_ld_preload() {
        assert!(gamemode_active(Some(
            "/usr/$LIB/libgamemodeauto.so.0:/other.so"
        )));
        assert!(!gamemode_active(Some("/usr/lib/libfoo.so")));
        assert!(!gamemode_active(None));
    }
}
