//! Nothing a player presses is cut off sideways: every control a showcase state draws stands, from its left edge to
//! its right one, inside what holds it – the page's body, a dialog's panel, else the window. (A long sentence beside
//! a button once took the whole line and pushed the button over the body's edge.)

use super::*;

/// Controls that leave their holder sideways by design, each with its reason. An entry is a control's name and the
/// start of the states' names it is excused in (empty: every state).
const SIDEWAYS_KNOWN: &[(&str, &str, &str)] = &[];

/// The controls of every showcase state at this size, in both languages; `None` where all stand inside.
fn cut_off(w: f32, h: f32, scale: f32) {
    test_host::run(move |cx| {
        let states = (home::showcase().into_iter())
            .chain(login::showcase())
            .chain(settings::showcase())
            .chain(crate::library::showcase());
        let mut cut = std::collections::BTreeSet::new();
        let mut seen = 0;
        for (name, msgs) in states {
            // The real services' states need the example's fixture folder.
            if name.starts_with("real-") {
                continue;
            }
            for lang in [Lang::Pl, Lang::En] {
                let mut state = home_in(&msgs, lang);
                settings::showcase_finish(name, &mut state);
                // The long dialogs are what these states are for: open, never a plain Home.
                if settings::LONG_DIALOGS.contains(&name) {
                    assert!(state.modal().is_some(), "{name}: no dialog open");
                }
                let (shell, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                // A second frame: a page that measures itself settles in it.
                cx.run_until_parked();
                widgets::take_built();
                draw(cx);
                let window = Bounds::new(gpui::point(px(0.0), px(0.0)), size(px(w), px(h)));
                let body = cx.debug_bounds(chrome::BODY);
                let panel = cx.debug_bounds(MODAL);
                // A dialog's own controls are its focus layer's; the page's under it stay the page's.
                let asked: Vec<FocusId> = shell.read_with(cx, |s, _| {
                    if s.state.modal().is_some() {
                        s.state.focus.top().rows().concat()
                    } else {
                        Vec::new()
                    }
                });
                for id in widgets::take_built() {
                    let Some(at) = cx.debug_bounds(leak(widgets::selector(id))) else {
                        continue;
                    };
                    if at.size.width <= px(0.0) || at.size.height <= px(0.0) {
                        continue;
                    }
                    if (SIDEWAYS_KNOWN.iter()).any(|(n, s, _)| *n == id.name && name.starts_with(s))
                    {
                        continue;
                    }
                    seen += 1;
                    let within = |b: &Bounds<Pixels>| {
                        at.top() >= b.top() - px(1.0) && at.bottom() <= b.bottom() + px(1.0)
                    };
                    // What holds it: a dialog's panel, the body, else the window.
                    let (holder, in_what) = match (panel, body) {
                        (Some(p), _) if asked.contains(&id) => (p, "the dialog"),
                        (_, Some(b)) if within(&b) => (b, "the body"),
                        _ => (window, "the window"),
                    };
                    if at.left() < holder.left() - px(1.0) || at.right() > holder.right() + px(1.0)
                    {
                        cut.insert(format!(
                            "{name} {lang:?} {w}×{h}@{scale}: {}#{} {:.0}..{:.0} leaves {in_what} {:.0}..{:.0}",
                            id.name,
                            id.index,
                            at.left().as_f32(),
                            at.right().as_f32(),
                            holder.left().as_f32(),
                            holder.right().as_f32(),
                        ));
                    }
                }
            }
        }
        assert!(seen > 2000, "only {seen} controls were looked at");
        let cut: Vec<_> = cut.into_iter().collect();
        assert!(
            cut.is_empty(),
            "controls cut off sideways:\n{}",
            cut.join("\n")
        );
    });
}

/// One test a size, so they run side by side: the Deck's 1280×800 (as a desktop window and as gaming mode reports
/// it, 614.4×384 at 200 %), TVs, a tall narrow window and a short one at 200 % (`PROFILE_SIZES`), and a 640×360
/// window at scale 1 (`theme::MIN_WINDOW_LOGICAL`, under the grid's own minimum: a compositor that ignores the
/// minimum size tiles it so, or a small display taken for a scaled one).
macro_rules! no_control_is_cut_off_sideways {
    ($($test:ident: $size:expr;)*) => {$(
        #[test]
        fn $test() {
            let (w, h, scale) = $size;
            cut_off(w, h, scale);
        }
    )*};
}

no_control_is_cut_off_sideways! {
    no_control_is_cut_off_sideways_1280x800: PROFILE_SIZES[0];
    no_control_is_cut_off_sideways_614x384_at_200: PROFILE_SIZES[1];
    no_control_is_cut_off_sideways_1900x1030: PROFILE_SIZES[2];
    no_control_is_cut_off_sideways_1896x1026: PROFILE_SIZES[3];
    no_control_is_cut_off_sideways_940x1030: PROFILE_SIZES[4];
    no_control_is_cut_off_sideways_1920x1080: PROFILE_SIZES[5];
    no_control_is_cut_off_sideways_3840x2160: PROFILE_SIZES[6];
    no_control_is_cut_off_sideways_960x540_at_200: PROFILE_SIZES[7];
    no_control_is_cut_off_sideways_640x360: (640.0, 360.0, 1.0);
}

/// The split setup's cards with the keyboards' line under them (a desktop install: the sentence and „Zezwól”; the
/// Flatpak: the sentence, the command and „Kopiuj”; the failed try; every keyboard on its own): at every size and
/// in both languages the line stands whole inside the page from side to side, its button whole inside the line –
/// the sentence wraps in the room the button leaves –, and the cards, „Wróć” and „Graj” keep their place inside
/// the body above and under it.
#[test]
fn the_split_setups_keyboard_line_wraps_and_keeps_its_button_whole() {
    test_host::run(|cx| {
        let states: Vec<_> = (crate::library::showcase().into_iter())
            .filter(|(name, _)| name.starts_with("split-lobby"))
            .collect();
        assert_eq!(states.len(), 6);
        let mut buttons = 0;
        for (w, h, scale) in PROFILE_SIZES {
            for lang in [Lang::Pl, Lang::En] {
                for (name, msgs) in &states {
                    for flatpak in [false, true] {
                        split_ui::AS_FLATPAK.with(|f| f.set(flatpak));
                        let what = format!("{name} {lang:?} {w}×{h}@{scale} flatpak {flatpak}");
                        let mut state = home_in(&[], lang);
                        settings::showcase_prepare(name, &mut state);
                        for msg in msgs {
                            state.update(msg.clone());
                        }
                        settings::showcase_finish(name, &mut state);
                        let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                        split_ui::AS_FLATPAK.with(|f| f.set(false));
                        let body = test_host::bounds(cx, chrome::BODY);
                        let page = test_host::bounds(cx, split_ui::SPLIT_SETUP);
                        // „Rozdzielczość gry” (960×600, chosen on the first step) is said where the screen drawn
                        // here is larger than that.
                        let said = cx.debug_bounds("split-game-res");
                        assert_eq!(
                            said.is_some(),
                            *name == "split-lobby-game-res" && h * scale > 600.0,
                            "{what}: the resolution's line"
                        );
                        if let Some(said) = said {
                            assert!(inside(said, page), "{what}: {said:?} in {page:?}");
                        }
                        assert!(inside(page, body), "{what}: the page {page:?} in {body:?}");
                        for part in [
                            "split-back-0",
                            "split-play-0",
                            "split-card-0",
                            "split-card-1",
                        ] {
                            let at = test_host::bounds(cx, part);
                            assert!(inside(at, page), "{what}: {part} {at:?} leaves {page:?}");
                        }
                        let card = test_host::bounds(cx, "split-card-0");
                        let rem = theme::rem_for_window(size(px(w), px(h)), scale);
                        assert!(
                            card.size.height >= px(8.0 * rem),
                            "{what}: the cards are {:?} high",
                            card.size.height
                        );
                        let Some(line) = cx.debug_bounds("split-seats") else {
                            assert!(
                                matches!(
                                    *name,
                                    "split-lobby" | "split-lobby-four" | "split-lobby-game-res"
                                ),
                                "{what}: no keyboards' line"
                            );
                            continue;
                        };
                        assert!(
                            inside(line, page),
                            "{what}: the line {line:?} leaves {page:?}"
                        );
                        assert!(line.bottom() <= test_host::bounds(cx, "split-play-0").top());
                        for button in ["split-allow-0", "split-allow-copy-0"] {
                            let Some(at) = cx.debug_bounds(button) else {
                                continue;
                            };
                            buttons += 1;
                            assert!(inside(at, line), "{what}: {button} {at:?} leaves {line:?}");
                            assert!(at.size.width >= px(4.0 * rem), "{what}: {button} {at:?}");
                        }
                    }
                }
            }
        }
        // „Zezwól” in two states and „Kopiuj” in two, at every size in both languages.
        assert_eq!(buttons, PROFILE_SIZES.len() * 2 * 4);
    });
}

/// Graj's row under the tile is Konto, Ustawienia, Wyjdź – in that order on one line, starting at the tile's left
/// edge and ending inside the column – at every size, in both languages, signed in (the account's face stands
/// inside the button, before its label's middle), signed out (no face) and while a game runs. Profil's card has
/// its three buttons („Wyloguj”, „Skórka”, „Konta”) on one line inside the card.
#[test]
fn grajs_row_and_profils_card_hold_their_account_buttons() {
    test_host::run(|cx| {
        for (w, h, scale) in PROFILE_SIZES {
            for lang in [Lang::Pl, Lang::En] {
                for case in ["signed in", "signed out", "game runs"] {
                    let what = format!("{case} {lang:?} {w}×{h}@{scale}");
                    let mut state = showcased("ready-account", lang);
                    // The account with its face read, as a sign-in leaves it.
                    for event in [
                        BackendEvent::Accounts(vec![PlayerSummary {
                            name: "W".repeat(16),
                            uuid: "0".into(),
                            needs_sign_in: false,
                        }]),
                        BackendEvent::AccountFaces(vec![(
                            "0".into(),
                            crate::backend::demo::demo_face(0x4a_2f1b),
                        )]),
                    ] {
                        state.update(Msg::Backend(event));
                    }
                    match case {
                        "signed out" => {
                            state.update(Msg::Backend(BackendEvent::Accounts(Vec::new())));
                        }
                        "game runs" => {
                            state.update(Msg::Backend(BackendEvent::GameStarted));
                        }
                        _ => {}
                    }
                    let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                    let column = test_host::bounds(cx, home::COLUMN);
                    let tile = test_host::bounds(cx, leak(widgets::selector(ids::JAVA)));
                    let [account, settings, quit] = [ids::ACCOUNT, ids::SETTINGS, ids::QUIT]
                        .map(|id| test_host::bounds(cx, leak(widgets::selector(id))));
                    assert!(near_px(account.left(), tile.left()), "{what}: {account:?}");
                    assert!(account.right() < settings.left(), "{what}");
                    assert!(settings.right() < quit.left(), "{what}");
                    assert!(
                        quit.right() <= column.right() + px(1.0),
                        "{what}: Wyjdź {quit:?} leaves the column {column:?}"
                    );
                    for b in [settings, quit] {
                        assert!(near_px(b.top(), account.top()), "{what}: one line");
                        assert!(near_px(b.bottom(), account.bottom()), "{what}: one height");
                    }
                    let face = cx.debug_bounds(home::ACCOUNT_FACE);
                    assert_eq!(face.is_some(), case != "signed out", "{what}: the face");
                    if let Some(face) = face {
                        assert!(inside(face, account), "{what}: the face {face:?}");
                        assert!(
                            face.right() < account.center().x,
                            "{what}: before the label"
                        );
                        assert!(near_px(face.size.width, face.size.height), "{what}");
                    }
                }
                let what = format!("Profil {lang:?} {w}×{h}@{scale}");
                let state = showcased("profile-accounts", lang);
                let (_, cx, _) = show(cx, state, size(px(w), px(h)), scale);
                let card = test_host::bounds(cx, account::PANEL);
                let [out, skin, accounts] = [
                    ids::account_action(0),
                    crate::library::ids::OPEN_SKINS,
                    ids::PROFILE_ACCOUNTS,
                ]
                .map(|id| test_host::bounds(cx, leak(widgets::selector(id))));
                assert!(out.right() < skin.left(), "{what}: {out:?} {skin:?}");
                assert!(
                    skin.right() < accounts.left(),
                    "{what}: {skin:?} {accounts:?}"
                );
                for b in [out, skin, accounts] {
                    assert!(inside(b, card), "{what}: {b:?} leaves the card {card:?}");
                    assert!(near_px(b.top(), out.top()), "{what}: one line");
                }
            }
        }
    });
}

/// Biblioteka's tiles at the Deck's size and in windows under the grid's minimum (down to 640×360 at scale 1): each
/// button's word fits inside its outline at the letters the button is drawn with (at 640 „Zainstaluj” ran out of
/// its button into „Edytuj”), and the two stand side by side (the focus rows have them so: Right goes to „Edytuj”).
#[test]
fn a_tiles_buttons_hold_their_words() {
    use crate::library::ids as lid;
    test_host::run(|cx| {
        let mut over = Vec::new();
        for (w, h) in [
            (1280.0, 800.0),
            (960.0, 540.0),
            (800.0, 480.0),
            (640.0, 360.0),
        ] {
            for lang in [Lang::Pl, Lang::En] {
                let (_, msgs) = (crate::library::showcase().into_iter())
                    .find(|(n, _)| *n == "lib-hub")
                    .expect("lib-hub");
                let viewport = size(px(w), px(h));
                let (shell, cx, _) = show(cx, home_in(&msgs, lang), viewport, 1.0);
                for _ in 0..3 {
                    cx.run_until_parked();
                    draw(cx);
                }
                let rem = theme::rem_for_window(viewport, 1.0);
                let (text, _) = shell.read_with(cx, |s, _| {
                    s.tile_button_text().unwrap_or((theme::LABEL, space(6)))
                });
                let n = shell.read_with(cx, |s, _| s.lib().recommended_count());
                assert!(n > 0, "lib-hub has Polecamy");
                for i in 0..n {
                    let installed = shell.read_with(cx, |s, _| s.lib().tile_game(i).is_some());
                    let (set, edit) = (lid::tile_set(i), lid::tile_edit(i));
                    let a = t(
                        lang,
                        if installed {
                            Str::LibSet
                        } else {
                            Str::VerbInstall
                        },
                    );
                    let b = t(lang, Str::LibEdit);
                    let sb = test_host::bounds(cx, leak(widgets::selector(set)));
                    let eb = test_host::bounds(cx, leak(widgets::selector(edit)));
                    assert!(
                        (sb.top() - eb.top()).abs() < px(1.0) && sb.right() <= eb.left(),
                        "{lang:?} {w}×{h} tile {i}: {sb:?} beside {eb:?}"
                    );
                    for (word, b) in [(a, sb), (b, eb)] {
                        let need = cx.update(|window, _| {
                            let font = gpui::Font {
                                weight: text.weight,
                                ..gpui::font(theme::FONT_FAMILY)
                            };
                            let run = gpui::TextRun {
                                len: word.len(),
                                font,
                                color: gpui::black(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            window
                                .text_system()
                                .shape_line(word.into(), px(text.size * rem), &[run], None)
                                .width
                        });
                        // Inside the button's outline with a little room on each side (it may reach into the
                        // padding: at 960×540 „Zainstaluj” takes a few px of it, as it always did).
                        let room = b.size.width - px(2.0 * space(1).0 * rem);
                        if room + px(0.5) < need {
                            over.push(format!(
                                "{lang:?} {w}×{h} tile {i}: „{word}” needs {need:?}, has {room:?}"
                            ));
                        }
                    }
                }
            }
        }
        assert!(over.is_empty(), "{}", over.join("\n"));
    });
}
