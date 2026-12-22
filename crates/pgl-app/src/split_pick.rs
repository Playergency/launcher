//! The pick screen on a freed split tile (`--split-pick <pick.json>`, `pgl_core::split::rejoin`): a player who left
//! his game sees, on his own tile, one line, „Graj dalej” (the same pack and account again). Only his pad drives it:
//! the node named in his pad file, read as raw evdev (never gilrs, which would read every pad – the pad sandbox).
//! The choice goes into the choice file; the launcher answers the agent from it. Runs before any data-folder lock,
//! like `--split-exec`, and holds no token.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Bounds, Context, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Task, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, px, rems, rgb, size,
};
use pgl_core::split::rejoin::{self, Choice, Key, PICK_LINES, PickFocus, PickSpec};

use crate::i18n::{self, Str, t};
use crate::theme;

/// The players' colours, as the setup's cards and the pad mod's tag.
const PLAYER_COLOURS: [u32; 4] = [0xef4444, 0x22c55e, 0x3b82f6, 0xeab308];

/// Entry point of `--split-pick <file>`.
pub fn run_pick(path: &Path) -> ExitCode {
    let spec: PickSpec = match std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("split pick: {}: {e}", path.display());
            return ExitCode::from(2);
        }
    };
    // X11 only: the tile's own Xwayland (`--split-x11`, the plain chain) or its gamescope's.
    gpui_platform::linux(gpui::WindowingModes::X11)
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx| open(cx, spec));
    ExitCode::SUCCESS
}

fn open(cx: &mut App, spec: PickSpec) {
    if let Err(e) = theme::load_fonts(cx) {
        eprintln!("fonts: {e}");
    }
    let (tx, keys) = async_channel::unbounded();
    if let Some(file) = spec.pad_file.clone() {
        std::thread::spawn(move || pad_thread(&file, &tx));
    }
    // The player's tile, from the agent. The X server's screen (`primary_display`) is read only without it: sway
    // resizes the tile's window after it maps, so the screen read at the start can still be the old, taller one.
    let tile = spec.tile;
    let bounds = match tile {
        Some(t) => tile_bounds(t, 1.),
        None => cx
            .primary_display()
            .map(|d| d.bounds())
            .unwrap_or_else(|| Bounds::centered(None, size(px(1280.), px(400.)), cx)),
    };
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Fullscreen(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("pgl-pick-{}", spec.player).into()),
                ..Default::default()
            }),
            app_id: Some(crate::APP_ID.into()),
            ..Default::default()
        },
        |window, cx| {
            cx.new(|cx| {
                let view = PickView::new(spec, keys, cx);
                // The keyboard-and-mouse player has no pad file: his tile's own keys and clicks drive it (audit item
                // 17).
                if view.spec.pad_file.is_none() {
                    window.focus(&view.keys_focus, cx);
                }
                view
            })
        },
    );
    let handle = match opened {
        Ok(h) => h,
        Err(e) => {
            eprintln!("split pick: window: {e}");
            cx.quit();
            return;
        }
    };
    cx.activate(true);
    // The window takes no X input (the pad is read as evdev), and under the tile's nested gamescope a change of
    // focus was not drawn by itself (the second test machine): the window is asked for a frame four times a second.
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let alive = handle.update(cx, |_, window, _| {
                // Keep to the tile: a window that kept the size from before sway's resize is put right here.
                if let Some(t) = tile {
                    let want = tile_bounds(t, window.scale_factor()).size;
                    if window.viewport_size() != want {
                        window.resize(want);
                    }
                }
                window.activate_window();
                window.refresh();
            });
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
}

/// The window's bounds for a tile of `t` physical px, at the origin of the tile's own X server.
fn tile_bounds(t: (u32, u32), scale: f32) -> Bounds<gpui::Pixels> {
    Bounds::new(
        gpui::point(px(0.), px(0.)),
        size(px(t.0 as f32 / scale), px(t.1 as f32 / scale)),
    )
}

/// The node in the pad file (`<node> <inputN>`), read again while it says `none` (a lost pad).
fn pad_node(file: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(file).ok()?;
    let node = text.split_whitespace().next()?;
    (node != "none" && node.starts_with("/dev/input/event")).then(|| PathBuf::from(node))
}

/// A key of the keyboard player's tile as the pick's input (audit item 17): Enter or Space takes the line, the arrows
/// move.
fn key_of_keystroke(key: &str) -> Option<Key> {
    match key {
        "enter" | "space" => Some(Key::Accept),
        "up" => Some(Key::Up),
        "down" => Some(Key::Down),
        _ => None,
    }
}

/// Reads the player's pad (its node only) and sends A, up and down (d-pad or left stick).
fn pad_thread(file: &Path, tx: &async_channel::Sender<Key>) {
    loop {
        let Some(node) = pad_node(file) else {
            std::thread::sleep(Duration::from_millis(250));
            continue;
        };
        let Ok(mut f) = std::fs::File::open(&node) else {
            std::thread::sleep(Duration::from_millis(250));
            continue;
        };
        let mut stick_down = false;
        let mut stick_up = false;
        let mut buf = [0u8; 24 * 64];
        while let Ok(n) = f.read(&mut buf) {
            if n == 0 {
                break;
            }
            for c in buf[..n].as_chunks::<24>().0 {
                let kind = u16::from_ne_bytes([c[16], c[17]]);
                let code = u16::from_ne_bytes([c[18], c[19]]);
                let value = i32::from_ne_bytes([c[20], c[21], c[22], c[23]]);
                if let Some(k) = key_of(kind, code, value, &mut stick_up, &mut stick_down)
                    && tx.send_blocking(k).is_err()
                {
                    return;
                }
            }
        }
        // The node went (a lost pad): wait for the agent's next word in the pad file.
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// One evdev event as a key: BTN_SOUTH (A), ABS_HAT0Y (d-pad), ABS_Y (left stick, past half way, once per push).
fn key_of(kind: u16, code: u16, value: i32, up: &mut bool, down: &mut bool) -> Option<Key> {
    const EV_KEY: u16 = 1;
    const EV_ABS: u16 = 3;
    const BTN_SOUTH: u16 = 0x130;
    const ABS_Y: u16 = 0x01;
    const ABS_HAT0Y: u16 = 0x11;
    match (kind, code) {
        (EV_KEY, BTN_SOUTH) if value == 1 => Some(Key::Accept),
        (EV_ABS, ABS_HAT0Y) if value < 0 => Some(Key::Up),
        (EV_ABS, ABS_HAT0Y) if value > 0 => Some(Key::Down),
        (EV_ABS, ABS_Y) => {
            // Xbox-style axes are ±32767 around 0.
            let (was_up, was_down) = (*up, *down);
            *up = value < -16000;
            *down = value > 16000;
            if *up && !was_up {
                Some(Key::Up)
            } else if *down && !was_down {
                Some(Key::Down)
            } else {
                None
            }
        }
        _ => None,
    }
}

struct PickView {
    spec: PickSpec,
    focus: PickFocus,
    /// The window's focus for the keyboard player's keys (only he has no pad file).
    keys_focus: FocusHandle,
    _drain: Task<()>,
}

impl PickView {
    fn new(spec: PickSpec, keys: async_channel::Receiver<Key>, cx: &mut Context<Self>) -> Self {
        let drain = cx.spawn(async move |this, cx| {
            while let Ok(k) = keys.recv().await {
                if this.update(cx, |v, cx| v.on_key(k, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            spec,
            focus: PickFocus::default(),
            keys_focus: cx.focus_handle(),
            _drain: drain,
        }
    }

    fn on_key(&mut self, key: Key, cx: &mut Context<Self>) {
        let chose = self.focus.press(key);
        // One line per key beside the choice file (`pick-<N>.keys`): what the pad did, for the rig and a report.
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.spec.choice.with_extension("keys"))
        {
            use std::io::Write as _;
            let _ = writeln!(f, "{key:?} focus {}", self.focus.0);
        }
        if let Some(choice) = chose {
            if let Err(e) = rejoin::write_choice(&self.spec.choice, choice) {
                eprintln!("split pick: choice: {e}");
            }
            eprintln!(
                "split pick: player {} chose {}",
                self.spec.player,
                choice.word()
            );
            cx.quit();
            return;
        }
        cx.notify();
    }
}

/// The line's text.
fn label(c: Choice) -> Str {
    match c {
        Choice::Play => Str::SplitPickPlay,
    }
}

/// The line's note.
fn note(c: Choice) -> Str {
    match c {
        Choice::Play => Str::SplitPickPlayNote,
    }
}

impl Render for PickView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(theme::rem_for_window(
            window.viewport_size(),
            window.scale_factor(),
        )));
        let n = self.spec.player;
        let lang = crate::split_agent::plan_lang(&self.spec.lang);
        let colour = PLAYER_COLOURS[usize::from(n.clamp(1, 4) - 1)];
        let keyboard = self.spec.pad_file.is_none();
        let lines = PICK_LINES.iter().enumerate().map(|(i, c)| {
            let on = i == self.focus.0;
            // The keyboard player's line takes a click too: the focus to it, then A.
            let click = cx.listener(move |v: &mut PickView, _: &gpui::MouseDownEvent, _, cx| {
                v.focus.0 = i;
                v.on_key(Key::Accept, cx);
            });
            div()
                .when(keyboard, |d| {
                    d.cursor_pointer()
                        .on_mouse_down(gpui::MouseButton::Left, click)
                })
                .w(rems(26.))
                .px(rems(1.25))
                .py(rems(0.75))
                .rounded(rems(0.5))
                .border_2()
                .border_color(rgb(if on { colour } else { theme::BG }))
                .bg(rgb(if on { 0x1f2937 } else { theme::BG }))
                .flex()
                .flex_col()
                .gap(rems(0.25))
                .child(
                    div()
                        .text_size(rems(1.25))
                        .font_weight(FontWeight::BOLD)
                        .child(t(lang, label(*c))),
                )
                .child(
                    div()
                        .text_size(rems(0.875))
                        .text_color(rgb(theme::MUTED))
                        .child(t(lang, note(*c))),
                )
        });
        div()
            .track_focus(&self.keys_focus)
            .on_key_down(cx.listener(|v, ev: &gpui::KeyDownEvent, _, cx| {
                if v.spec.pad_file.is_none()
                    && let Some(key) = key_of_keystroke(ev.keystroke.key.as_str())
                {
                    v.on_key(key, cx);
                }
            }))
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(rems(0.75))
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::INK))
            .font_family(theme::FONT_FAMILY)
            .child(
                div()
                    .text_size(rems(1.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(colour))
                    .child(i18n::split_player(lang, n)),
            )
            .child(
                div()
                    .text_size(rems(1.))
                    .text_color(rgb(theme::MUTED))
                    .child(t(lang, Str::SplitPickLeft)),
            )
            .children(lines)
            .child(
                div()
                    .text_size(rems(0.875))
                    .text_color(rgb(theme::MUTED))
                    .child(t(
                        lang,
                        if keyboard {
                            Str::SplitPickKeyboard
                        } else {
                            Str::SplitPickPad
                        },
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn the_keyboard_players_keys_drive_the_pick() {
        assert_eq!(key_of_keystroke("enter"), Some(Key::Accept));
        assert_eq!(key_of_keystroke("space"), Some(Key::Accept));
        assert_eq!(key_of_keystroke("down"), Some(Key::Down));
        assert_eq!(key_of_keystroke("up"), Some(Key::Up));
        assert_eq!(key_of_keystroke("a"), None);
        let mut f = PickFocus::default();
        assert_eq!(f.press(Key::Accept), Some(Choice::Play));
    }

    #[test]
    fn pad_events_become_keys_once_per_push() {
        let (mut up, mut down) = (false, false);
        let mut k = |kind, code, value| key_of(kind, code, value, &mut up, &mut down);
        assert_eq!(k(1, 0x130, 1), Some(Key::Accept));
        assert_eq!(k(1, 0x130, 0), None);
        assert_eq!(k(3, 0x11, 1), Some(Key::Down));
        assert_eq!(k(3, 0x11, -1), Some(Key::Up));
        assert_eq!(k(3, 0x11, 0), None);
        assert_eq!(k(3, 0x01, 30000), Some(Key::Down));
        assert_eq!(k(3, 0x01, 31000), None, "held: one press");
        assert_eq!(k(3, 0x01, 0), None);
        assert_eq!(k(3, 0x01, -30000), Some(Key::Up));
        // Another pad's buttons never reach here: only the pad file's node is opened.
        assert_eq!(k(1, 0x131, 1), None);
    }

    #[test]
    fn the_window_is_the_tile_never_the_screen_before_sway_resized_it() {
        // A pick screen opened at the full screen's height while its tile was half of it drew its panel past the
        // tile's bottom edge.
        for (w, h) in [
            (1920, 540),
            (1280, 400),
            (960, 540),
            (640, 400),
            (960, 1080),
        ] {
            let b = tile_bounds((w, h), 1.);
            assert_eq!((b.origin.x, b.origin.y), (px(0.), px(0.)));
            assert_eq!((b.size.width, b.size.height), (px(w as f32), px(h as f32)));
        }
        assert_eq!(tile_bounds((1920, 540), 2.).size.height, px(270.));
    }

    #[test]
    fn the_spec_without_a_tile_still_reads() {
        let old = r#"{"player":2,"pad_file":null,"choice":"/x/pick-2.choice"}"#;
        let s: PickSpec = serde_json::from_str(old).unwrap();
        assert_eq!(s.tile, None);
        // Nor a language: Polish.
        assert_eq!(crate::split_agent::plan_lang(&s.lang), Lang::Pl);
        assert_eq!(crate::split_agent::plan_lang("en"), Lang::En);
        assert_eq!(i18n::split_player(Lang::En, 2), "Player 2");
        assert_eq!(t(Lang::En, label(Choice::Play)), "Keep playing");
    }

    #[test]
    fn the_pad_file_names_a_node_or_none() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("pad");
        std::fs::write(&f, "/dev/input/event7 input12\n").unwrap();
        assert_eq!(pad_node(&f), Some(PathBuf::from("/dev/input/event7")));
        std::fs::write(&f, "none\n").unwrap();
        assert_eq!(pad_node(&f), None);
    }
}
