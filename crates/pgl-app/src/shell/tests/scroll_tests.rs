//! The mouse wheel, the touchpad and the scrollbar move a page as on a web page:
//! the content goes freely to its very end and stays there. Nothing pulls it back: not the row that comes under a
//! resting pointer (hover highlights, it never scrolls), not the clock, not an answer from the backend. Only the
//! keys and the pad bring the focused row into view, and their first press after the wheel picks the nearest row in
//! view instead of jumping back. Home's packs slider: hover never slides it.

use super::*;
use crate::library::ids as lid;
use crate::state::HomeTab;
use gpui::{MouseMoveEvent, Point, ScrollDelta, ScrollEvent, point};

/// A PC's and a TV's sizes.
const PAGE_SIZES: [(f32, f32); 3] = [(1920.0, 1080.0), (1280.0, 800.0), (1280.0, 720.0)];

fn list_offset(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    shell.read_with(cx, |s, _| (s.scroll.offset().y, s.scroll.max_offset().y))
}

/// Several frames, as the window draws while the reveal runs.
fn frames(cx: &mut VisualTestContext) {
    for _ in 0..6 {
        cx.run_until_parked();
        draw(cx);
    }
}

/// One small notch of the wheel (a touchpad's step) at `at`, then a few frames. With `rehover` the pointer is
/// reported again where it rests, so the row that came under it is hovered (X11 and some compositors do that); without,
/// the hover stays on the row it was on before the wheel (Wayland sends no motion for a resting pointer).
fn notch(cx: &mut VisualTestContext, at: Point<Pixels>, dy: f32, rehover: bool) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
        ..ScrollEvent::default()
    });
    frames(cx);
    if rehover {
        cx.simulate_event(MouseMoveEvent {
            position: at,
            ..MouseMoveEvent::default()
        });
        frames(cx);
    }
}

/// The pointer really moved onto `at` (from a few pixels away), so what is under it takes the focus.
fn point_at(cx: &mut VisualTestContext, at: Point<Pixels>) {
    for p in [at - point(px(4.), px(4.)), at] {
        cx.simulate_event(MouseMoveEvent {
            position: p,
            ..MouseMoveEvent::default()
        });
        frames(cx);
    }
}

/// [`notch`], then a tick of the clock (it goes on meanwhile: the Library's clips, an install's progress).
fn notch_and_tick(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    dy: f32,
    rehover: bool,
) {
    notch(cx, at, dy, rehover);
    shell.update_in(cx, |shell, window, cx| {
        shell.dispatch(Msg::Tick(Instant::now()), window, cx);
    });
    frames(cx);
}

/// The Library's hub with the fake services' games and packs, as the owner sees it.
fn hub() -> AppState {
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
    state
}

fn library_state(name: &str) -> AppState {
    let all = crate::library::showcase();
    let (_, msgs) = all.iter().find(|(n, _)| *n == name).expect(name);
    home_in(msgs, Lang::Pl)
}

/// Wheels the page down from a pointer resting at `at` until it no longer moves; every notch moves it down or leaves
/// it (never back up), and it ends at the list's end. Returns the focus ids the pointer gave the focus to on the way.
fn wheel_to_the_end(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    rehover: bool,
    what: &str,
) -> Vec<FocusId> {
    let mut seen = Vec::new();
    let (mut before, _) = list_offset(shell, cx);
    let mut still = 0;
    for i in 0..200 {
        notch_and_tick(shell, cx, at, -37.0, rehover);
        let focus = shell.read_with(cx, |s, _| s.state.focus.current());
        if seen.last() != Some(&focus) {
            seen.push(focus);
        }
        let (now, max) = list_offset(shell, cx);
        assert!(
            now <= before + px(0.5),
            "{what}: notch {i} pulled the page back from {before:?} to {now:?} (max {max:?}, focus {focus:?})"
        );
        if (now - before).abs() < px(0.5) {
            still += 1;
            if still >= 3 {
                assert!(
                    (now + max).abs() <= px(1.0),
                    "{what}: the page stopped at {now:?}, its end is {:?}",
                    -max
                );
                return seen;
            }
        } else {
            still = 0;
        }
        before = now;
    }
    panic!("{what}: never stopped");
}

/// The bug of 1.0.0-test.2: on the Library's pages, the pointer resting over the list and the wheel turned down. The
/// row first under the pointer had the focus; once the wheel took it out of view, the next tick (or the pointer
/// leaving a row) scrolled the page back to it, so the page stopped near its top. With the hover re-reported after
/// each notch as well (the row under the pointer then takes the focus) – on at least `at_least` of the page's runs.
fn wheel_to_the_pages_end_under_a_resting_pointer(
    page: &'static str,
    list_sel: &'static str,
    rehovers: &'static [bool],
    at_least: usize,
) {
    test_host::run(move |cx| {
        let mut hovered = 0;
        for (w, h) in PAGE_SIZES {
            for (x, y) in [(0.3, 0.1), (0.5, 0.5), (0.3, 0.9), (0.85, 0.9)] {
                for &rehover in rehovers {
                    let what = format!("{page} {w}x{h} pointer at {x},{y} rehover {rehover}");
                    let state = if page == "hub" {
                        hub()
                    } else {
                        library_state(page)
                    };
                    let (shell, cx, _) = show(cx, state, size(px(w), px(h)), 1.0);
                    let (_, max) = list_offset(&shell, cx);
                    if max <= px(1.) {
                        continue;
                    }
                    let list = test_host::bounds(cx, list_sel);
                    let at = point(
                        list.left() + list.size.width * x,
                        list.top() + list.size.height * y,
                    );
                    point_at(cx, at);
                    let seen = wheel_to_the_end(&shell, cx, at, rehover, &what);
                    hovered += usize::from(rehover && seen.len() > 1);
                    // It stays there: the clock and an answer from the backend do not take it back.
                    let (end, _) = list_offset(&shell, cx);
                    shell.update_in(cx, |shell, window, cx| {
                        shell.dispatch(Msg::Tick(Instant::now()), window, cx);
                    });
                    frames(cx);
                    assert_eq!(list_offset(&shell, cx).0, end, "{what}: a tick moved it");
                }
            }
        }
        assert!(
            hovered >= at_least,
            "{page}: the pointer gave rows the focus on only {hovered} runs"
        );
    });
}

// One test a page, so they run side by side.
#[test]
fn the_wheel_takes_the_hub_to_its_end_under_a_resting_pointer() {
    wheel_to_the_pages_end_under_a_resting_pointer("hub", library_ui::LIB_GAMES, &[false, true], 6);
}

#[test]
fn the_wheel_takes_the_mods_list_to_its_end_under_a_resting_pointer() {
    wheel_to_the_pages_end_under_a_resting_pointer(
        "lib-mods",
        library_ui::LIBRARY_LIST,
        &[true],
        10,
    );
}

// The longest page, so its runs without a new hover are a test of their own (they count no focused rows).
#[test]
fn the_wheel_takes_the_mods_list_to_its_end_without_a_new_hover() {
    wheel_to_the_pages_end_under_a_resting_pointer(
        "lib-mods",
        library_ui::LIBRARY_LIST,
        &[false],
        0,
    );
}

#[test]
fn the_wheel_takes_the_servers_list_to_its_end_under_a_resting_pointer() {
    wheel_to_the_pages_end_under_a_resting_pointer(
        "lib-servers",
        library_ui::LIBRARY_LIST,
        &[false, true],
        10,
    );
}

#[test]
fn the_wheel_takes_modrinths_list_to_its_end_under_a_resting_pointer() {
    wheel_to_the_pages_end_under_a_resting_pointer(
        "mods-browse",
        library_ui::LIBRARY_LIST,
        &[false, true],
        10,
    );
}

/// The shell's ready packs listed three times over (copies under other ids): more cards than the packs slider shows
/// at every size, so it has arrows and slides. (Given after the shell opened: it asks for the packs when it opens.)
fn more_packs(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let packs = shell
        .read_with(cx, |s, _| s.state.library.packs.ready().cloned())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| crate::library::packs::ready().expect("the packs list"));
    let more: Vec<_> = (0..3)
        .flat_map(|k| {
            packs.iter().map(move |p| {
                let mut p = p.clone();
                if k > 0 {
                    p.id = format!("{}-{k}", p.id);
                }
                p
            })
        })
        .collect();
    shell.update_in(cx, |shell, window, cx| {
        shell.dispatch(
            Msg::Library(crate::library::Event::Packs(Ok(more))),
            window,
            cx,
        );
    });
    frames(cx);
}

/// Every scrolled offset the page has: the screen's list and the body's net.
fn offsets(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [(Pixels, Pixels); 2] {
    shell.read_with(cx, |s, _| {
        [
            (s.scroll.offset().y, s.scroll.max_offset().y),
            (s.body_scroll.offset().y, s.body_scroll.max_offset().y),
        ]
    })
}

/// Keys first (the focus on the hub's first row), then the wheel over the scrollbar's strip, where no row takes the
/// focus: the page goes to its end and stays there through the clock and a backend answer. The first key press then
/// picks the nearest row in view (the first whole one going down) and the page does not move.
#[test]
fn after_the_wheel_the_first_key_picks_a_row_in_view() {
    test_host::run(|cx| {
        let mut picked = 0;
        for (w, h) in PAGE_SIZES {
            let what = format!("hub {w}x{h}");
            let (shell, cx, _) = show(cx, hub(), size(px(w), px(h)), 1.0);
            // Keys first: up to the tabs, then down onto the page's first row.
            for dir in [Dir::Up; 8].into_iter().chain([Dir::Down]) {
                shell.update_in(cx, |shell, window, cx| {
                    shell.dispatch(Msg::Nav(NavInput::Move(dir)), window, cx);
                });
                frames(cx);
            }
            let list = test_host::bounds(cx, library_ui::LIB_GAMES);
            let at = point(list.right() - px(2.), list.center().y);
            let focus = shell.read_with(cx, |s, _| s.state.focus.current());
            wheel_to_the_end(&shell, cx, at, false, &what);
            assert_eq!(
                shell.read_with(cx, |s, _| s.state.focus.current()),
                focus,
                "{what}: the wheel over no row moved the focus"
            );
            let (end, _) = list_offset(&shell, cx);
            shell.update_in(cx, |shell, window, cx| {
                shell.dispatch(Msg::Tick(Instant::now()), window, cx);
            });
            frames(cx);
            assert_eq!(
                list_offset(&shell, cx).0,
                end,
                "{what}: the clock pulled it back to the focus"
            );
            // The games' list asked again and answered (the same games), as the backend does.
            shell.update_in(cx, |shell, _, cx| {
                shell.state.library.ask_instances();
                shell.serve_library(cx);
            });
            frames(cx);
            assert_eq!(
                list_offset(&shell, cx).0,
                end,
                "{what}: an answer pulled it back to the focus"
            );
            let body = test_host::bounds(cx, chrome::BODY);
            let out_of_view = test_host::try_bounds(cx, leak(widgets::selector(focus)))
                .is_none_or(|b| !inside(b, body));
            shell.update_in(cx, |shell, window, cx| {
                shell.dispatch(Msg::Nav(NavInput::Move(Dir::Down)), window, cx);
            });
            frames(cx);
            let (now, _) = list_offset(&shell, cx);
            assert_eq!(now, end, "{what}: the first key took the page back");
            let id = shell.read_with(cx, |s, _| s.state.focus.current());
            if out_of_view {
                picked += 1;
                assert_ne!(id, focus, "{what}: the focus stayed out of view");
            }
            let body = test_host::bounds(cx, chrome::BODY);
            let row = test_host::bounds(cx, leak(widgets::selector(id)));
            assert!(inside(row, body), "{what}: {id:?} {row:?} not in {body:?}");
            // The next keys move from there, and the page follows them again.
            for _ in 0..30 {
                shell.update_in(cx, |shell, window, cx| {
                    shell.dispatch(Msg::Nav(NavInput::Move(Dir::Up)), window, cx);
                });
                frames(cx);
                let id = shell.read_with(cx, |s, _| s.state.focus.current());
                if id.name == crate::state::ids::home_tab(0).name {
                    // Up into Home's tabs, over the body.
                    break;
                }
                let row = test_host::bounds(cx, leak(widgets::selector(id)));
                let body = test_host::bounds(cx, chrome::BODY);
                assert!(
                    inside(row, body),
                    "{what}: keys up: {id:?} {row:?} not in {body:?}"
                );
            }
        }
        assert!(
            picked > 0,
            "the focus was in view after the wheel at every size"
        );
    });
}

/// A press on the scrollbar's track near its foot takes the page there, and it stays (the clock does not take it back
/// to the focus).
#[test]
fn the_scrollbar_puts_the_page_where_it_is_pressed() {
    test_host::run(|cx| {
        let (shell, cx, _) = show(cx, hub(), size(px(1280.), px(720.)), 1.0);
        let bar = test_host::bounds(cx, "scrollbar");
        cx.simulate_mouse_down(
            point(bar.center().x, bar.bottom() - px(2.)),
            gpui::MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(bar.center().x, bar.bottom() - px(2.)),
            gpui::MouseButton::Left,
            Modifiers::default(),
        );
        frames(cx);
        let (end, max) = list_offset(&shell, cx);
        assert!((end + max).abs() <= px(1.), "{end:?} of {max:?}");
        shell.update_in(cx, |shell, window, cx| {
            shell.dispatch(Msg::Tick(Instant::now()), window, cx);
        });
        frames(cx);
        assert_eq!(list_offset(&shell, cx).0, end, "the tick pulled it back");
    });
}

/// Every scrolling page of the brief, at a PC's and a TV's sizes: the pointer resting in the middle of the page, the wheel
/// turned down to the end. The page never moves back, ends at its end, and its last focus row is whole in the body.
#[test]
fn every_page_wheels_to_its_end_and_shows_its_last_row() {
    let library = [
        "lib-hub",
        "lib-mods",
        "mods-browse",
        "lib-modpacks",
        "lib-modpacks-all",
        "lib-servers",
        "lib-worlds-targets",
        "lib-versions",
        "lib-skins",
        "lib-new-game",
        "lib-add-game",
    ];
    let settings_pages = [
        "settings",
        "advanced-heap",
        "advanced-logs",
        "account-in",
        "pad-controls",
    ];
    test_host::run(move |cx| {
        let mut states: Vec<(String, Box<dyn Fn() -> AppState>)> = Vec::new();
        for name in library {
            states.push((name.into(), Box::new(move || library_state(name))));
        }
        for name in settings_pages {
            states.push((name.into(), Box::new(move || showcased(name, Lang::Pl))));
        }
        states.push((
            "about".into(),
            Box::new(|| state_on(Screen::About, Lang::Pl, false)),
        ));
        states.push((
            "profile".into(),
            Box::new(|| {
                let mut s = state_on(Screen::Home, Lang::Pl, false);
                s.update(Msg::Pointer {
                    id: crate::state::ids::home_tab(2),
                    click: true,
                });
                s
            }),
        ));
        let mut scrolled = Vec::new();
        for (name, make) in &states {
            for (w, h) in PAGE_SIZES {
                let what = format!("{name} {w}x{h}");
                let state = make();
                let rows: Vec<FocusId> = state.focus.root().rows().iter().map(|r| r[0]).collect();
                let (shell, cx, _) = show(cx, state, size(px(w), px(h)), 1.0);
                let body = test_host::bounds(cx, chrome::BODY);
                let at = point(body.center().x, body.top() + body.size.height * 0.6);
                let mut before = offsets(&shell, cx);
                let mut still = 0;
                point_at(cx, at);
                let can = offsets(&shell, cx).map(|(_, m)| m > px(1.));
                for i in 0..200 {
                    notch_and_tick(&shell, cx, at, -37.0, false);
                    let now = offsets(&shell, cx);
                    for k in 0..2 {
                        assert!(
                            now[k].0 <= before[k].0 + px(0.5),
                            "{what}: notch {i} pulled scroll {k} back from {:?} to {:?}",
                            before[k],
                            now[k]
                        );
                    }
                    still = if now == before { still + 1 } else { 0 };
                    before = now;
                    if still >= 3 {
                        break;
                    }
                }
                for (k, (o, m)) in before.iter().enumerate() {
                    // A part that could scroll went to its very end (not left pinned at its top).
                    if can[k] {
                        assert!(
                            (*o + *m).abs() <= px(1.),
                            "{what}: scroll {k} stopped at {o:?} of {m:?}"
                        );
                    }
                }
                if before.iter().any(|(o, _)| *o < px(0.)) {
                    scrolled.push(what.clone());
                    // The page's last row (Wstecz on most) is whole in the body at the end.
                    let last = *rows.last().expect("rows");
                    if last.name != crate::state::ids::home_tab(0).name
                        && let Some(row) = test_host::try_bounds(cx, leak(widgets::selector(last)))
                    {
                        let body = test_host::bounds(cx, chrome::BODY);
                        assert!(
                            inside(row, body),
                            "{what}: last row {last:?} {row:?} not whole in {body:?}"
                        );
                    }
                }
            }
        }
        // The check must have scrolled pages, not only pages that fit.
        assert!(scrolled.len() >= 10, "only {scrolled:?} scrolled");
        eprintln!("scrolled: {scrolled:?}");
    });
}

/// The pointer moved over every card of Home's packs slider in turn: each card it hovers takes the focus, and the
/// strip does not slide (it jumped under the mouse). An arrow and the keys still slide it.
#[test]
fn hovering_the_packs_slider_never_slides_it() {
    test_host::run(|cx| {
        let mut sliding = 0;
        for name in [
            "home-slider",
            "packs-installing",
            "lib-hub",
            "home-slider-pending",
        ] {
            // And the smallest window the app allows (`theme::MIN_WINDOW`): a hovered card moves nothing there either.
            let min = crate::theme::MIN_WINDOW;
            for (w, h) in PAGE_SIZES.into_iter().chain([min]) {
                let what = format!("{name} {w}x{h}");
                let state = library_state(name);
                let (shell, cx, _) = show(cx, state, size(px(w), px(h)), 1.0);
                more_packs(&shell, cx);
                let arrows = ["packs-slider-more-true", "packs-slider-more-false"]
                    .iter()
                    .filter(|a| test_host::try_bounds(cx, a).is_some())
                    .count();
                if arrows == 0 {
                    continue;
                }
                sliding += 1;
                let shown = |cx: &mut VisualTestContext| -> Vec<(usize, Bounds<Pixels>)> {
                    (0..12)
                        .filter_map(|i| {
                            test_host::try_bounds(cx, leak(widgets::selector(lid::slide(i))))
                                .map(|b| (i, b))
                        })
                        .collect()
                };
                let start = shown(cx);
                assert!(start.len() >= 2, "{what}: {start:?}");
                let mut hovered = 0;
                for (i, card) in start.clone() {
                    for y in [0.3, 0.7] {
                        let at = point(card.center().x, card.top() + card.size.height * y);
                        cx.simulate_event(MouseMoveEvent {
                            position: at,
                            ..MouseMoveEvent::default()
                        });
                        frames(cx);
                        assert_eq!(shown(cx), start, "{what}: hovering card {i} slid the strip");
                        hovered += usize::from(
                            shell.read_with(cx, |s, _| s.state.focus.current()) == lid::slide(i),
                        );
                    }
                }
                assert!(hovered > 0, "{what}: the pointer never focused a card");
            }
        }
        assert!(
            sliding >= PAGE_SIZES.len(),
            "only {sliding} runs had more cards than the slider shows"
        );
    });
}

/// Every place where the pointer could move things: on every page with a list,
/// Home with its slider, and the dialogs, the pointer is moved onto each item in view in turn. Hover highlights and
/// focuses; it never moves, slides, scrolls or resizes anything: every item stays exactly where it was drawn.
#[test]
fn hover_moves_nothing_anywhere() {
    let library = [
        "home-slider",
        "lib-hub",
        "lib-mods",
        "mods-browse",
        "lib-modpacks",
        "lib-servers",
        "lib-worlds-targets",
        "lib-versions",
        "lib-skins",
        "lib-new-game",
        "lib-version-pick",
        "card-menu",
        "confirm-world-there",
        "osk-search",
        "lib-split",
        "hints-pad",
        "hints-keys",
    ];
    let settings_pages = [
        "settings",
        "advanced-heap",
        "advanced-logs",
        "account-in",
        "pad-controls",
        "about",
    ];
    test_host::run(move |cx| {
        let mut states: Vec<(&str, AppState)> = Vec::new();
        for name in library {
            states.push((name, library_state(name)));
        }
        for name in settings_pages {
            states.push((name, showcased(name, Lang::Pl)));
        }
        for (name, state) in states {
            for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0)] {
                let what = format!("{name} {w}x{h}");
                let ids: Vec<FocusId> = state.focus.top().rows().concat();
                let (_shell, cx, _) = show(cx, state.clone(), size(px(w), px(h)), 1.0);
                let window = Bounds::new(point(px(0.), px(0.)), size(px(w), px(h)));
                let drawn = |cx: &mut VisualTestContext| -> Vec<(FocusId, Bounds<Pixels>)> {
                    (ids.iter())
                        .filter_map(|id| {
                            test_host::try_bounds(cx, leak(widgets::selector(*id)))
                                .map(|b| (*id, b))
                        })
                        .collect()
                };
                let start = drawn(cx);
                for (id, b) in start.clone() {
                    if !inside(b, window) {
                        continue;
                    }
                    cx.simulate_event(MouseMoveEvent {
                        position: b.center(),
                        ..MouseMoveEvent::default()
                    });
                    frames(cx);
                    let now = drawn(cx);
                    let moved: Vec<_> = (start.iter())
                        .filter(|(i, b)| {
                            now.iter()
                                .find(|(j, _)| j == i)
                                .is_some_and(|(_, c)| c != b)
                        })
                        .map(|(i, _)| *i)
                        .collect();
                    assert!(moved.is_empty(), "{what}: hovering {id:?} moved {moved:?}");
                }
            }
        }
    });
}

/// The keys walk the page while the pointer rests over it: rows sliding under the parked pointer take nothing (its
/// hovers are dropped), so each focused row is brought whole into view, an answer from the backend midway too, and Up
/// never moves the focus down.
#[test]
fn the_keys_walk_the_page_under_a_parked_pointer() {
    test_host::run(|cx| {
        for (w, h) in PAGE_SIZES {
            let what = format!("lib-mods {w}x{h}");
            let (shell, cx, _) = show(cx, library_state("lib-mods"), size(px(w), px(h)), 1.0);
            let list = test_host::bounds(cx, library_ui::LIBRARY_LIST);
            let at = point(list.center().x, list.top() + list.size.height * 0.5);
            point_at(cx, at);
            let rows: Vec<FocusId> = shell.read_with(cx, |s, _| {
                s.state.focus.root().rows().iter().map(|r| r[0]).collect()
            });
            for (step, dir) in [Dir::Down; 40].into_iter().chain([Dir::Up; 40]).enumerate() {
                let row_before = shell.read_with(cx, |s, _| s.state.focus.root().row_of_current());
                shell.update_in(cx, |shell, window, cx| {
                    shell.dispatch(Msg::Nav(NavInput::Move(dir)), window, cx);
                });
                frames(cx);
                // The compositor reports the parked pointer over whatever row slid under it.
                cx.simulate_event(MouseMoveEvent {
                    position: at,
                    ..MouseMoveEvent::default()
                });
                frames(cx);
                if step == 20 {
                    shell.update_in(cx, |shell, _, cx| {
                        shell.state.library.ask_instances();
                        shell.serve_library(cx);
                    });
                    frames(cx);
                }
                let (id, row, free) = shell.read_with(cx, |s, _| {
                    (
                        s.state.focus.current(),
                        s.state.focus.root().row_of_current(),
                        s.page_free.get(),
                    )
                });
                assert!(
                    !free,
                    "{what} step {step}: the parked pointer took the page"
                );
                if dir == Dir::Up {
                    assert!(
                        row <= row_before,
                        "{what} step {step}: Up moved the focus down to {id:?}"
                    );
                }
                if !rows.contains(&id) || id.name == crate::state::ids::home_tab(0).name {
                    continue;
                }
                let body = test_host::bounds(cx, chrome::BODY);
                let b = test_host::bounds(cx, leak(widgets::selector(id)));
                assert!(
                    inside(b, body),
                    "{what} step {step}: {id:?} {b:?} not whole in {body:?}"
                );
            }
        }
    });
}

/// The wheel turned up over a page that is already at its top, or does not scroll at all, never says „Więcej
/// poniżej”. The frame right after the wheel is
/// the one that read the unclamped offset.
#[test]
fn the_wheel_up_at_the_top_never_says_more_below() {
    test_host::run(|cx| {
        for screen in [Screen::Home, Screen::Settings] {
            let state = state_on(screen, Lang::Pl, false);
            let (_, cx, _) = show(cx, state, size(px(1280.), px(800.)), 1.0);
            draw(cx);
            let had = cx.debug_bounds(BODY_MORE).is_some();
            let at = point(px(640.), px(400.));
            point_at(cx, at);
            cx.simulate_event(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
                ..ScrollEvent::default()
            });
            // The frame the wheel itself drew (a later one reads the clamped offset).
            assert_eq!(
                cx.debug_bounds(BODY_MORE).is_some(),
                had,
                "{screen:?}: the cue after a wheel-up at the top"
            );
        }
    });
}

#[test]
fn more_below_reads_the_clamped_offset() {
    assert!(!more_below(0.0, 0.0));
    assert!(
        !more_below(120.0, 0.0),
        "a wheel-up over a page that does not scroll"
    );
    assert!(
        more_below(120.0, 300.0),
        "a wheel-up at the top of a long page: still more below"
    );
    assert!(more_below(0.0, 300.0));
    assert!(more_below(-150.0, 300.0));
    assert!(!more_below(-300.0, 300.0), "at the bottom");
    assert!(!more_below(-420.0, 300.0), "a wheel-down past the bottom");
}

/// The fold rule (the Deck: Profil's code opened under the fold, where a pad cannot go): a page
/// scrolls only by its focus, so nothing may wait under the last focus row or above the first one. On every showcase
/// state at the Deck's 1280×800, in both languages: the keys walked down to the last row leave every scrolled part at
/// its very end, and walked up to the first row, at its very start. (Dialogs are not walked: each stands whole in the
/// window, their own tests say.) `FOLD_KNOWN` lists what is known to break it, each with its reason.
#[test]
fn nothing_waits_under_the_last_focus_row_or_above_the_first() {
    test_host::run(|cx| {
        let states = (home::showcase().into_iter())
            .chain(login::showcase())
            .chain(settings::showcase())
            .chain(crate::library::showcase());
        let mut broken = std::collections::BTreeSet::new();
        let mut scrolled = 0;
        for (name, msgs) in states {
            if name.starts_with("real-") {
                continue;
            }
            for lang in [Lang::Pl, Lang::En] {
                let mut state = home_in(&msgs, lang);
                settings::showcase_finish(name, &mut state);
                if state.modal().is_some() {
                    continue;
                }
                let (shell, cx, _) = show(cx, state, size(px(1280.0), px(800.0)), 1.0);
                frames(cx);
                // A dialog the shell's own services opened.
                if shell.read_with(cx, |s, _| s.state.modal().is_some()) {
                    continue;
                }
                let walk = |dir: Dir, cx: &mut VisualTestContext| {
                    for _ in 0..400 {
                        let before = shell.read_with(cx, |s, _| s.state.focus.current());
                        shell.update_in(cx, |shell, window, cx| {
                            shell.dispatch(Msg::Nav(NavInput::Move(dir)), window, cx);
                        });
                        let (now, moved) = shell.read_with(cx, |s, _| {
                            (s.state.focus.current(), s.state.modal().is_some())
                        });
                        if now == before || moved {
                            break;
                        }
                    }
                    frames(cx);
                    offsets(&shell, cx)
                };
                let end = walk(Dir::Down, cx);
                for (k, (o, m)) in end.iter().enumerate() {
                    if *m > px(1.0) {
                        scrolled += 1;
                        if (*o + *m).abs() > px(2.0) {
                            let left = (*m + *o).as_f32().round();
                            broken.insert(format!(
                                "{name} {lang:?}: {left} px under the last row (scroll {k})"
                            ));
                        }
                    }
                }
                let start = walk(Dir::Up, cx);
                for (k, (o, m)) in start.iter().enumerate() {
                    if *m > px(1.0) && o.abs() > px(2.0) {
                        let left = (-o.as_f32()).round();
                        broken.insert(format!(
                            "{name} {lang:?}: {left} px above the first row (scroll {k})"
                        ));
                    }
                }
            }
        }
        assert!(scrolled > 20, "only {scrolled} scrolled parts were walked");
        let broken: Vec<_> = broken.into_iter().collect();
        assert!(
            broken.is_empty(),
            "content a pad cannot scroll to:\n{}",
            broken.join("\n")
        );
    });
}

/// A list page in a window lower than its list's least height (640×360 at scale 1, under the grid's minimum): the
/// list takes the body it has and scrolls by itself; the body around it does not scroll too (two scrollbars side by
/// side). (A page whose preview went under its list, Mody's and Skórka's, or with a line over its list, Nowa gra's,
/// keeps the body's scroll: `Shell::body_min_rem`.)
#[test]
fn a_list_page_in_a_low_window_scrolls_once() {
    let pages = ["lib-hub", "lib-modpacks", "lib-modpacks-all"];
    test_host::run(move |cx| {
        let mut twice = Vec::new();
        for name in pages {
            for lang in [Lang::Pl, Lang::En] {
                let state = if name == "lib-hub" {
                    hub()
                } else {
                    let (_, msgs) = (crate::library::showcase().into_iter())
                        .find(|(n, _)| *n == name)
                        .expect(name);
                    home_in(&msgs, lang)
                };
                let (shell, cx, _) = show(cx, state, size(px(640.), px(360.)), 1.0);
                frames(cx);
                let body_max = shell.read_with(cx, |s, _| s.body_scroll.max_offset().y);
                if body_max > px(1.0) {
                    twice.push(format!(
                        "{name} {lang:?}: the body scrolls {body_max:?} too"
                    ));
                }
            }
        }
        assert!(twice.is_empty(), "{}", twice.join("\n"));
    });
}
