//! The shell screens' view-model on the sample services: lists, filters, focus rows, choices
//! and what each action asks for.

use super::*;
use crate::state::ids::BACK;

/// Serves every queued request until none is left, as the shell does.
fn settle(lib: &mut LibraryState, svc: &Services, page: Option<Page>) -> Vec<Effect> {
    let mut effects = Vec::new();
    for _ in 0..8 {
        let requests = lib.take_requests();
        if requests.is_empty() {
            break;
        }
        for r in requests {
            for e in svc.serve(r) {
                effects.push(lib.on_event(e, page, BACK));
            }
        }
    }
    effects
}

fn opened(page: Page) -> (LibraryState, Services) {
    let svc = Services::fake();
    let mut lib = LibraryState::new("main");
    lib.open(page);
    settle(&mut lib, &svc, Some(page));
    (lib, svc)
}

/// The Edytuj entry of `kind` (Mody, Shadery, Paczki zasobów) of the game shown, chosen: Mody opens on that kind.
fn edit_kind(lib: &mut LibraryState, svc: &Services, kind: ContentKind) {
    let id = lib.instance.clone();
    let menu = lib.edit_menu(&id).expect("Edytuj of the game");
    let item = match kind {
        ContentKind::Mod => CardItem::Mods,
        ContentKind::Shader => CardItem::Shaders,
        ContentKind::ResourcePack => CardItem::ResourcePacks,
    };
    assert!(menu.items.contains(&item), "{item:?} in {:?}", menu.items);
    assert_eq!(lib.card_chosen(&menu, item), Effect::Open(Page::Mods));
    lib.open(Page::Mods);
    settle(lib, svc, Some(Page::Mods));
    assert_eq!(lib.mods_kind, kind);
}

#[test]
fn every_page_loads_from_the_sample_services_and_ends_with_the_way_back() {
    for page in Page::ALL {
        let (lib, _) = opened(page);
        assert!(!lib.loading(page), "{page:?} still loading");
        assert_eq!(lib.failure(page), None);
        let rows = lib.rows(page, BACK);
        assert_eq!(rows.last(), Some(&vec![BACK]), "{page:?}");
        // The samples have no skins and no skin files (no skins of our own): those pages offer
        // the file, or say where to put one. „Pobierz ręcznie” opens only with an install's answer, its files in it.
        // „Kopie świata” opened with no world (only ever opened from one) has nothing to show.
        if !matches!(page, Page::SkinFiles | Page::Backups | Page::ManualFiles) {
            assert!(rows.len() > 1, "{page:?} shows nothing");
        }
    }
}

#[test]
fn a_list_on_its_way_shows_only_its_tabs_and_the_way_back() {
    let lib = LibraryState::new("main");
    assert!(lib.loading(Page::Worlds));
    assert_eq!(lib.rows(Page::Worlds, BACK), vec![vec![BACK]]);
    assert_eq!(
        lib.rows(Page::Mods, BACK),
        vec![vec![ids::tab(0), ids::tab(1)], vec![BACK]]
    );
}

#[test]
fn the_focus_goes_to_the_first_entry_when_the_list_arrives() {
    let svc = Services::fake();
    let mut lib = LibraryState::new("main");
    lib.open(Page::Worlds);
    let effects = settle(&mut lib, &svc, Some(Page::Worlds));
    assert_eq!(effects.last(), Some(&Effect::Focus(ids::world(0))));
    // Below the tabs on a page that has them.
    lib.open(Page::Versions);
    lib.versions = Load::Loading;
    let effects = settle(&mut lib, &svc, Some(Page::Versions));
    assert!(effects.contains(&Effect::Focus(ids::LOADER)), "{effects:?}");
}

#[test]
fn a_failed_list_says_why_and_keeps_the_way_back() {
    let mut lib = LibraryState::new("main");
    lib.on_event(
        Event::Instances(Ok(fake::instances()[..1].to_vec())),
        Some(Page::Worlds),
        BACK,
    );
    lib.on_event(
        Event::Worlds {
            instance: "main".into(),
            result: Err("Brak dostępu".into()),
        },
        Some(Page::Worlds),
        BACK,
    );
    // The game's own line says why (Światy lists every game); the page itself did not fail.
    assert!(matches!(
        lib.game_worlds.get("main"),
        Some(Load::Failed(why)) if why == "Brak dostępu"
    ));
    assert_eq!(lib.rows(Page::Worlds, BACK), vec![vec![BACK]]);
    // A failed list of games fails the page.
    lib.on_event(
        Event::Instances(Err("Brak dostępu".into())),
        Some(Page::Worlds),
        BACK,
    );
    assert_eq!(lib.failure(Page::Worlds).as_deref(), Some("Brak dostępu"));
}

#[test]
fn mods_rows_have_the_entry_then_its_remove_button_and_tabs_switch_lists() {
    let (mut lib, _) = opened(Page::Mods);
    let rows = lib.rows(Page::Mods, BACK);
    // No „Rodzaj” row: each kind is its own Edytuj entry, the page's title names it.
    assert_eq!(rows[0], vec![ids::tab(0), ids::tab(1)]);
    // Sodium has an update: „Aktualizuj wszystko” above the list, „Aktualizuj” on its row.
    assert_eq!(rows[1], vec![ids::UPDATE_ALL]);
    assert_eq!(rows[2], vec![ids::installed(0), ids::mod_remove(0)]);
    assert_eq!(
        rows[3],
        vec![ids::installed(1), ids::mod_update(1), ids::mod_remove(1)]
    );
    // „Dodaj plik moda” under the list, then our pad last, „od Playergency”, with no Usuń („Wsparcie pada” is on).
    assert_eq!(rows.len(), 2 + 15 + 1 + 1 + 1);
    assert_eq!(rows[rows.len() - 3], vec![ids::ADD_MOD_FILE]);
    assert_eq!(rows[rows.len() - 2], vec![ids::PAD_INSTALLED]);
    assert_eq!(lib.tab(Page::Mods, true), Some(ids::tab(1)));
    let rows = lib.rows(Page::Mods, BACK);
    assert_eq!(rows[1], vec![ids::SEARCH]);
    assert_eq!(rows[2], vec![ids::hit(0)]);
    // LB comes back; pages without tabs have none.
    assert_eq!(lib.tab(Page::Mods, false), Some(ids::tab(0)));
    assert_eq!(lib.tab(Page::Worlds, true), None);
}

/// „Dodaj plik moda”: on a desktop the file chooser opens (the shell takes `pick_mod`); in
/// gaming mode „Plik moda” lists the Downloads folder's jars and A adds one, listed then as an own file; only for mods,
/// never on a ready pack's game.
#[test]
fn an_own_mod_file_is_added_from_the_chooser_or_the_downloads_list() {
    let (mut lib, svc) = opened(Page::Mods);
    assert!(!lib.pick_mod);
    assert_eq!(lib.activate(Page::Mods, ids::ADD_MOD_FILE), Effect::Nothing);
    assert!(lib.pick_mod, "the desktop's chooser is asked for");
    lib.pick_mod = false;
    // The chooser's answer adds the file.
    lib.on_event(
        Event::ModFilePicked(Some("/home/gracz/Pobrane/moj-mod-1.0.jar".into())),
        Some(Page::Mods),
        BACK,
    );
    let effects = settle(&mut lib, &svc, Some(Page::Mods));
    assert!(
        effects.contains(&Effect::Leave(Page::ModFiles, Str::LibModFileAdded)),
        "{effects:?}"
    );
    let own = (lib.mods.ready().unwrap().iter()).find(|m| m.id == "moj-mod-1.0.jar");
    assert!(own.is_some_and(|m| m.local && m.enabled), "{own:?}");
    // Gaming mode: the list of the Downloads folder.
    lib.gaming = true;
    assert_eq!(
        lib.activate(Page::Mods, ids::ADD_MOD_FILE),
        Effect::Open(Page::ModFiles)
    );
    lib.open(Page::ModFiles);
    settle(&mut lib, &svc, Some(Page::ModFiles));
    let rows = lib.rows(Page::ModFiles, BACK);
    assert_eq!(
        rows,
        vec![vec![ids::mod_file(0)], vec![ids::mod_file(1)], vec![BACK]]
    );
    assert_eq!(
        lib.activate(Page::ModFiles, ids::mod_file(0)),
        Effect::Nothing
    );
    let effects = settle(&mut lib, &svc, Some(Page::ModFiles));
    assert!(
        effects.contains(&Effect::Leave(Page::ModFiles, Str::LibModFileAdded)),
        "{effects:?}"
    );
    // Shader packs: no such row.
    lib.mods_kind = ContentKind::Shader;
    assert!(!(lib.rows(Page::Mods, BACK).iter()).any(|r| r.contains(&ids::ADD_MOD_FILE)));
    assert!(needs_account("mod-add-file") && needs_account("mod-file"));
}

#[test]
fn a_switches_a_mod_and_the_list_is_read_again() {
    let (mut lib, svc) = opened(Page::Mods);
    let zoomify = 11;
    assert!(!lib.mods.ready().unwrap()[zoomify].enabled);
    assert_eq!(
        lib.accept_label(Page::Mods, ids::installed(zoomify)),
        Some(Str::LibTurnOn)
    );
    assert_eq!(
        lib.activate(Page::Mods, ids::installed(zoomify)),
        Effect::Nothing
    );
    settle(&mut lib, &svc, Some(Page::Mods));
    assert!(lib.mods.ready().unwrap()[zoomify].enabled);
    assert_eq!(
        lib.accept_label(Page::Mods, ids::installed(zoomify)),
        Some(Str::LibTurnOff)
    );
}

#[test]
fn removing_asks_first_and_only_yes_removes() {
    let (mut lib, svc) = opened(Page::Mods);
    assert_eq!(
        lib.activate(Page::Mods, ids::mod_remove(1)),
        Effect::Nothing
    );
    // What removing it would do comes first, then the question.
    let effects = settle(&mut lib, &svc, Some(Page::Mods));
    let Some(Effect::Ask(confirm)) = effects.into_iter().find(|e| matches!(e, Effect::Ask(_)))
    else {
        panic!("no question");
    };
    assert_eq!(
        confirm,
        Confirm::RemoveMod(RemoveInfo {
            id: "sodium".into(),
            name: "Sodium".into(),
            needed_by: Vec::new(),
            orphans: vec!["Indium".into()],
        })
    );
    assert!(LibraryState::has_alt(&confirm));
    // Asking alone queues nothing.
    assert!(lib.take_requests().is_empty());
    lib.confirmed(&confirm);
    let effects = settle(&mut lib, &svc, Some(Page::Mods));
    assert!(effects.contains(&Effect::Toast(ToastKind::Info, Str::LibModRemoved)));
    let mods = lib.mods.ready().unwrap();
    assert_eq!(mods.len(), 14);
    assert!(mods.iter().all(|m| m.id != "sodium"));
}

#[test]
fn deleting_a_world_asks_and_backing_up_says_where() {
    let (mut lib, svc) = opened(Page::Worlds);
    assert_eq!(
        lib.rows(Page::Worlds, BACK)[0],
        vec![
            ids::world(0),
            ids::world_edit(0),
            ids::world_backup(0),
            ids::world_send(0),
            ids::world_delete(0)
        ]
    );
    // „Kopie” opens the world's copies, „Zrób kopię” on top; a copy made says where and the list is read again.
    assert_eq!(
        lib.activate(Page::Worlds, ids::world_backup(2)),
        Effect::Open(Page::Backups)
    );
    lib.open(Page::Backups);
    settle(&mut lib, &svc, Some(Page::Backups));
    assert_eq!(
        lib.rows(Page::Backups, BACK),
        vec![
            vec![ids::BACKUP_MAKE],
            vec![ids::backup(0), ids::backup_delete(0)],
            vec![ids::backup(1), ids::backup_delete(1)],
            vec![BACK]
        ]
    );
    assert_eq!(lib.backups.ready().unwrap()[0].world, "hardcore-3");
    lib.activate(Page::Backups, ids::BACKUP_MAKE);
    let effects = settle(&mut lib, &svc, Some(Page::Backups));
    assert_eq!(
        effects,
        vec![
            Effect::Saved("instances/main/backups/hardcore-3.zip".into()),
            Effect::Nothing
        ]
    );
    // „Przywróć” adds a world (the list of Światy read again); „Usuń” asks first.
    lib.activate(Page::Backups, ids::backup(1));
    let effects = settle(&mut lib, &svc, Some(Page::Backups));
    assert!(
        effects.contains(&Effect::Toast(ToastKind::Info, Str::LibBackupRestored)),
        "{effects:?}"
    );
    let Effect::Ask(confirm @ Confirm::DeleteBackup { .. }) =
        lib.activate(Page::Backups, ids::backup_delete(0))
    else {
        panic!("no question");
    };
    lib.confirmed(&confirm);
    let effects = settle(&mut lib, &svc, Some(Page::Backups));
    assert!(
        effects.contains(&Effect::Toast(ToastKind::Info, Str::LibBackupDeleted)),
        "{effects:?}"
    );
    let Effect::Ask(confirm) = lib.activate(Page::Worlds, ids::world_delete(2)) else {
        panic!("no question");
    };
    lib.confirmed(&confirm);
    settle(&mut lib, &svc, Some(Page::Worlds));
    let worlds = lib.worlds.ready().unwrap();
    assert_eq!(worlds.len(), 4);
    assert!(worlds.iter().all(|w| w.name != "Hardcore #3"));
}

/// The delete question offers a way back: „Zachowaj i usuń” keeps the world in Zachowane światy (restorable into any
/// game; a world's backups are reached only from its own row, gone with it), then deletes it here, and says both; a
/// copy that fails deletes nothing (review: the dialog advised a copy and offered none).
#[test]
fn a_world_is_kept_and_deleted_from_the_delete_question() {
    let (mut lib, svc) = opened(Page::Worlds);
    let Effect::Ask(confirm) = lib.activate(Page::Worlds, ids::world_delete(2)) else {
        panic!("no question");
    };
    assert!(LibraryState::has_alt(&confirm));
    lib.confirmed_alt(&confirm);
    let requests = lib.take_requests();
    let [Request::Act(act @ Act::DeleteWorld { keep: true, .. })] = &requests[..] else {
        panic!("{requests:?}");
    };
    let act = act.clone();
    let mut said = Vec::new();
    for e in svc.serve(Request::Act(act.clone())) {
        said.push(lib.on_event(e, Some(Page::Worlds), BACK));
    }
    assert!(
        said.contains(&Effect::Toast(ToastKind::Info, Str::LibWorldKeptDeleted)),
        "{said:?}"
    );
    assert!(lib.take_requests().contains(&Request::KeptWorlds));
    lib.ask(Request::Worlds {
        instance: "main".into(),
    });
    settle(&mut lib, &svc, Some(Page::Worlds));
    let worlds = lib.worlds.ready().unwrap();
    assert_eq!(worlds.len(), 4);
    assert!(worlds.iter().all(|w| w.name != "Hardcore #3"));
    // The same world again: gone, so it cannot be kept and the act ends failed, not as a delete done.
    let events = svc.serve(Request::Act(act));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Answer(_, Outcome::Failed(_)))),
        "{events:?}"
    );
}

/// „Wczytaj z pliku” with no files: „Otwórz folder” first (its first folder, Pobrane), where a folder opens; none
/// where it cannot.
#[test]
fn the_skin_file_page_opens_its_folder() {
    let (mut lib, _svc) = opened(Page::SkinFiles);
    lib.import_dirs = vec!["/home/gracz/Pobrane".into(), "/home/gracz/Obrazy".into()];
    lib.open_folders = true;
    assert_eq!(lib.rows(Page::SkinFiles, BACK)[0], vec![ids::SKIN_FOLDER]);
    lib.take_requests();
    assert_eq!(
        lib.activate(Page::SkinFiles, ids::SKIN_FOLDER),
        Effect::Nothing
    );
    assert_eq!(
        lib.take_requests(),
        vec![Request::Act(Act::OpenSkinFolder {
            path: "/home/gracz/Pobrane".into()
        })]
    );
    lib.open_folders = false;
    assert!(
        !lib.rows(Page::SkinFiles, BACK)
            .concat()
            .contains(&ids::SKIN_FOLDER)
    );
}

/// „Zrzuty ekranu”: the newest get a thumbnail as the list comes, A asks for the big one (once) and shows it,
/// „Usuń” asks first and the list is read again; „Otwórz folder” only where a folder can be opened.
#[test]
fn screenshots_show_thumbnails_one_big_and_are_removed_after_a_question() {
    let (mut lib, svc) = opened(Page::Worlds);
    lib.shots_game = "main".into();
    lib.open_folders = true;
    lib.open(Page::Screenshots);
    settle(&mut lib, &svc, Some(Page::Screenshots));
    let rows = lib.rows(Page::Screenshots, BACK);
    assert_eq!(rows[0], vec![ids::SHOTS_FOLDER]);
    assert_eq!(rows[1], vec![ids::shot(0), ids::shot_delete(0)]);
    assert_eq!(rows.len(), 1 + 4 + 1);
    let thumbs = (lib.shot_pics.iter())
        .filter(|((_, big), p)| !big && p.is_some())
        .count();
    assert_eq!(thumbs, 4);
    assert_eq!(lib.shot_at, None);
    lib.activate(Page::Screenshots, ids::shot(1));
    settle(&mut lib, &svc, Some(Page::Screenshots));
    assert_eq!(lib.shot_at, Some(1));
    let name = lib.shots.ready().unwrap()[1].name.clone();
    let big = lib
        .shot_pics
        .get(&(name.clone(), true))
        .cloned()
        .flatten()
        .unwrap();
    assert_eq!((big.w, big.h), super::SHOT_BIG);
    let Effect::Ask(confirm @ Confirm::DeleteShot { .. }) =
        lib.activate(Page::Screenshots, ids::shot_delete(1))
    else {
        panic!("no question");
    };
    assert_eq!(confirm, Confirm::DeleteShot { name: name.clone() });
    lib.confirmed(&confirm);
    let effects = settle(&mut lib, &svc, Some(Page::Screenshots));
    assert!(
        effects.contains(&Effect::Toast(ToastKind::Info, Str::LibShotDeleted)),
        "{effects:?}"
    );
    assert_eq!(lib.shot_at, None);
    lib.open_folders = false;
    assert_eq!(
        lib.rows(Page::Screenshots, BACK)[0],
        vec![ids::shot(0), ids::shot_delete(0)]
    );
}

#[test]
fn minecraft_versions_compare_number_by_number_and_pre_versions_come_first() {
    use std::cmp::Ordering::*;
    let cmp = compare_versions;
    assert_eq!(cmp("1.9", "1.21"), Some(Less));
    assert_eq!(cmp("1.21", "1.21.4"), Some(Less));
    assert_eq!(cmp("1.21.4", "26.3"), Some(Less));
    assert_eq!(cmp("26.3", "26.1"), Some(Greater));
    assert_eq!(cmp("1.21", "1.21.0"), Some(Equal));
    assert_eq!(cmp("26.3", "26.3"), Some(Equal));
    // Mojang's order inside one version: snapshot, pre-release, release candidate, release.
    assert_eq!(cmp("26.4-snapshot-2", "26.4-pre-1"), Some(Less));
    assert_eq!(cmp("1.21.5-pre1", "1.21.5-rc1"), Some(Less));
    assert_eq!(cmp("1.21.5-rc2", "1.21.5"), Some(Less));
    assert_eq!(cmp("1.14 Pre-Release 2", "1.14"), Some(Less));
    assert_eq!(cmp("26.4-snapshot-1", "26.3"), Some(Greater));
    // Old weekly snapshots and unknown names cannot be placed: sending there asks.
    assert_eq!(cmp("25w14a", "1.21.4"), None);
    assert_eq!(cmp("26", "26.3"), None);
    assert_eq!(cmp("b1.7.3", "1.8.9"), None);
    let world = |v: &str, storage: Option<i64>| World {
        minecraft: v.into(),
        storage,
        ..fake::FakeWorlds::default().worlds("main").unwrap()[0].clone()
    };
    let to = |v: &str| Instance {
        id: "x".into(),
        name: Text::new("x", "x"),
        minecraft: v.into(),
        loader: Loader::Fabric,
        mods: 0,
        last_played: None,
        pack: None,
        own: false,
        pad: None,
        split: None,
        voice_chat: false,
        retired_note: false,
        follows: None,
        neoforge_beta: false,
        moved_note: None,
        made: true,
        icon: Default::default(),
    };
    // Never to an older game; a newer one upgrades it; one that cannot be compared asks.
    let fit = |w: &World, from: &str, t: &str| LibraryState::target_fit(w, from, &to(t));
    assert_eq!(fit(&world("26.3", None), "26.3", "1.21.4"), None);
    assert_eq!(
        fit(&world("26.3", None), "26.3", "26.3"),
        Some(TargetFit::Same)
    );
    assert_eq!(
        fit(&world("1.21.4", None), "1.21.4", "26.3"),
        Some(TargetFit::Newer)
    );
    assert_eq!(
        fit(&world("1.21.4", None), "1.21.4", "my-build"),
        Some(TargetFit::Unknown)
    );
    // A game not made yet gets the newest release.
    assert_eq!(
        fit(&world("26.3", None), "26.3", ""),
        Some(TargetFit::Newer)
    );
    // No Version.Name (before 15w32a): dated by its game within its format. An Anvil world of a 1.7.10 game goes to
    // 1.8.9 and 26.3, not to 1.6.4; a McRegion world of b1.7.3 goes to 1.0 (which converts it) and never to a1.2.6.
    let anvil = world("", Some(19133));
    assert_eq!(fit(&anvil, "1.7.10", "1.6.4"), None);
    assert_eq!(fit(&anvil, "1.7.10", "1.7.10"), Some(TargetFit::Same));
    assert_eq!(fit(&anvil, "1.7.10", "1.8.9"), Some(TargetFit::Newer));
    let region = world("", Some(19132));
    assert_eq!(fit(&region, "b1.7.3", "a1.2.6"), None);
    assert_eq!(fit(&region, "b1.7.3", "1.0"), Some(TargetFit::Newer));
    assert_eq!(fit(&region, "b1.7.3", "b1.7.3"), Some(TargetFit::Same));
    // An Alpha-format world (no storage tag) of a1.2.6 to Beta: newer; to Classic: never.
    assert_eq!(
        fit(&world("", None), "a1.2.6", "b1.7.3"),
        Some(TargetFit::Newer)
    );
    assert_eq!(fit(&world("", None), "a1.2.6", "c0.30_01c"), None);
}

/// A world goes only to a game at least as new as the version it was last played in; the same
/// version copies or moves at once, a newer one copies at once (its row says the game upgrades the copy) and asks
/// before a move, with the note that the old version will not open it afterwards.
#[test]
fn a_world_goes_only_to_a_game_as_new_and_a_move_to_a_newer_one_asks_first() {
    let (mut lib, svc) = opened(Page::Worlds);
    assert_eq!(
        lib.rows(Page::Worlds, BACK)[0],
        vec![
            ids::world(0),
            ids::world_edit(0),
            ids::world_backup(0),
            ids::world_send(0),
            ids::world_delete(0)
        ]
    );
    assert_eq!(
        lib.activate(Page::Worlds, ids::world_send(0)),
        Effect::Open(Page::WorldTarget)
    );
    lib.open(Page::WorldTarget);
    settle(&mut lib, &svc, Some(Page::WorldTarget));
    // „Nowy świat” is a 26.3 world: Przygoda (1.21.4) and Klasyka (1.8.9) are older, so not offered.
    let targets: Vec<&str> = lib.targets().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(targets, ["optymalizacja"]);
    assert_eq!(
        lib.rows(Page::WorldTarget, BACK)[0],
        vec![ids::target(0), ids::target_move(0)]
    );
    // Same version: copied at once, and the page closes with a toast.
    assert_eq!(
        lib.activate(Page::WorldTarget, ids::target(0)),
        Effect::Nothing
    );
    let effects = settle(&mut lib, &svc, Some(Page::WorldTarget));
    assert_eq!(
        effects[0],
        Effect::Leave(Page::WorldTarget, Str::LibWorldCopied)
    );
    // „Labirynt” is a 1.21.4 world: Szybka gra (26.3) and Przygoda (1.21.4); Klasyka 1.8 still not.
    let at = (lib.worlds.ready().unwrap().iter())
        .position(|w| w.id == "labirynt")
        .unwrap();
    lib.activate(Page::Worlds, ids::world_send(at));
    let targets: Vec<&str> = lib.targets().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(targets, ["optymalizacja", "przygoda"]);
    // A move to the newer game asks first, with both versions named.
    let ask = lib.activate(Page::WorldTarget, ids::target_move(0));
    let Effect::Ask(confirm) = ask else {
        panic!("{ask:?}");
    };
    assert_eq!(
        confirm,
        Confirm::UpgradeTarget {
            world: "Mapa przygodowa – Labirynt".into(),
            target: "optymalizacja".into(),
            from: "1.21.4".into(),
            to: "26.3".into(),
        }
    );
    assert!(lib.take_requests().is_empty(), "nothing moves before Tak");
    lib.confirmed(&confirm);
    let effects = settle(&mut lib, &svc, Some(Page::WorldTarget));
    assert_eq!(
        effects[0],
        Effect::Leave(Page::WorldTarget, Str::LibWorldMoved)
    );
    lib.open(Page::Worlds);
    settle(&mut lib, &svc, Some(Page::Worlds));
    assert!(
        (lib.worlds.ready().unwrap().iter()).all(|w| w.id != "labirynt"),
        "moved"
    );
    // A copy to the newer game needs no upgrade question (the world stays here as it is); that game has a world of
    // the same name already, so it asks only that (never over it).
    lib.activate(Page::Worlds, ids::world_send(0));
    assert!(matches!(
        lib.activate(Page::WorldTarget, ids::target(0)),
        Effect::Ask(Confirm::WorldThere {
            moving: false,
            fit: TargetFit::Same,
            ..
        })
    ));
}

#[test]
fn playergency_servers_come_first_in_their_own_order() {
    let (lib, _) = opened(Page::Servers);
    let names: Vec<&str> = (lib.servers.ready().unwrap().iter())
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        names,
        ["pg-survival", "pg-lobby", "home", "creative", "old"]
    );
    // No chooser (the game was picked in Serwery's list): „Dodaj serwer” first.
    assert_eq!(lib.rows(Page::Servers, BACK)[0], vec![ids::SERVER_ADD]);
}

#[test]
fn the_server_form_adds_and_edits_and_wants_an_address() {
    let (mut lib, svc) = opened(Page::Servers);
    assert_eq!(
        lib.activate(Page::Servers, ids::SERVER_ADD),
        Effect::Open(Page::ServerForm)
    );
    assert_eq!(
        lib.rows(Page::ServerForm, BACK),
        vec![
            vec![ids::SERVER_NAME],
            vec![ids::SERVER_ADDRESS],
            vec![ids::SERVER_SAVE],
            vec![BACK]
        ]
    );
    assert_eq!(
        lib.activate(Page::ServerForm, ids::SERVER_SAVE),
        Effect::Toast(ToastKind::Warning, Str::LibServerNeedsAddress)
    );
    lib.field_mut(Page::ServerForm, ids::SERVER_NAME)
        .unwrap()
        .type_str("Dom Zosi");
    assert_eq!(
        lib.submit(Page::ServerForm, ids::SERVER_NAME),
        Effect::Focus(ids::SERVER_ADDRESS),
        "Enter on the name goes on to the address"
    );
    lib.field_mut(Page::ServerForm, ids::SERVER_ADDRESS)
        .unwrap()
        .type_str(" mc.zosia.pl ");
    assert_eq!(
        lib.submit(Page::ServerForm, ids::SERVER_ADDRESS),
        Effect::Nothing
    );
    let effects = settle(&mut lib, &svc, Some(Page::ServerForm));
    assert!(effects.contains(&Effect::Leave(Page::ServerForm, Str::LibServerSaved)));
    let added = lib
        .servers
        .ready()
        .unwrap()
        .iter()
        .find(|s| s.name == "Dom Zosi");
    assert_eq!(added.map(|s| s.address.as_str()), Some("mc.zosia.pl"));

    // Editing: the form comes filled in; a name left empty takes the address.
    let i = lib
        .servers
        .ready()
        .unwrap()
        .iter()
        .position(|s| s.id == "home")
        .unwrap();
    assert_eq!(
        lib.activate(Page::Servers, ids::server_edit(i)),
        Effect::Open(Page::ServerForm)
    );
    assert_eq!(
        lib.field(Page::ServerForm, ids::SERVER_ADDRESS)
            .map(TextEdit::text),
        Some("192.168.1.20:25565")
    );
    lib.field_mut(Page::ServerForm, ids::SERVER_NAME)
        .unwrap()
        .set_text("");
    lib.activate(Page::ServerForm, ids::SERVER_SAVE);
    settle(&mut lib, &svc, Some(Page::ServerForm));
    let home = lib
        .servers
        .ready()
        .unwrap()
        .iter()
        .find(|s| s.id == "home")
        .unwrap();
    assert_eq!(home.name, "192.168.1.20:25565");
}

#[test]
fn the_search_runs_on_its_enter_or_done_with_what_was_typed() {
    let (mut lib, svc) = opened(Page::Mods);
    lib.tab(Page::Mods, true);
    settle(&mut lib, &svc, Some(Page::Mods));
    let all = lib.hits.ready().map_or(0, Vec::len);
    lib.field_mut(Page::Mods, ids::SEARCH)
        .unwrap()
        .type_str("sodium");
    assert_eq!(lib.query, "", "typing alone does not search");
    lib.finish(Page::Mods, ids::SEARCH);
    settle(&mut lib, &svc, Some(Page::Mods));
    assert_eq!(lib.query, "sodium");
    let hits = lib.hits.ready().unwrap();
    assert!(
        !hits.is_empty() && hits.len() < all,
        "{} of {all}",
        hits.len()
    );
    lib.field_mut(Page::Mods, ids::SEARCH).unwrap().set_text("");
    lib.submit(Page::Mods, ids::SEARCH);
    settle(&mut lib, &svc, Some(Page::Mods));
    assert_eq!(
        lib.hits.ready().map_or(0, Vec::len),
        all,
        "empty: the most popular"
    );
    assert_eq!(lib.activate(Page::Mods, ids::SEARCH), Effect::Nothing);
}

#[test]
fn the_version_filter_shows_one_kind_newest_first() {
    let (mut lib, svc) = opened(Page::Versions);
    let ids_of = |lib: &LibraryState| -> Vec<String> {
        lib.shown_versions()
            .iter()
            .map(|(v, _)| v.id.clone())
            .collect()
    };
    let releases = ids_of(&lib);
    assert_eq!(releases.len(), 14);
    assert_eq!(releases[0], "26.3");
    assert!(
        lib.shown_versions()
            .iter()
            .all(|(v, _)| v.kind == VersionKind::Release)
    );
    lib.tab(Page::Versions, true);
    assert_eq!(ids_of(&lib)[0], "26.4-snapshot-3");
    assert_eq!(ids_of(&lib).len(), 4);
    // The rows follow the filter (the tabs, Loader, Wersja loadera, the versions, back).
    assert_eq!(lib.rows(Page::Versions, BACK).len(), 1 + 1 + 1 + 4 + 1);
    // Choosing one with the loader shown changes the instance.
    lib.activate(Page::Versions, ids::version(1));
    let effects = settle(&mut lib, &svc, Some(Page::Versions));
    assert!(effects.contains(&Effect::SaveVersion {
        instance: "main".into(),
        version: "26.4-snapshot-2".into(),
        fabric: Some("0.17.3".into()),
        loader: Loader::Fabric,
    }));
}

/// Quilt on Wersja gry: the loader row steps Fabric, Vanilla, Quilt; with Quilt shown
/// only the versions it is offered for are listed (26.3), and the choice saves Quilt's loader.
#[test]
fn quilt_lists_only_its_versions_and_saves_a_quilt_game() {
    let (mut lib, svc) = opened(Page::Versions);
    assert_eq!(lib.shown_loader(), Loader::Fabric);
    lib.adjust(Page::Versions, ids::LOADER, true);
    assert_eq!(lib.shown_loader(), Loader::Vanilla);
    lib.adjust(Page::Versions, ids::LOADER, true);
    assert_eq!(lib.shown_loader(), Loader::Quilt);
    let shown: Vec<String> = (lib.shown_versions().iter())
        .map(|(v, _)| v.id.clone())
        .collect();
    // Every version Quilt lists, not only 26.3 where our mod runs on Quilt.
    assert_eq!(shown[0], "26.3");
    assert!(
        shown.iter().any(|v| v == "1.20.1") && !shown.iter().any(|v| v == "1.12.2"),
        "{shown:?}"
    );
    lib.activate(Page::Versions, ids::version(0));
    let effects = settle(&mut lib, &svc, Some(Page::Versions));
    assert!(
        effects.contains(&Effect::SaveVersion {
            instance: "main".into(),
            version: "26.3".into(),
            fabric: Some("0.30.2".into()),
            loader: Loader::Quilt,
        }),
        "{effects:?}"
    );
    assert_eq!(
        lib.versions.ready().map(|v| v.current.clone()),
        Some(("26.3".to_string(), Loader::Quilt))
    );
    // Left steps back: Quilt to Vanilla.
    lib.adjust(Page::Versions, ids::LOADER, false);
    assert_eq!(lib.shown_loader(), Loader::Vanilla);
}

/// NeoForge on Wersja gry: the loader row's choice before Forge (Left from Fabric twice); only the
/// versions NeoForge is offered for are listed, and the choice saves the NeoForge version this release pins. Forge, the
/// last choice, lists only the versions Forge's listing has.
#[test]
fn neoforge_lists_only_its_versions_and_saves_a_neoforge_game() {
    let (mut lib, svc) = opened(Page::Versions);
    assert_eq!(lib.shown_loader(), Loader::Fabric);
    lib.adjust(Page::Versions, ids::LOADER, false);
    assert_eq!(lib.shown_loader(), Loader::Forge);
    let forge: Vec<String> = (lib.shown_versions().iter())
        .map(|(v, _)| v.id.clone())
        .collect();
    assert!(
        !forge.is_empty()
            && forge
                .iter()
                .all(|v| ["1.20.1", "1.12.2", "1.7.10"].contains(&v.as_str())),
        "{forge:?}"
    );
    lib.adjust(Page::Versions, ids::LOADER, false);
    assert_eq!(lib.shown_loader(), Loader::NeoForge);
    let shown: Vec<String> = (lib.shown_versions().iter())
        .map(|(v, _)| v.id.clone())
        .collect();
    assert!(
        !shown.is_empty() && shown.iter().all(|v| super::neoforge_offered(v)),
        "{shown:?}"
    );
    lib.activate(Page::Versions, ids::version(0));
    let effects = settle(&mut lib, &svc, Some(Page::Versions));
    let pin = pgl_core::neoforge::pinned(&shown[0]).unwrap_or("26.3.0.119");
    assert!(
        effects.contains(&Effect::SaveVersion {
            instance: "main".into(),
            version: shown[0].clone(),
            fabric: Some(pin.into()),
            loader: Loader::NeoForge,
        }),
        "{effects:?}"
    );
    assert_eq!(
        lib.versions.ready().map(|v| v.current.clone()),
        Some((shown[0].clone(), Loader::NeoForge))
    );
    // Only 26.4's pinned NeoForge is a beta: the UI says so there.
    assert!(super::neoforge_beta("26.4") && !super::neoforge_beta("1.21.4"));
}

/// A version before 1.14 is set with Ornithe's loader, with Fabric shown or not (the launcher
/// picks it, no choice for the player; to such a version was set vanilla).
#[test]
fn an_old_version_gets_ornithes_loader_even_with_vanilla_shown() {
    // Needs the unreleased modules' jars: runs in the `all-jars` build (the private workspace's tests).
    if !pgl_core::pad::ALL_JARS {
        return;
    }
    // A module not released in 1.0: its code stays and is tested with every module on (pgl_core::modules).
    pgl_core::modules::scoped(true, || {
        let (mut lib, svc) = opened(Page::Versions);
        let old = lib
            .shown_versions()
            .iter()
            .position(|(v, _)| v.id == "1.8.9")
            .unwrap();
        assert_eq!(lib.shown_loader(), Loader::Fabric);
        assert_eq!(
            lib.activate(Page::Versions, ids::version(old)),
            Effect::Nothing
        );
        assert!(lib.steps(Page::Versions, ids::LOADER));
        lib.adjust(Page::Versions, ids::LOADER, true);
        assert_eq!(lib.shown_loader(), Loader::Vanilla);
        lib.activate(Page::Versions, ids::version(old));
        // The choice comes back with its loader version for the state to save.
        let effects = settle(&mut lib, &svc, Some(Page::Versions));
        assert!(effects.contains(&Effect::SaveVersion {
            instance: "main".into(),
            version: "1.8.9".into(),
            fabric: Some("0.20.1".into()),
            loader: Loader::Fabric,
        }));
    });
}

/// Ready pack `k`'s card in the Library's slider: its game's card once installed.
fn card(lib: &LibraryState, k: usize) -> FocusId {
    let id = (lib.packs.ready().unwrap().get(k)).map(|p| p.id.clone());
    let slides = lib.slides();
    let at = (slides.iter())
        .position(|s| match s {
            Slide::Ready(x) => *x == k,
            Slide::Game(g) => lib.instance_of(g).and_then(|i| i.pack.clone()) == id,
        })
        .expect("no card");
    ids::slide(at)
}

/// The redesign: the Library's rows are Polecamy's three ready packs (Zainstaluj and Edytuj – its
/// list before the install– while not installed), the games three to a row (Ustaw and Edytuj each), then Nowa gra and Dodaj grę; Graj's slider
/// has the three ready packs; a pack installs after its question, and its tile then sets its game.
#[test]
fn the_library_lists_polecamy_then_the_games_and_a_pack_installs_after_its_question() {
    let (mut lib, svc) = opened(Page::Hub);
    let games = lib.instance_list().len();
    // The three of Polecamy; the VR pack is the VR section's, hidden while „Wsparcie VR” is off (the default).
    let packs = lib.recommended_count();
    assert_eq!(packs, 3);
    assert_eq!(lib.packs.ready().unwrap().len(), 4);
    let rows = lib.rows(Page::Hub, BACK);
    assert_eq!(
        rows[0],
        (0..packs)
            .flat_map(|i| [ids::tile_set(i), ids::tile_edit(i)])
            .collect::<Vec<_>>()
    );
    // „Stwórz własną paczkę” and „Dodaj grę” beside the heading of the player's games, above them (review 1.0
    // item 1).
    assert_eq!(rows[1], [ids::NEW_GAME, ids::ADD_GAME]);
    assert_eq!(
        rows[2],
        [
            ids::tile_set(3),
            ids::tile_edit(3),
            ids::tile_set(4),
            ids::tile_edit(4),
            ids::tile_set(5),
            ids::tile_edit(5)
        ]
    );
    assert_eq!(rows.len(), 1 + games.div_ceil(TILES_PER_ROW) + 2);
    assert!(
        !rows.concat().iter().any(|id| id.name == "slide"),
        "no slider here"
    );
    assert_eq!(lib.slides().len(), packs, "Graj's slider: the ready packs");
    assert!(lib.slides().iter().all(|s| matches!(s, Slide::Ready(_))));
    assert_eq!(
        lib.accept_label(Page::Hub, ids::tile_set(3)),
        Some(Str::LibSet)
    );
    assert_eq!(
        lib.activate(Page::Hub, ids::tile_set(3)),
        Effect::Favourite(Some("main".into()))
    );
    assert_eq!(
        lib.accept_label(Page::Hub, ids::tile_set(0)),
        Some(Str::VerbInstall)
    );
    assert!(matches!(
        lib.activate(Page::Hub, ids::tile_set(0)),
        Effect::Ask(Confirm::InstallPack(_))
    ));
    assert!(lib.accepts(Page::Hub, card(&lib, 2)));
    assert_eq!(
        lib.accept_label(Page::Hub, card(&lib, 2)),
        Some(Str::VerbInstall)
    );
    let Effect::Ask(confirm) = lib.activate(Page::Hub, card(&lib, 0)) else {
        panic!("no question");
    };
    let Confirm::InstallPack(pack) = &confirm else {
        panic!("{confirm:?}");
    };
    assert_eq!(pack.id, "shadery");
    assert!(lib.take_requests().is_empty(), "asking alone sends nothing");
    lib.confirmed(&confirm);
    let effects = settle(&mut lib, &svc, Some(Page::Hub));
    // A game of its own, chosen at once; the app saves and refreshes.
    assert!(effects.contains(&Effect::InstancesChanged(Str::LibPackInstalled)));
    assert_eq!(lib.mods_busy, None);
    assert_eq!(lib.instance, "shadery");
    assert_eq!(
        lib.instance_of("shadery").and_then(|i| i.pack.as_deref()),
        Some("shadery")
    );
    // Its Mody on Przeglądaj says our pad mod is there, at the top.
    lib.open(Page::Mods);
    settle(&mut lib, &svc, Some(Page::Mods));
    if lib.mods_tab != ModsTab::Browse {
        lib.tab(Page::Mods, true);
        settle(&mut lib, &svc, Some(Page::Mods));
    }
    assert!(lib.our_mods_shown());
    assert!(
        lib.rows(Page::Mods, BACK)
            .contains(&vec![ids::OUR_PAD, ids::PAD_CONTROLS])
    );
    lib.open(Page::Hub);
    settle(&mut lib, &svc, Some(Page::Hub));
    // Installed, the pack plays from Graj (it updates itself before Play): no Aktualizuj, no second copy; its
    // Library tile sets it and edits it.
    assert_eq!(lib.accept_label(Page::Hub, card(&lib, 0)), Some(Str::Play));
    assert_eq!(
        lib.activate(Page::Hub, card(&lib, 0)),
        Effect::Play("shadery".into())
    );
    assert_eq!(
        lib.rows(Page::Hub, BACK)[0][..2],
        [ids::tile_set(0), ids::tile_edit(0)]
    );
    assert_eq!(
        lib.activate(Page::Hub, ids::tile_set(0)),
        Effect::Favourite(Some("shadery".into()))
    );
    assert!(matches!(
        lib.activate(Page::Hub, ids::tile_edit(0)),
        Effect::Menu(CardMenu { ref instance, .. }) if instance == "shadery"
    ));
}

/// Ready packs update by themselves: Play of a pack's game asks for its sync first (only that
/// pack's card says so) and the answer lets the Play go on, also when it failed; the default
/// game and own games never sync.
#[test]
fn a_ready_packs_game_is_synced_before_play_and_others_are_not() {
    let (mut lib, svc) = opened(Page::Hub);
    let Effect::Ask(confirm) = lib.activate(Page::Hub, card(&lib, 0)) else {
        panic!("no question");
    };
    lib.confirmed(&confirm);
    settle(&mut lib, &svc, Some(Page::Hub));
    assert!(!lib.sync_pack("main"));
    assert!(!lib.sync_pack("nope"));
    assert!(lib.take_requests().is_empty());
    assert!(lib.sync_pack("shadery"));
    assert!(matches!(lib.pack_state(0), PackState::Installing(_)));
    let requests = lib.take_requests();
    assert!(
        matches!(&requests[..], [Request::Act(Act::SyncPack { instance, pack, items })]
            if instance == "shadery" && pack == "shadery" && !items.is_empty()),
        "{requests:?}"
    );
    let mut effects = Vec::new();
    for r in requests {
        for e in svc.serve(r) {
            effects.push(lib.on_event(e, None, BACK));
        }
    }
    assert_eq!(
        effects.last(),
        Some(&Effect::PackSynced {
            instance: "shadery".into(),
            failed: None
        })
    );
    assert_eq!(lib.pack_state(0), PackState::Installed);
    assert_eq!(lib.mods_busy, None);
    let Request::Act(act) = ({
        lib.sync_pack("shadery");
        lib.take_requests().remove(0)
    }) else {
        panic!()
    };
    assert_eq!(
        lib.on_event(
            Event::Answer(act, Outcome::Failed("sieć".into())),
            None,
            BACK
        ),
        Effect::PackSynced {
            instance: "shadery".into(),
            failed: Some("sieć".into())
        }
    );
}

#[test]
fn only_the_pack_being_installed_says_how_far_and_an_installed_one_says_so() {
    let (mut lib, svc) = opened(Page::Hub);
    assert_eq!(lib.pack_state(0), PackState::NotInstalled);
    let Effect::Ask(confirm) = lib.activate(Page::Hub, card(&lib, 0)) else {
        panic!("no question");
    };
    lib.confirmed(&confirm);
    lib.on_event(
        Event::Progress(ModProgress { done: 1, total: 4 }),
        Some(Page::Hub),
        BACK,
    );
    assert_eq!(
        lib.pack_state(0),
        PackState::Installing(ModProgress { done: 1, total: 4 })
    );
    for i in 1..5 {
        assert_eq!(lib.pack_state(i), PackState::NotInstalled, "pack {i}");
        assert_eq!(lib.pack_verb(i), Str::VerbInstall, "pack {i}");
    }
    settle(&mut lib, &svc, Some(Page::Hub));
    assert_eq!(lib.pack_state(0), PackState::Installed);
    assert_ne!(lib.pack_verb(0), Str::VerbInstall);
    assert_eq!(lib.pack_state(1), PackState::NotInstalled);
    // An install that ends with a note (what it skipped) leaves the pack installed too, and
    // the next pack's progress is its own.
    let Effect::Ask(confirm) = lib.activate(Page::Hub, card(&lib, 1)) else {
        panic!("no question");
    };
    lib.confirmed(&confirm);
    assert!(matches!(lib.pack_state(1), PackState::Installing(_)));
    assert_eq!(lib.pack_state(0), PackState::Installed);
    let pack = lib.packs.ready().unwrap()[1].clone();
    lib.take_requests();
    lib.on_event(
        Event::Answer(
            Act::NewPackInstance {
                pack: Box::new(pack),
            },
            Outcome::Note("pominięto: X".into()),
        ),
        Some(Page::Hub),
        BACK,
    );
    let mut list = fake::instances();
    list.push(Instance {
        id: "shadery-plynne".into(),
        pack: Some("shadery-plynne".into()),
        minecraft: packs::PACKS_MINECRAFT.into(),
        ..list[0].clone()
    });
    lib.on_event(Event::Instances(Ok(list)), Some(Page::Hub), BACK);
    assert_eq!(lib.pack_state(1), PackState::Installed);
}

/// Packs v2: the support switches (shown in Ustawienia since the redesign their logic kept
/// on the hub): „Wsparcie pada” off is sent to every game at once and greys out „Podzielony ekran” (A says why);
/// each change is saved by the app. In a game of the player's own „Od Playergency” lists the split row too, and
/// with the global switch off its rows say why instead of switching.
#[test]
fn the_pad_and_split_switches_and_their_rows_in_an_own_game() {
    let (mut lib, svc) = opened(Page::Hub);
    // Not in the Library any more: Ustawienia has them (`state`'s settings tests).
    assert!(
        !(lib.rows(Page::Hub, BACK).concat())
            .iter()
            .any(|id| is_support_switch(*id))
    );
    assert!(lib.pad_support && lib.split_on());
    assert_eq!(
        lib.accept_label(Page::Hub, ids::PAD_SUPPORT),
        Some(Str::LibTurnOff)
    );
    assert_eq!(
        lib.activate(Page::Hub, ids::SPLIT_SUPPORT),
        Effect::Switched
    );
    assert!(!lib.split_on() && lib.pad_support);
    assert_eq!(
        lib.activate(Page::Hub, ids::SPLIT_SUPPORT),
        Effect::Switched
    );
    lib.take_requests();
    assert_eq!(lib.activate(Page::Hub, ids::PAD_SUPPORT), Effect::Switched);
    assert_eq!(
        lib.take_requests(),
        [Request::Act(Act::SetPadSupport { on: false })]
    );
    assert!(!lib.split_on());
    assert_eq!(lib.accept_label(Page::Hub, ids::SPLIT_SUPPORT), None);
    assert_eq!(
        lib.activate(Page::Hub, ids::SPLIT_SUPPORT),
        Effect::Toast(ToastKind::Info, Str::LibSplitNeedsPad)
    );
    // An own game's „Od Playergency”: pad and split rows; both refuse while the pad is off.
    lib.open(Page::NewGame);
    settle(&mut lib, &svc, Some(Page::NewGame));
    lib.new_game.name.set_text("Moja");
    lib.activate(Page::NewGame, ids::NEW_CREATE);
    settle(&mut lib, &svc, Some(Page::NewGame));
    lib.choose("moja", None);
    lib.open(Page::Mods);
    settle(&mut lib, &svc, Some(Page::Mods));
    if lib.mods_tab != ModsTab::Browse {
        lib.tab(Page::Mods, true);
        settle(&mut lib, &svc, Some(Page::Mods));
    }
    let rows = lib.rows(Page::Mods, BACK);
    assert!(rows.contains(&vec![ids::OUR_SPLIT]), "{rows:?}");
    assert_eq!(
        lib.activate(Page::Mods, ids::OUR_PAD),
        Effect::Toast(ToastKind::Info, Str::LibPadSupportOff)
    );
    assert_eq!(
        lib.activate(Page::Mods, ids::OUR_SPLIT),
        Effect::Toast(ToastKind::Info, Str::LibSplitNeedsPad)
    );
    lib.pad_support = true;
    lib.take_requests();
    assert_eq!(lib.activate(Page::Mods, ids::OUR_SPLIT), Effect::Nothing);
    assert_eq!(
        lib.take_requests(),
        [Request::Act(Act::SetSplit {
            instance: "moja".into(),
            on: false
        })]
    );
}

/// Packs v2: at the first list a retired pack's game is kept as the player's own (its title
/// kept); Moje gry shows its one-time note and asks for the notes to go.
#[test]
fn a_retired_packs_game_becomes_the_players_own_and_moje_gry_says_so_once() {
    let dir = tempfile::tempdir().unwrap();
    let layout = pgl_core::Layout::new(dir.path());
    let mut cfg = pgl_core::InstanceConfig::new("wydajnosc", "26.3");
    cfg.pack = Some("wydajnosc".into());
    pgl_core::instance::create(&layout, &cfg).unwrap();
    let store = crate::library::instances::GameInstances::new(
        crate::library::instances::GameDirs::core(layout.clone()),
        std::sync::Arc::new(crate::library::LangCell::default()),
    );
    let mut svc = Services::fake();
    svc.instances = std::sync::Arc::new(store);
    let events = svc.serve(Request::Instances);
    let Some(Event::Instances(Ok(list))) = events.first() else {
        panic!("{events:?}");
    };
    let kept = list.iter().find(|i| i.id == "wydajnosc").unwrap();
    assert!(
        kept.own && kept.pack.is_none() && kept.retired_note,
        "{kept:?}"
    );
    assert_eq!(kept.name.pl, "Wydajność");
    let mut lib = LibraryState::new("main");
    lib.on_event(
        Event::Instances(Ok(list.clone())),
        Some(Page::Instances),
        BACK,
    );
    assert_eq!(lib.take_requests(), [Request::Act(Act::ForgetRetiredNotes)]);
    svc.serve(Request::Act(Act::ForgetRetiredNotes));
    let again = svc.serve(Request::Instances);
    let Some(Event::Instances(Ok(list))) = again.first() else {
        panic!();
    };
    assert!(!list.iter().any(|i| i.retired_note));
}

/// „Rozdzielczość gry” on the split page: in gaming mode only, about the game player 1 starts on; the arrows step it,
/// A goes round, and it is kept by the game's id.
#[test]
fn the_split_page_sizes_player_ones_game_in_gaming_mode() {
    let (mut lib, svc) = opened(Page::Split);
    for e in svc.serve(Request::Instances) {
        lib.on_event(e, Some(Page::Split), BACK);
    }
    let shown = |lib: &LibraryState| {
        lib.rows(Page::Split, BACK)
            .concat()
            .contains(&ids::SPLIT_RES)
    };
    assert!(!shown(&lib), "not on a desktop");
    lib.game_screen = Some((640, 480));
    assert!(!shown(&lib), "nothing smaller to offer");
    lib.game_screen = Some((3840, 2160));
    assert!(shown(&lib));
    let seed = lib.split_seed().unwrap().id.clone();
    assert_eq!(seed, lib.instance);
    lib.adjust(Page::Split, ids::SPLIT_RES, true);
    assert!(
        lib.game_height.is_empty(),
        "the screen's own is the largest"
    );
    lib.adjust(Page::Split, ids::SPLIT_RES, false);
    lib.adjust(Page::Split, ids::SPLIT_RES, false);
    assert_eq!(lib.game_size(&seed), Some((2560, 1440)));
    assert_eq!(lib.game_height.len(), 1);
    // A: on to 1080p (half the screen, the last), then the screen's own again.
    for want in [Some((1920, 1080)), None] {
        assert_eq!(
            lib.activate(Page::Split, ids::SPLIT_RES),
            Effect::SplitLayout
        );
        assert_eq!(lib.game_size(&seed), want);
    }
    assert!(lib.game_height.is_empty());
    // Outside gaming mode a kept size counts for nothing.
    lib.set_game_height(&seed, Some(1080));
    lib.game_screen = None;
    assert_eq!(lib.game_size(&seed), None);
}

#[test]
fn split_screen_first_step_is_players_layout_for_two_and_next() {
    let (mut lib, _svc) = opened(Page::Split);
    assert_eq!(lib.players, 2);
    // „Gracze”, „Układ” (two players only), „Dalej”, Wstecz.
    assert_eq!(lib.rows(Page::Split, BACK).len(), 4);
    assert!(
        lib.rows(Page::Split, BACK)
            .concat()
            .contains(&ids::SPLIT_LAYOUT)
    );
    lib.adjust(Page::Split, ids::SPLIT_LAYOUT, true);
    assert!(lib.split_side_by_side);
    for _ in 0..5 {
        lib.adjust(Page::Split, ids::PLAYERS, true);
    }
    assert_eq!(lib.players, MAX_PLAYERS);
    assert_eq!(lib.rows(Page::Split, BACK).len(), 3, "no „Układ” for four");
    for _ in 0..5 {
        lib.adjust(Page::Split, ids::PLAYERS, false);
    }
    assert_eq!(lib.players, 2, "split screen starts at two");
    assert_eq!(
        lib.activate(Page::Split, ids::SPLIT_START),
        Effect::SplitNext
    );
}

/// The real skin service over a fixture jar (plain colours, the game's file layout).
fn game_skins(dir: &std::path::Path) -> Services {
    let jar = dir.join("26.3.jar");
    skins::fixture_jar(&jar, &["alex", "steve", "zuri"]).unwrap();
    let svc = Services::fake();
    let skins = skins::GameSkins::new(
        std::sync::Arc::new(move || Some(jar.clone())),
        dir,
        vec![dir.join("Pobrane")],
        svc.lang.clone(),
    );
    Services {
        skins: std::sync::Arc::new(skins),
        ..svc
    }
}

#[test]
fn skins_preview_picks_and_the_model_travels_to_apply() {
    let dir = tempfile::tempdir().unwrap();
    let svc = game_skins(dir.path());
    let mut lib = LibraryState::new("main");
    lib.open(Page::Skins);
    settle(&mut lib, &svc, Some(Page::Skins));
    let rows = lib.rows(Page::Skins, BACK);
    // „Skórka” and „Peleryna” on top, then the skins' own rows.
    assert_eq!(rows[0], vec![ids::tab(0), ids::tab(1)]);
    assert_eq!(rows[1], vec![ids::SKIN_MODEL]);
    assert_eq!(rows[rows.len() - 2], vec![ids::SKIN_FILE, ids::SKIN_APPLY]);
    // Nothing chosen yet: Steve first.
    assert_eq!(lib.previewed_skin().unwrap().id, "game:steve");
    // A previews Alex with its own model; the model row changes only the preview.
    lib.activate(Page::Skins, ids::skin(1));
    assert_eq!(lib.previewed_skin().unwrap().id, "game:alex");
    assert_eq!(lib.shown_model(), SkinModel::Slim);
    lib.adjust(Page::Skins, ids::SKIN_MODEL, true);
    assert_eq!(lib.shown_model(), SkinModel::Classic);
    lib.activate(Page::Skins, ids::SKIN_APPLY);
    let requests = lib.take_requests();
    assert!(
        matches!(&requests[..], [Request::Act(Act::ApplySkin { skin, model: SkinModel::Classic })]
            if skin.id == "game:alex"),
        "{requests:?}"
    );
    for r in requests {
        for e in svc.serve(r) {
            lib.on_event(e, Some(Page::Skins), BACK);
        }
    }
    settle(&mut lib, &svc, Some(Page::Skins));
    // Saved: Alex is the chosen one, worn with the classic arms, and Home shows it.
    let (skin, model) = lib.chosen_skin().unwrap();
    assert_eq!((skin.id.as_str(), model), ("game:alex", SkinModel::Classic));
    assert_eq!(lib.shown_model(), SkinModel::Classic);
}

#[test]
fn a_file_is_chosen_from_the_folders_and_previewed_first() {
    let dir = tempfile::tempdir().unwrap();
    let svc = game_skins(dir.path());
    std::fs::create_dir_all(dir.path().join("Pobrane")).unwrap();
    let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0x20, 0x40, 0x60, 0xff]));
    img.save(dir.path().join("Pobrane/rycerz.png")).unwrap();
    let mut lib = LibraryState::new("main");
    lib.open(Page::Skins);
    settle(&mut lib, &svc, Some(Page::Skins));
    assert_eq!(
        lib.activate(Page::Skins, ids::SKIN_FILE),
        Effect::Open(Page::SkinFiles)
    );
    lib.open(Page::SkinFiles);
    settle(&mut lib, &svc, Some(Page::SkinFiles));
    assert_eq!(lib.rows(Page::SkinFiles, BACK)[0], vec![ids::skin_file(0)]);
    lib.activate(Page::SkinFiles, ids::skin_file(0));
    let effects = settle(&mut lib, &svc, Some(Page::SkinFiles));
    assert_eq!(
        effects,
        vec![Effect::Leave(Page::SkinFiles, Str::LibSkinLoaded)]
    );
    let shown = lib.previewed_skin().unwrap();
    assert_eq!(
        (shown.name.pl.as_str(), shown.source),
        ("rycerz", SkinSource::File)
    );
    assert_eq!(shown.texture.at(9, 9), 0xff_20_40_60);
}

#[test]
fn without_the_game_only_the_file_is_offered() {
    let mut lib = LibraryState::new("main");
    let svc = Services::fake();
    lib.open(Page::Skins);
    settle(&mut lib, &svc, Some(Page::Skins));
    assert_eq!(
        lib.rows(Page::Skins, BACK),
        vec![
            vec![ids::tab(0), ids::tab(1)],
            vec![ids::SKIN_FILE],
            vec![BACK]
        ]
    );
    assert!(!lib.skins.ready().unwrap().game_installed);
}

#[test]
fn the_front_view_is_cut_from_the_texture() {
    let mut tex = SkinTexture::blank();
    tex.fill(8, 8, 8, 8, 0xff_11_22_33); // face
    tex.fill(40, 8, 8, 1, 0xff_ff_00_00); // a hat band over its top row
    tex.fill(44, 20, 4, 12, 0xff_00_ff_00); // right arm
    let classic = front_view(&tex, SkinModel::Classic);
    assert_eq!((classic.len(), classic[0].len()), (32, 16));
    assert_eq!(
        classic[0][4],
        Some(0xff_ff_00_00),
        "the hat lies over the face"
    );
    assert_eq!(classic[1][4], Some(0xff_11_22_33));
    assert_eq!(classic[8][0], Some(0xff_00_ff_00));
    assert_eq!(classic[0][0], None, "beside the head is transparent");
    let slim = front_view(&tex, SkinModel::Slim);
    assert_eq!(slim[0].len(), 14);
    assert_eq!(slim[8][0], Some(0xff_00_ff_00));
    assert_eq!(
        slim[1][3],
        Some(0xff_11_22_33),
        "the head moves in with the narrower arms"
    );
}

#[test]
fn search_filters_the_catalogue_and_marks_what_is_installed() {
    let mods = fake::FakeMods::default();
    let m = ContentKind::Mod;
    let all = mods.search("main", m, "", 0).unwrap().hits;
    assert_eq!(all.len(), 10);
    assert!(all.iter().find(|h| h.id == "sodium").unwrap().installed);
    assert!(!all.iter().find(|h| h.id == "waystones").unwrap().installed);
    let shaders = mods.search("main", m, "SHADER", 0).unwrap().hits;
    assert_eq!(shaders.len(), 1);
    assert_eq!(shaders[0].id, "iris");
    // Polish summaries match too; a page starts at its offset.
    assert_eq!(
        mods.search("main", m, "gotowanie", 0).unwrap().hits[0].id,
        "farmers-delight"
    );
    let page = mods.search("main", m, "", 8).unwrap();
    assert_eq!((page.hits.len(), page.total), (2, 10));
}

/// Edytuj has an entry for each kind, beside Mody: each opens Mody on its kind, on Zainstalowane, titled by it; the
/// game's own page has no „Rodzaj” row to step (it would hide the other kinds behind Left and Right).
#[test]
fn edytuj_opens_mody_shadery_and_paczki_zasobow_each_on_its_kind() {
    let (mut lib, svc) = opened(Page::Mods);
    let menu = lib.edit_menu("main").unwrap();
    assert_eq!(
        menu.items[..3],
        [CardItem::Mods, CardItem::Shaders, CardItem::ResourcePacks],
        "the three kinds first, on the menu's first line"
    );
    assert!(!lib.steps(Page::Mods, ids::KIND));
    assert!(!(lib.rows(Page::Mods, BACK).iter()).any(|r| r.contains(&ids::KIND)));
    assert_eq!(lib.page_title(Page::Mods), Str::LibMods);
    edit_kind(&mut lib, &svc, ContentKind::Shader);
    assert_eq!(lib.page_title(Page::Mods), Str::LibKindShaders);
    let names: Vec<&str> = (lib.mods.ready().unwrap().iter())
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(names, ["Complementary Reimagined"]);
    // Przeglądaj left open on Shadery: Paczki zasobów opens on its Zainstalowane all the same.
    lib.tab(Page::Mods, true);
    edit_kind(&mut lib, &svc, ContentKind::ResourcePack);
    assert_eq!(lib.mods_tab, ModsTab::Installed);
    assert_eq!(lib.page_title(Page::Mods), Str::LibKindPacks);
    let packs = lib.mods.ready().unwrap();
    assert!(packs[0].local);
    // The focus starts on the list's first row, right under the tabs.
    assert_eq!(lib.rows(Page::Mods, BACK)[1][0], ids::installed(0));
    // Mody again: mods, not the kind shown last.
    edit_kind(&mut lib, &svc, ContentKind::Mod);
    assert_eq!(lib.page_title(Page::Mods), Str::LibMods);
    edit_kind(&mut lib, &svc, ContentKind::ResourcePack);
    // A list of another kind that comes late is dropped.
    let before = lib.mods.clone();
    lib.on_event(
        Event::Mods {
            kind: ContentKind::Mod,
            result: Ok(Vec::new()),
        },
        Some(Page::Mods),
        BACK,
    );
    assert_eq!(lib.mods, before);
}

/// Edytuj offers only the kinds the game has: no Paczki zasobów before 1.6.1 (texture packs then), all three on 1.6.1
/// and an unknown version. A ready pack's game has the three as well, each a read-only list.
#[test]
fn edytuj_offers_the_kinds_the_game_has_and_a_ready_pack_its_read_only_lists() {
    let (mut lib, svc) = opened(Page::Mods);
    let mut games = fake::instances();
    let set = |games: &mut Vec<Instance>, id: &str, minecraft: &str| {
        games.iter_mut().find(|g| g.id == id).unwrap().minecraft = minecraft.into();
    };
    set(&mut games, "klasyka", "b1.7.3");
    set(&mut games, "przygoda", "1.6.1");
    set(&mut games, "optymalizacja", "1.5.2");
    games[0].pack = Some("shadery".into());
    lib.on_event(Event::Instances(Ok(games.clone())), Some(Page::Mods), BACK);
    let kinds = |lib: &LibraryState, id: &str| -> Vec<CardItem> {
        (lib.edit_menu(id).unwrap().items.into_iter())
            .filter(|i| {
                matches!(
                    i,
                    CardItem::Mods | CardItem::Shaders | CardItem::ResourcePacks
                )
            })
            .collect()
    };
    let all = [CardItem::Mods, CardItem::Shaders, CardItem::ResourcePacks];
    assert_eq!(kinds(&lib, "klasyka"), all[..2]);
    assert_eq!(kinds(&lib, "optymalizacja"), all[..2]);
    assert_eq!(kinds(&lib, "przygoda"), all);
    assert_eq!(kinds_for(None), ContentKind::ALL);
    assert_eq!(
        kinds_for(Some("")),
        ContentKind::ALL,
        "a default game not made yet"
    );
    // The ready pack's game: the three, then no Wersja gry or Ikona (the pack's own).
    let menu = lib.edit_menu("main").unwrap();
    assert_eq!(menu.items[..3], all);
    assert!(!menu.items.contains(&CardItem::Version));
    for kind in ContentKind::ALL {
        edit_kind(&mut lib, &svc, kind);
        // (The sample service lists its own games again on the page's open: this one's are given back.)
        lib.on_event(Event::Instances(Ok(games.clone())), Some(Page::Mods), BACK);
        assert!(lib.ready_pack_shown());
        assert!(!(lib.rows(Page::Mods, BACK).iter()).any(|r| r.contains(&ids::KIND)));
        assert!(
            !lib.accepts(Page::Mods, ids::installed(0)),
            "{kind:?} read-only"
        );
    }
}

/// A game with none of the kind (a fresh game's Shadery): the focus goes to Przeglądaj, where they are found, not to
/// Wstecz under „Ta gra nie ma shaderów”. A list with entries starts on its first one.
#[test]
fn an_empty_kind_puts_the_focus_on_przegladaj() {
    let (mut lib, svc) = opened(Page::Mods);
    edit_kind(&mut lib, &svc, ContentKind::Shader);
    lib.mods = Load::Loading;
    let shown = lib.on_event(
        Event::Mods {
            kind: ContentKind::Shader,
            result: Ok(Vec::new()),
        },
        Some(Page::Mods),
        BACK,
    );
    assert_eq!(shown, Effect::Focus(ids::tab(1)));
    edit_kind(&mut lib, &svc, ContentKind::Shader);
    assert_eq!(lib.first_item(Page::Mods, BACK), ids::installed(0));
}

/// Przeglądaj on the page an Edytuj entry opened searches Modrinth for that kind, the field named for it.
#[test]
fn przegladaj_searches_the_kind_its_entry_opened() {
    let (mut lib, _svc) = opened(Page::Mods);
    for (item, kind, label) in [
        (
            CardItem::Shaders,
            ContentKind::Shader,
            Str::LibSearchShaders,
        ),
        (
            CardItem::ResourcePacks,
            ContentKind::ResourcePack,
            Str::LibSearchResourcePacks,
        ),
        (CardItem::Mods, ContentKind::Mod, Str::LibSearch),
    ] {
        let menu = lib.edit_menu("main").unwrap();
        lib.take_requests();
        lib.card_chosen(&menu, item);
        lib.open(Page::Mods);
        let asked = lib.take_requests();
        assert!(
            asked
                .iter()
                .any(|r| matches!(r, Request::Search { kind: k, .. } if *k == kind)),
            "{item:?}: {asked:?}"
        );
        assert!(
            !asked
                .iter()
                .any(|r| matches!(r, Request::Search { kind: k, .. } if *k != kind)),
            "{item:?}: {asked:?}"
        );
        lib.tab(Page::Mods, true);
        assert_eq!(lib.search_label(), label);
        assert_eq!(lib.rows(Page::Mods, BACK)[1], vec![ids::SEARCH]);
    }
}

#[test]
fn a_hit_shows_its_plan_and_a_shader_offers_iris() {
    let (mut lib, svc) = opened(Page::Mods);
    edit_kind(&mut lib, &svc, ContentKind::Shader);
    lib.tab(Page::Mods, true);
    settle(&mut lib, &svc, Some(Page::Mods));
    // BSL is not installed: A asks for its plan, the question follows.
    assert_eq!(lib.activate(Page::Mods, ids::hit(1)), Effect::Nothing);
    let effects = settle(&mut lib, &svc, Some(Page::Mods));
    let Some(Effect::Ask(confirm)) = effects.into_iter().find(|e| matches!(e, Effect::Ask(_)))
    else {
        panic!("no plan");
    };
    let Confirm::Install(plan) = &confirm else {
        panic!("{confirm:?}");
    };
    assert_eq!(plan.name, "BSL Shaders");
    assert_eq!(plan.offer.as_ref().map(Vec::len), Some(2));
    assert!(LibraryState::has_alt(&confirm) && !LibraryState::only_cancel(&confirm));
    // With Iris: the install goes, its progress shows, then it is done and the lists are read.
    lib.confirmed_alt(&confirm);
    assert_eq!(lib.mods_busy, Some(ModProgress::default()));
    assert!(
        !lib.accepts(Page::Mods, ids::hit(0)),
        "one install at a time"
    );
    let requests = lib.take_requests();
    assert!(matches!(
        &requests[..],
        [Request::Act(Act::InstallMod {
            with_offer: true,
            ..
        })]
    ));
    let mut events = Vec::new();
    for r in requests {
        events.extend(svc.serve(r));
    }
    assert!(matches!(
        events[0],
        Event::Progress(ModProgress { done: 1, total: 2 })
    ));
    let mut effects = Vec::new();
    for e in events {
        effects.push(lib.on_event(e, Some(Page::Mods), BACK));
    }
    assert!(effects.contains(&Effect::Toast(ToastKind::Info, Str::LibModInstalled)));
    assert_eq!(lib.mods_busy, None);
    // A blocked plan offers only „Anuluj”.
    let blocked = Confirm::Install(ModPlan {
        problems: vec!["x".into()],
        ..plan.clone()
    });
    assert!(LibraryState::only_cancel(&blocked) && !LibraryState::has_alt(&blocked));
}

#[test]
fn the_next_page_is_asked_for_at_the_last_hit_and_added_below() {
    let mut lib = LibraryState::new("main");
    lib.open(Page::Mods);
    lib.tab(Page::Mods, true);
    lib.take_requests();
    let hit = |i: usize| ModHit {
        id: format!("p{i}"),
        name: format!("P{i}"),
        author: String::new(),
        downloads: 0,
        summary: Text::new("", ""),
        installed: false,
        icon: Some(format!("https://cdn.modrinth.com/data/p{i}/icon.png")),
    };
    let page = |from: usize, n: usize| HitPage {
        hits: (from..from + n).map(hit).collect(),
        total: 30,
    };
    let event = |offset: u32, from: usize, n: usize| Event::Hits {
        kind: ContentKind::Mod,
        query: String::new(),
        offset,
        result: Ok(page(from, n)),
    };
    lib.on_event(event(0, 0, 20), Some(Page::Mods), BACK);
    // Each hit's icon is asked for once.
    let icons = lib.take_requests();
    assert_eq!(icons.len(), 20);
    assert!(matches!(&icons[0], Request::Icon { url } if url.ends_with("p0/icon.png")));
    lib.reached(Page::Mods, ids::hit(18));
    assert!(lib.take_requests().is_empty());
    lib.reached(Page::Mods, ids::hit(19));
    lib.reached(Page::Mods, ids::hit(19));
    let next = lib.take_requests();
    assert!(
        matches!(&next[..], [Request::Search { offset: 20, .. }]),
        "{next:?}"
    );
    assert!(lib.hits_more);
    // A page of another search is dropped; ours is added below and the focus stays.
    let mut other = event(20, 20, 10);
    if let Event::Hits { query, .. } = &mut other {
        *query = "x".into();
    }
    lib.on_event(other, Some(Page::Mods), BACK);
    assert_eq!(lib.hits.ready().unwrap().len(), 20);
    assert_eq!(
        lib.on_event(event(20, 20, 10), Some(Page::Mods), BACK),
        Effect::Nothing
    );
    assert_eq!(lib.hits.ready().unwrap().len(), 30);
    assert!(!lib.hits_more);
    lib.reached(Page::Mods, ids::hit(29));
    assert!(
        !(lib.take_requests().iter()).any(|r| matches!(r, Request::Search { .. })),
        "all 30 are there"
    );
    // An icon's answer is kept; one nobody asked for is not.
    let url = "https://cdn.modrinth.com/data/p0/icon.png".to_string();
    lib.on_event(
        Event::Icon {
            url: url.clone(),
            icon: None,
        },
        None,
        BACK,
    );
    assert_eq!(lib.icons.get(&url), Some(&IconState::Missing));
    lib.on_event(
        Event::Icon {
            url: "https://elsewhere/x.png".into(),
            icon: None,
        },
        None,
        BACK,
    );
    assert!(!lib.icons.contains_key("https://elsewhere/x.png"));
}

#[test]
fn polish_counts_take_the_right_form() {
    let f = |n| {
        count(
            Lang::Pl,
            n,
            ["świat", "światy", "światów"],
            ["world", "worlds"],
        )
    };
    assert_eq!(f(1), "1\u{a0}świat");
    assert_eq!(f(4), "4\u{a0}światy");
    assert_eq!(f(5), "5\u{a0}światów");
    assert_eq!(f(13), "13\u{a0}światów");
    assert_eq!(f(24), "24\u{a0}światy");
    assert_eq!(
        count(Lang::En, 2, ["", "", ""], ["world", "worlds"]),
        "2\u{a0}worlds"
    );
}

/// Every row of Skórka and of „Wczytaj z pliku” whose picture is here has a head before its name:
/// the skin's own face (hat over head). A file that only looks
/// like a skin has none – never a stand-in.
#[test]
fn every_skin_row_gets_its_face_and_a_broken_file_none() {
    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("26.3.jar");
    skins::fixture_jar(&jar, &["steve", "alex", "zuri"]).unwrap();
    let downloads = dir.path().join("Pobrane");
    std::fs::create_dir_all(&downloads).unwrap();
    let mut tex = SkinTexture::blank();
    tex.fill(8, 8, 8, 8, 0xff11_2233);
    tex.fill(40, 8, 8, 1, 0xff44_5566); // a hat brim over the top row
    std::fs::write(downloads.join("moja.png"), skins::encode(&tex).unwrap()).unwrap();
    // A 64×64 PNG header and nothing a decoder takes after it: listed, but no face.
    let mut broken = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    broken.extend(64u32.to_be_bytes());
    broken.extend(64u32.to_be_bytes());
    broken.extend([0xde; 40]);
    std::fs::write(downloads.join("zepsuta.png"), broken).unwrap();
    let svc = skins::GameSkins::new(
        std::sync::Arc::new(move || Some(jar.clone())),
        dir.path(),
        vec![downloads],
        std::sync::Arc::new(LangCell::new(crate::i18n::Lang::Pl)),
    );
    let mut lib = LibraryState::new("main");
    let info = svc.skins().unwrap();
    assert_eq!(info.skins.len(), 3, "an installed jar: only what it has");
    lib.skins = Load::Ready(info.clone());
    for (i, skin) in info.skins.iter().enumerate() {
        let face = lib.list_face(ids::skin(i));
        if ["game:steve", "game:alex", "game:zuri"].contains(&skin.id.as_str()) {
            assert_eq!(face, Some(skin.texture.face().as_slice()), "{}", skin.id);
        } else {
            assert_eq!(skin.source, SkinSource::Missing, "{}", skin.id);
            assert_eq!(face, None, "{}: not in this jar, no head", skin.id);
        }
    }
    let n = info.skins.len();
    assert_eq!(lib.list_face(ids::skin(n)), None, "no row, no face");
    assert_eq!(lib.list_face(ids::SKIN_FILE), None, "not a skin row");
    let files = svc.files().unwrap();
    assert_eq!(files.len(), 2);
    lib.skin_files = Load::Ready(files.clone());
    for (i, f) in files.iter().enumerate() {
        let face = lib.list_face(ids::skin_file(i));
        if f.name == "moja.png" {
            let face = face.expect("the good file's head");
            assert_eq!(&face[..8], &[0xff44_5566; 8], "the hat over the face");
            assert_eq!(&face[8..], &[0xff11_2233; 56]);
        } else {
            assert_eq!(face, None, "the broken file: no head");
        }
    }
}

/// The shell screens inside the app's reducer, served as the shell serves them.
mod in_the_app {
    use super::*;
    use crate::input::{Dir, NavInput};
    use crate::settings::AppSettings;
    use crate::state::{AppState, Modal, Msg, Screen, ids as app};

    fn serve(s: &mut AppState, svc: &Services) {
        for _ in 0..8 {
            let requests = s.take_library_requests();
            if requests.is_empty() {
                return;
            }
            for r in requests {
                for e in svc.serve(r) {
                    s.update(Msg::Library(e));
                }
            }
        }
    }

    fn press(s: &mut AppState, svc: &Services, input: NavInput) {
        s.update(Msg::Nav(input));
        serve(s, svc);
    }

    /// „Wybierz wersję” is a modal over Nowa gra: A on the version opens it on the version
    /// chosen, one row a version; Up and Down, LB and RB (a page) move in it; A picks and closes it; B (Esc, a click
    /// outside) closes it with the version as it was. The form stays the screen under it.
    #[test]
    fn the_version_choice_is_a_modal_over_the_form() {
        let svc = Services::fake();
        let mut s = AppState::new(&AppSettings::default());
        s.open(Screen::Library(Page::NewGame));
        serve(&mut s, &svc);
        let versions: Vec<String> = (s.library.new_game_versions().into_iter())
            .map(str::to_string)
            .collect();
        assert!(versions.len() > VERSION_PAGE + 2, "{}", versions.len());
        let chosen = s.library.new_game_version().map(str::to_string);
        let at = |v: &Option<String>| versions.iter().position(|x| Some(x) == v.as_ref());
        s.focus.top_mut().set(ids::NEW_VERSION);
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.modal(), Some(&Modal::VersionPick));
        assert_eq!(s.screen(), Screen::Library(Page::NewGame));
        let start = at(&chosen).unwrap();
        assert_eq!(s.focus.current(), ids::pick_version(start));
        assert_eq!(s.focus.top().rows().len(), versions.len());
        // B leaves the version as it was, and the focus back on the row.
        press(&mut s, &svc, NavInput::Back);
        assert_eq!(s.modal(), None);
        assert_eq!(s.library.new_game_version().map(str::to_string), chosen);
        assert_eq!(s.focus.current(), ids::NEW_VERSION);
        // Down, RB a page, LB a page back (stopping at the ends), A picks.
        press(&mut s, &svc, NavInput::Accept);
        press(&mut s, &svc, NavInput::Move(Dir::Down));
        assert_eq!(s.focus.current(), ids::pick_version(start + 1));
        press(&mut s, &svc, NavInput::NextTab);
        let paged = (start + 1 + VERSION_PAGE).min(versions.len() - 1);
        assert_eq!(s.focus.current(), ids::pick_version(paged));
        press(&mut s, &svc, NavInput::PrevTab);
        press(&mut s, &svc, NavInput::PrevTab);
        press(&mut s, &svc, NavInput::PrevTab);
        assert_eq!(s.focus.current(), ids::pick_version(0));
        press(&mut s, &svc, NavInput::Move(Dir::Down));
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.modal(), None);
        assert_eq!(s.library.new_game_version(), Some(versions[1].as_str()));
        assert_eq!(s.screen(), Screen::Library(Page::NewGame));
        // A click on a version picks it as A does.
        press(&mut s, &svc, NavInput::Accept);
        s.update(Msg::Pointer {
            id: ids::pick_version(3),
            click: true,
        });
        serve(&mut s, &svc);
        assert_eq!(s.modal(), None);
        assert_eq!(s.library.new_game_version(), Some(versions[3].as_str()));
    }

    /// „Ikona” of a game of the player's own: in its Edytuj menu (not a ready pack's), a
    /// page with „Wgraj własną ikonę” (a desktop's file chooser; none in gaming mode) and the ten colour tiles five to
    /// a line, opening on the one it wears; a colour picked by pad, by a click or by the keyboard (arrows and Enter) is
    /// kept and the page closes with a toast; Esc leaves without a change; a picture from the chooser is kept cropped
    /// to a square.
    #[test]
    fn a_game_of_ones_own_changes_its_logo() {
        let (mut s, svc) = on(Page::Hub);
        s.focus.top_mut().set(ids::tile_edit(3));
        press(&mut s, &svc, NavInput::Accept);
        let Some(Modal::Card(menu)) = s.modal().cloned() else {
            panic!("{:?}", s.modal());
        };
        let at = menu
            .items
            .iter()
            .position(|i| *i == CardItem::Logo)
            .expect("Logo in the menu");
        let game = menu.instance.clone();
        let icon = |s: &AppState| s.library.instance_of(&game).unwrap().icon.clone();
        assert_eq!(icon(&s), PackIcon::Default);
        s.focus.top_mut().set(app::MODAL_ITEM[at]);
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.screen(), Screen::Library(Page::Logo));
        // On the colour it wears (the default one of its id).
        let colours = &crate::theme::ICON_COLOURS;
        let worn = (colours.iter())
            .position(|c| c == default_colour(&game))
            .unwrap();
        assert_eq!(s.focus.current(), ids::logo(worn));
        let rows = s.focus.root().rows().to_vec();
        assert_eq!(rows[0], vec![ids::LOGO_UPLOAD]);
        assert_eq!(
            rows[1],
            (0..LOGO_PER_ROW).map(ids::logo).collect::<Vec<_>>()
        );
        assert_eq!(colours.len() % LOGO_PER_ROW, 0, "full lines only");
        assert_eq!(rows.len(), 1 + colours.len() / LOGO_PER_ROW + 1, "{rows:?}");
        // Esc (Back) leaves without a change.
        press(&mut s, &svc, NavInput::Back);
        assert_ne!(s.screen(), Screen::Library(Page::Logo));
        assert_eq!(icon(&s), PackIcon::Default);
        // The keyboard: arrows walk the tiles (Right along a line, Down to the next), Enter picks.
        s.library.choose(&game, None);
        s.open(Screen::Library(Page::Logo));
        serve(&mut s, &svc);
        s.focus.top_mut().set(ids::logo(0));
        press(&mut s, &svc, NavInput::Move(crate::input::Dir::Right));
        press(&mut s, &svc, NavInput::Move(crate::input::Dir::Down));
        assert_eq!(s.focus.current(), ids::logo(1 + LOGO_PER_ROW));
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(icon(&s), PackIcon::Colour(colours[1 + LOGO_PER_ROW].id));
        assert_ne!(s.screen(), Screen::Library(Page::Logo));
        assert_eq!(s.toast.as_deref(), Some("Ikona zmieniona"));
        // Opened again: on the colour it now wears; the mouse picks another (a hover moves the focus, a click picks).
        s.library.choose(&game, None);
        s.open(Screen::Library(Page::Logo));
        serve(&mut s, &svc);
        assert_eq!(s.focus.current(), ids::logo(1 + LOGO_PER_ROW));
        // The mouse really moves first (a resting pointer's hover after the keys does not take the focus, inputfix
        // item 4; one event alone does not wake it).
        s.update(Msg::PointerMoved);
        s.update(Msg::PointerMoved);
        s.update(Msg::Pointer {
            id: ids::logo(2),
            click: false,
        });
        assert_eq!(s.focus.current(), ids::logo(2));
        s.update(Msg::Pointer {
            id: ids::logo(2),
            click: true,
        });
        serve(&mut s, &svc);
        assert_eq!(icon(&s), PackIcon::Colour(colours[2].id));
        assert_ne!(s.screen(), Screen::Library(Page::Logo));
        // A picture of his own: the chooser asked for, its answer kept as a square.
        s.library.choose(&game, None);
        s.open(Screen::Library(Page::Logo));
        serve(&mut s, &svc);
        s.focus.top_mut().set(ids::LOGO_UPLOAD);
        press(&mut s, &svc, NavInput::Accept);
        assert!(
            std::mem::take(&mut s.library.pick_logo),
            "the chooser is asked for"
        );
        let pics = tempfile::tempdir().unwrap();
        let path = pics.path().join("me.png");
        image::RgbaImage::from_pixel(40, 30, image::Rgba([9, 9, 9, 255]))
            .save(&path)
            .unwrap();
        s.update(Msg::Library(Event::LogoPicked(Some(path))));
        serve(&mut s, &svc);
        assert!(matches!(icon(&s), PackIcon::Custom(_)), "{:?}", icon(&s));
        // Gaming mode has no chooser (a ready pack's game has no Ikona: the menus' test).
        s.library.gaming = true;
        assert!(
            !s.rows_for(Screen::Library(Page::Logo))
                .concat()
                .contains(&ids::LOGO_UPLOAD)
        );
    }

    /// A Modrinth modpack from its lists, as the player goes: Dodaj grę → Modrinth → a pack → a
    /// version opens its lists (Back returns to the pack's page); „Zainstaluj” asks; yes installs
    /// while still on Mody and the preview ends (no pending rows, no second „Zainstaluj”).
    #[test]
    fn a_modrinth_modpack_installs_from_its_lists() {
        let (mut s, svc) = on(Page::Hub);
        s.update(Msg::Pointer {
            id: ids::ADD_GAME,
            click: true,
        });
        serve(&mut s, &svc);
        s.update(Msg::Pointer {
            id: ids::ADD_MODRINTH,
            click: true,
        });
        serve(&mut s, &svc);
        assert_eq!(s.screen(), Screen::Library(Page::Modpacks));
        let hit = (s.library.pack_hits.ready().unwrap().iter())
            .position(|h| h.installable)
            .unwrap();
        s.update(Msg::Pointer {
            id: ids::pack_hit(hit),
            click: true,
        });
        serve(&mut s, &svc);
        assert_eq!(s.screen(), Screen::Library(Page::ModpackPage));
        let v = (s.library.pack_page.ready().unwrap().versions.iter())
            .position(|v| v.installable)
            .unwrap();
        s.focus.top_mut().set(ids::pack_version(v));
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.screen(), Screen::Library(Page::Mods));
        assert!(s.library.previewing());
        serve(&mut s, &svc);
        assert!(s.library.mods.ready().unwrap().iter().all(|m| m.pending));
        press(&mut s, &svc, NavInput::Back);
        assert_eq!(s.screen(), Screen::Library(Page::ModpackPage));
        assert!(!s.library.previewing());
        // Again, and install from there.
        s.focus.top_mut().set(ids::pack_version(v));
        press(&mut s, &svc, NavInput::Accept);
        serve(&mut s, &svc);
        s.update(Msg::Pointer {
            id: ids::PREVIEW_INSTALL,
            click: true,
        });
        assert!(
            matches!(
                s.modal(),
                Some(Modal::Library(Confirm::InstallModpack { .. }))
            ),
            "{:?}",
            s.modal()
        );
        s.focus.top_mut().set(app::MODAL_YES);
        press(&mut s, &svc, NavInput::Accept);
        serve(&mut s, &svc);
        assert!(s.modal().is_none(), "{:?}", s.modal());
        assert!(!s.library.previewing());
        // (The sample service names a game it never lists, so the Library falls back to the default one here; the real
        // one lists the game it made and `Event::Made` chooses it.)
        let rows = s.rows_for(Screen::Library(Page::Mods)).concat();
        assert!(!rows.contains(&ids::PREVIEW_INSTALL), "{rows:?}");
        assert!(
            (s.library.mods.ready().into_iter().flatten()).all(|m| !m.pending),
            "no pending rows of the preview left"
        );
    }

    /// „Ikona z Modrintha”: a game made from a Modrinth modpack keeps the pack's icon apart; Ikona
    /// lists it under the upload (in gaming mode too), marked while worn; a colour hides it without losing it, and
    /// the option – by pad (A) or a click – wears it again.
    #[test]
    fn the_modrinth_icon_comes_back_from_ikona_by_pad_and_mouse() {
        let (mut s, svc) = on(Page::Hub);
        s.focus.top_mut().set(ids::tile_edit(3));
        press(&mut s, &svc, NavInput::Accept);
        let Some(Modal::Card(menu)) = s.modal().cloned() else {
            panic!("{:?}", s.modal());
        };
        let game = menu.instance.clone();
        let at = (menu.items.iter())
            .position(|i| *i == CardItem::Logo)
            .unwrap();
        let px = IconPixels(std::sync::Arc::new(
            [1u8, 2, 3, 255].repeat((ICON_SIDE * ICON_SIDE) as usize),
        ));
        let kept = instances::ModrinthIcon {
            meta: instances::ModrinthIconMeta {
                project: "AbCd1234".into(),
                url: "https://cdn.modrinth.com/data/AbCd1234/icon.png".into(),
                digest: String::new(),
                checked: 0,
            },
            pixels: px.clone(),
        };
        assert_eq!(
            svc.instances.keep_modrinth_icon(&game, &kept),
            Outcome::Done
        );
        s.focus.top_mut().set(app::MODAL_ITEM[at]);
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.screen(), Screen::Library(Page::Logo));
        let icon = |s: &AppState| s.library.instance_of(&game).unwrap().icon.clone();
        assert_eq!(
            icon(&s),
            PackIcon::Custom(px.clone()),
            "worn from the start"
        );
        assert_eq!(s.library.logo_modrinth, Some((px.clone(), true)));
        let rows = s.focus.root().rows().to_vec();
        assert_eq!(rows[0], vec![ids::LOGO_UPLOAD]);
        assert_eq!(rows[1], vec![ids::LOGO_MODRINTH]);
        // A colour hides it.
        s.focus.top_mut().set(ids::logo(2));
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(icon(&s), PackIcon::Colour(crate::theme::ICON_COLOURS[2].id));
        // Back on Ikona: the option is still there, not marked; A wears it again.
        s.library.choose(&game, None);
        s.open(Screen::Library(Page::Logo));
        serve(&mut s, &svc);
        assert_eq!(s.library.logo_modrinth, Some((px.clone(), false)));
        s.focus.top_mut().set(ids::LOGO_MODRINTH);
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(icon(&s), PackIcon::Custom(px.clone()));
        assert_eq!(s.toast.as_deref(), Some("Ikona zmieniona"));
        // The mouse, in gaming mode (no upload row): a click on the option does the same.
        s.library.choose(&game, None);
        s.open(Screen::Library(Page::Logo));
        serve(&mut s, &svc);
        s.focus.top_mut().set(ids::logo(4));
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(icon(&s), PackIcon::Colour(crate::theme::ICON_COLOURS[4].id));
        s.library.choose(&game, None);
        s.open(Screen::Library(Page::Logo));
        serve(&mut s, &svc);
        s.library.gaming = true;
        assert_eq!(
            s.rows_for(Screen::Library(Page::Logo))[0],
            vec![ids::LOGO_MODRINTH]
        );
        s.update(Msg::Pointer {
            id: ids::LOGO_MODRINTH,
            click: true,
        });
        serve(&mut s, &svc);
        assert_eq!(icon(&s), PackIcon::Custom(px));
        // A game with no Modrinth icon has no such option.
        let other = (svc.instances.instances().unwrap().into_iter())
            .find(|i| i.id != game && i.pack.is_none())
            .unwrap()
            .id;
        s.library.choose(&other, None);
        s.open(Screen::Library(Page::Logo));
        serve(&mut s, &svc);
        assert_eq!(s.library.logo_modrinth, None);
        assert!(
            !s.rows_for(Screen::Library(Page::Logo))
                .concat()
                .contains(&ids::LOGO_MODRINTH)
        );
    }

    /// Home's Biblioteka, then `page` from it (`Page::Hub`: the tab itself). A page that is one of
    /// Home's tabs is opened as its own screen here (as the tab shows it, with „Wstecz”).
    /// A ready pack not installed, by pad: Right from its Zainstaluj is its Edytuj, A opens its
    /// Mody on the pack's own list (the focus on a row of it), Down reaches Zainstaluj, whose A asks the install's
    /// question – and a click on it does the same; Back leaves Mody and the preview with it.
    #[test]
    fn a_ready_packs_list_before_install_works_by_pad_and_mouse() {
        let (mut s, svc) = on(Page::Hub);
        press(&mut s, &svc, NavInput::Move(Dir::Right));
        assert_eq!(s.focus.current(), ids::tile_edit(0));
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.screen(), Screen::Library(Page::Mods));
        let pack = s.library.packs.ready().unwrap()[0].id.clone();
        assert_eq!(s.library.preview.as_deref(), Some(pack.as_str()));
        let rows = s.focus.root().rows().to_vec();
        assert_eq!(rows[0], vec![ids::tab(0)]);
        assert!(
            rows.concat().contains(&s.focus.current()),
            "{:?}",
            s.focus.current()
        );
        assert!(s.library.mods.ready().unwrap().iter().all(|m| m.pending));
        // Down to Zainstaluj (from wherever the focus starts above it), A asks.
        for _ in 0..3 {
            if s.focus.current() == ids::PREVIEW_INSTALL {
                break;
            }
            let up = rows
                .iter()
                .position(|r| r.contains(&s.focus.current()))
                .unwrap()
                > rows
                    .iter()
                    .position(|r| r.contains(&ids::PREVIEW_INSTALL))
                    .unwrap();
            press(
                &mut s,
                &svc,
                NavInput::Move(if up { Dir::Up } else { Dir::Down }),
            );
        }
        assert_eq!(s.focus.current(), ids::PREVIEW_INSTALL);
        press(&mut s, &svc, NavInput::Accept);
        assert!(
            matches!(s.modal(), Some(Modal::Library(Confirm::InstallPack(p))) if p.id == pack),
            "{:?}",
            s.modal()
        );
        press(&mut s, &svc, NavInput::Back);
        assert!(s.modal().is_none());
        // The mouse: a click on Zainstaluj asks the same.
        s.update(Msg::Pointer {
            id: ids::PREVIEW_INSTALL,
            click: true,
        });
        assert!(matches!(
            s.modal(),
            Some(Modal::Library(Confirm::InstallPack(_)))
        ));
        press(&mut s, &svc, NavInput::Back);
        press(&mut s, &svc, NavInput::Back);
        assert_eq!(s.screen(), Screen::Home);
        assert_eq!(s.library.preview, None);
    }

    fn on(page: Page) -> (AppState, Services) {
        let svc = Services::fake();
        let mut s = AppState::new(&AppSettings::default());
        if crate::library::is_home_tab(page) {
            s.open(Screen::Library(page));
            serve(&mut s, &svc);
            return (s, svc);
        }
        press(&mut s, &svc, NavInput::NextTab);
        assert_eq!(s.home_tab, crate::state::HomeTab::Library);
        assert_eq!(s.focus.current(), app::home_tab(1));
        // Polecamy's first tile under the tab bar (no chooser of the game any more).
        press(&mut s, &svc, NavInput::Move(Dir::Down));
        assert_eq!(s.focus.current(), ids::tile_set(0));
        if page != Page::Hub {
            // „Moja gra” (the tile after the three ready packs): Edytuj, then the menu's item.
            let want = match page {
                Page::Mods => CardItem::Mods,
                Page::Versions => CardItem::Version,
                _ => panic!("{page:?} does not open from Biblioteka"),
            };
            s.focus.top_mut().set(ids::tile_edit(3));
            press(&mut s, &svc, NavInput::Accept);
            let Some(crate::state::Modal::Card(menu)) = s.modal() else {
                panic!("no Edytuj: {:?}", s.modal());
            };
            let item = menu.items.iter().position(|i| *i == want).unwrap();
            s.focus.top_mut().set(app::MODAL_ITEM[item]);
            press(&mut s, &svc, NavInput::Accept);
        }
        (s, svc)
    }

    #[test]
    fn edytuj_opens_mody_and_the_version_and_b_comes_back_to_the_tile() {
        for page in [Page::Mods, Page::Versions] {
            let (mut s, svc) = on(page);
            assert_eq!(s.screen(), Screen::Library(page));
            assert_eq!(
                s.library.instance, "main",
                "the tile's game is the one edited"
            );
            // The list is there and the focus is on it (or on the page's first row).
            assert_ne!(s.focus.current(), app::BACK, "{page:?}");
            press(&mut s, &svc, NavInput::Back);
            assert_eq!(s.screen(), Screen::Home);
            assert_eq!(s.home_tab, crate::state::HomeTab::Library);
            assert_eq!(s.focus.current(), ids::tile_edit(3));
        }
        // B on Home's library never leaves Home: it goes to the tab bar (audit item 6).
        let (mut s, svc) = on(Page::Hub);
        press(&mut s, &svc, NavInput::Back);
        assert_eq!(
            (s.screen(), s.focus.current()),
            (
                Screen::Home,
                app::home_tab(crate::state::HomeTab::Library.index())
            )
        );
    }

    #[test]
    fn skins_open_from_the_account_screen() {
        let svc = Services::fake();
        let mut s = AppState::new(&AppSettings::default());
        s.open(Screen::Account);
        s.focus.top_mut().set(ids::OPEN_SKINS);
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.screen(), Screen::Library(Page::Skins));
        assert_eq!(s.focus.current(), ids::SKIN_FILE);
        press(&mut s, &svc, NavInput::Back);
        assert_eq!(
            (s.screen(), s.focus.current()),
            (Screen::Account, ids::OPEN_SKINS)
        );
    }

    #[test]
    fn a_delete_asks_with_the_focus_on_cancel_and_b_or_cancel_keep_the_world() {
        let (mut s, svc) = on(Page::Worlds);
        s.focus.top_mut().set(ids::world_delete(1));
        press(&mut s, &svc, NavInput::Accept);
        assert!(matches!(
            s.modal(),
            Some(Modal::Library(Confirm::DeleteWorld { .. }))
        ));
        assert_eq!(s.focus.current(), app::MODAL_NO);
        assert_eq!(s.back_label(), Str::Cancel);
        press(&mut s, &svc, NavInput::Back);
        assert!(s.modal().is_none());
        assert_eq!(s.focus.current(), ids::world_delete(1), "back where it was");
        press(&mut s, &svc, NavInput::Accept);
        press(&mut s, &svc, NavInput::Accept); // „Anuluj”
        assert!(s.modal().is_none());
        assert_eq!(s.library.worlds.ready().unwrap().len(), 5);
        // „Usuń”: Right to it, then A.
        press(&mut s, &svc, NavInput::Accept);
        press(&mut s, &svc, NavInput::Move(Dir::Right));
        assert_eq!(s.focus.current(), app::MODAL_YES);
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.library.worlds.ready().unwrap().len(), 4);
        assert_eq!(s.toast.as_deref(), Some("Świat usunięty."));
        // The focus stays on the same row, now the next world's.
        assert_eq!(s.focus.current(), ids::world_delete(1));
    }

    #[test]
    fn home_tabs_switch_with_lb_rb_arrows_and_the_mouse_and_stop_at_the_ends() {
        use crate::state::HomeTab;
        let svc = Services::fake();
        let mut s = AppState::new(&AppSettings::default());
        // Home starts on Graj's tile, the tab bar above it.
        assert_eq!((s.home_tab, s.focus.current()), (HomeTab::Play, app::JAVA));
        assert_eq!(
            s.rows_for(Screen::Home)[0],
            (0..6).map(app::home_tab).collect::<Vec<_>>()
        );
        // LB at the left end does nothing; RB reaches Serwery, Światy, Podzielony ekran inside
        // Home (their own rows under the bar, no way back), then Profil, where it stays.
        press(&mut s, &svc, NavInput::PrevTab);
        assert_eq!(s.home_tab, HomeTab::Play);
        press(&mut s, &svc, NavInput::NextTab);
        press(&mut s, &svc, NavInput::NextTab);
        assert_eq!((s.home_tab, s.screen()), (HomeTab::Servers, Screen::Home));
        assert_eq!(
            s.focus.current(),
            app::home_tab(2),
            "the list arriving keeps the bar"
        );
        // Serwery: every game with its servers under it, on the tab itself: „Moja gra” first
        // (it has servers), its „Dodaj serwer”, then its servers, each with Dołącz, Edytuj, Kopiuj/przenieś and Usuń.
        let rows = s.rows_for(Screen::Home);
        assert_eq!(rows[1], vec![ids::server_add(0)]);
        assert_eq!(
            rows[2],
            [
                ids::server(0),
                ids::server_join(0),
                ids::server_edit(0),
                ids::server_send(0),
                ids::server_remove(0)
            ]
        );
        assert!(
            rows.contains(&vec![ids::server_add(3)]),
            "every game has its own"
        );
        assert!(!rows.concat().contains(&app::BACK));
        // The form opens from a game's „Dodaj serwer” and B comes back to the tab, on the same button.
        press(&mut s, &svc, NavInput::Move(Dir::Down));
        assert_eq!(s.focus.current(), ids::SERVER_ADD);
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.screen(), Screen::Library(Page::ServerForm));
        press(&mut s, &svc, NavInput::Back);
        assert_eq!((s.screen(), s.home_tab), (Screen::Home, HomeTab::Servers));
        assert_eq!(s.focus.current(), ids::SERVER_ADD);
        press(&mut s, &svc, NavInput::NextTab);
        assert_eq!(s.home_tab, HomeTab::Worlds);
        assert_eq!(s.rows_for(Screen::Home)[1][0], ids::world(0));
        assert_eq!(s.rows_for(Screen::Home)[2][0], ids::world(1));
        press(&mut s, &svc, NavInput::NextTab);
        assert_eq!(s.home_tab, HomeTab::Split);
        assert!(
            s.rows_for(Screen::Home)
                .concat()
                .contains(&ids::SPLIT_START)
        );
        for _ in 0..3 {
            press(&mut s, &svc, NavInput::NextTab);
        }
        assert_eq!(
            (s.home_tab, s.focus.current()),
            (HomeTab::Profile, app::home_tab(5))
        );
        // Profil: the account's button and Skórka, no way back.
        assert_eq!(
            s.rows_for(Screen::Home)[1],
            vec![app::account_action(0), ids::OPEN_SKINS]
        );
        press(&mut s, &svc, NavInput::Move(Dir::Down));
        press(&mut s, &svc, NavInput::Move(Dir::Right));
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.screen(), Screen::Library(Page::Skins));
        press(&mut s, &svc, NavInput::Back);
        assert_eq!(
            (s.screen(), s.focus.current()),
            (Screen::Home, ids::OPEN_SKINS)
        );
        // Left and Right on the bar switch the tab shown.
        press(&mut s, &svc, NavInput::Move(Dir::Up));
        assert_eq!(
            s.focus.current(),
            app::home_tab(5),
            "up lands on the tab shown"
        );
        for _ in 0..4 {
            press(&mut s, &svc, NavInput::Move(Dir::Left));
        }
        assert_eq!(
            (s.home_tab, s.focus.current()),
            (HomeTab::Library, app::home_tab(1))
        );
        assert_eq!(
            s.rows_for(Screen::Home).len(),
            1 + 1 + 4usize.div_ceil(TILES_PER_ROW) + 1,
            "the tab bar, Polecamy, the four sample games three to a row, Nowa gra and Dodaj grę"
        );
        press(&mut s, &svc, NavInput::Move(Dir::Left));
        press(&mut s, &svc, NavInput::Move(Dir::Left));
        assert_eq!(
            (s.home_tab, s.focus.current()),
            (HomeTab::Play, app::home_tab(0))
        );
        // The mouse on a tab shows it.
        s.update(Msg::Pointer {
            id: app::home_tab(1),
            click: true,
        });
        serve(&mut s, &svc);
        assert_eq!(s.home_tab, HomeTab::Library);
        // Its counts were asked for and came.
        assert!(s.library.worlds.ready().is_some());
        // Under a message LB and RB do nothing.
        s.update(Msg::Pointer {
            id: app::home_tab(0),
            click: true,
        });
        s.update(Msg::Pointer {
            id: app::QUIT,
            click: true,
        });
        if s.modal().is_some() {
            press(&mut s, &svc, NavInput::NextTab);
            assert_eq!(s.home_tab, HomeTab::Play);
        }
    }

    /// Moving a world to a newer game asks first (the game upgrades it, the old version will not
    /// open it), the focus on Anuluj; Kopiuj is the row's first button and copies with no question.
    #[test]
    fn moving_a_world_to_a_newer_version_asks_with_the_focus_on_cancel_and_copy_does_not() {
        let (mut s, svc) = on(Page::Worlds);
        let at = (s.library.worlds.ready().unwrap().iter())
            .position(|w| w.id == "labirynt")
            .unwrap();
        s.focus.top_mut().set(ids::world_send(at));
        press(&mut s, &svc, NavInput::Accept);
        assert_eq!(s.screen(), Screen::Library(Page::WorldTarget));
        assert_eq!(s.focus.current(), ids::target(0), "Kopiuj first");
        press(&mut s, &svc, NavInput::Move(Dir::Right));
        assert_eq!(s.focus.current(), ids::target_move(0));
        press(&mut s, &svc, NavInput::Accept);
        assert!(matches!(
            s.modal(),
            Some(Modal::Library(Confirm::UpgradeTarget { .. }))
        ));
        assert_eq!(s.focus.current(), crate::state::ids::MODAL_NO);
        // B keeps everything as it was.
        press(&mut s, &svc, NavInput::Back);
        assert!(s.modal().is_none());
        assert_eq!(s.screen(), Screen::Library(Page::WorldTarget));
        assert_eq!(s.focus.current(), ids::target_move(0));
        // Kopiuj: copied at once, back on Światy.
        press(&mut s, &svc, NavInput::Move(Dir::Left));
        press(&mut s, &svc, NavInput::Accept);
        assert!(s.modal().is_none());
        assert_eq!(s.screen(), Screen::Library(Page::Worlds));
    }

    #[test]
    fn removing_the_last_entry_leaves_the_focus_on_the_way_back() {
        let (mut s, svc) = on(Page::Worlds);
        for _ in 0..5 {
            s.focus.top_mut().set(ids::world_delete(0));
            press(&mut s, &svc, NavInput::Accept);
            press(&mut s, &svc, NavInput::Move(Dir::Right));
            press(&mut s, &svc, NavInput::Accept);
        }
        assert!(s.library.worlds.ready().unwrap().is_empty());
        assert_eq!(s.focus.current(), app::BACK);
        assert_eq!(s.rows_for(s.screen()), vec![vec![app::BACK]]);
    }

    #[test]
    fn lb_and_rb_switch_tabs_and_the_focus_goes_to_the_tab() {
        let (mut s, svc) = on(Page::Mods);
        assert_eq!(s.focus.current(), ids::installed(0));
        press(&mut s, &svc, NavInput::NextTab);
        assert_eq!(s.library.mods_tab, ModsTab::Browse);
        assert_eq!(s.focus.current(), ids::tab(1));
        press(&mut s, &svc, NavInput::Move(Dir::Down));
        assert_eq!(s.focus.current(), ids::SEARCH);
        press(&mut s, &svc, NavInput::PrevTab);
        assert_eq!(s.library.mods_tab, ModsTab::Installed);
        assert_eq!(s.focus.current(), ids::tab(0));
        // Elsewhere the pad's LB and RB do nothing (the keyboard's Page Down pages the list, audit item 9).
        let (mut s, svc) = on(Page::Worlds);
        let before = s.focus.current();
        s.update(Msg::Pad(crate::input::PadEvent::Nav(NavInput::NextTab)));
        serve(&mut s, &svc);
        assert_eq!(s.focus.current(), before);
    }

    #[test]
    fn right_reaches_an_entrys_buttons_and_left_comes_back() {
        let (mut s, svc) = on(Page::Worlds);
        press(&mut s, &svc, NavInput::Move(Dir::Right));
        assert_eq!(s.focus.current(), ids::world_edit(0));
        press(&mut s, &svc, NavInput::Move(Dir::Right));
        assert_eq!(s.focus.current(), ids::world_backup(0));
        press(&mut s, &svc, NavInput::Move(Dir::Right));
        assert_eq!(s.focus.current(), ids::world_send(0));
        press(&mut s, &svc, NavInput::Move(Dir::Right));
        assert_eq!(s.focus.current(), ids::world_delete(0));
        press(&mut s, &svc, NavInput::Move(Dir::Down));
        assert_eq!(s.focus.current(), ids::world_delete(1));
        for _ in 0..4 {
            press(&mut s, &svc, NavInput::Move(Dir::Left));
        }
        assert_eq!(s.focus.current(), ids::world(1));
    }

    #[test]
    fn left_and_right_change_a_choice_row_without_moving_the_focus() {
        let (mut s, svc) = on(Page::Split);
        assert_eq!(s.focus.current(), ids::PLAYERS);
        assert!(s.steps(ids::PLAYERS));
        press(&mut s, &svc, NavInput::Move(Dir::Right));
        assert_eq!((s.focus.current(), s.library.players), (ids::PLAYERS, 3));
        assert_eq!(s.rows_for(s.screen()).len(), 3, "„Gracze”, „Dalej”, Wstecz");
    }

    #[test]
    fn what_cannot_work_yet_is_shown_but_not_offered() {
        // A pack's tile installs now: the bar says so and A asks first, focus on „Zainstaluj” (review item 8: a
        // question that only adds starts on its action).
        let (mut s, svc) = on(Page::Hub);
        let first = super::card(&s.library, 0);
        s.focus.top_mut().set(first);
        assert_eq!(s.accept_hint(first), Some(Str::VerbInstall));
        press(&mut s, &svc, NavInput::Accept);
        assert!(matches!(
            s.modal(),
            Some(crate::state::Modal::Library(Confirm::InstallPack(_)))
        ));
        assert_eq!(s.focus.current(), crate::state::ids::MODAL_YES);
        // The shell screens queue nothing for the game backend.
        let (mut s, _) = on(Page::Mods);
        assert!(s.update(Msg::Nav(NavInput::Accept)).is_empty());
    }
}

#[test]
fn pings_go_out_a_few_at_a_time_and_a_fresh_answer_is_not_asked_again() {
    let server = |i: usize| Server {
        id: i.to_string(),
        name: format!("s{i}"),
        address: format!("s{i}.example"),
        pinned: false,
        ping_ms: None,
        players: None,
        pinging: true,
    };
    let list: Vec<Server> = (0..6).map(server).collect();
    let mut lib = LibraryState::new("main");
    let read = |list: &Vec<Server>| Event::Servers {
        instance: "main".into(),
        result: Ok(list.clone()),
    };
    lib.on_event(read(&list), None, BACK);
    let pings = |lib: &mut LibraryState| -> Vec<String> {
        (lib.take_requests().into_iter())
            .filter_map(|r| match r {
                Request::Ping { address } => Some(address),
                _ => None,
            })
            .collect()
    };
    let first = pings(&mut lib);
    assert_eq!(first.len(), MAX_PINGS);
    // One answer lets the next one go.
    lib.on_event(
        Event::Ping {
            address: first[0].clone(),
            answer: Some((12, Some((1, 10)))),
        },
        None,
        BACK,
    );
    assert_eq!(pings(&mut lib), ["s4.example"]);
    // The list read again (a tab switch): the answered address shows its answer at once.
    lib.on_event(read(&list), None, BACK);
    let again = pings(&mut lib);
    assert!(!again.contains(&first[0]), "{again:?}");
    let shown = lib.servers.ready().unwrap();
    assert_eq!(shown[0].ping_ms, Some(12));
    assert!(!shown[0].pinging);
}

/// Mody and Wersja gry without their client (it could not be made) say why: never the samples.
#[test]
fn an_unreachable_service_fails_its_lists_and_never_shows_samples() {
    let svc = Services {
        mods: std::sync::Arc::new(super::Unreachable::new("no runtime")),
        versions: std::sync::Arc::new(super::Unreachable::new("no runtime")),
        ..Services::fake()
    };
    for page in [Page::Mods, Page::Versions] {
        let mut lib = LibraryState::new("main");
        lib.open(page);
        settle(&mut lib, &svc, Some(page));
        let why = lib.failure(page).expect("the page says it failed");
        assert!(why.contains("no runtime"), "{why}");
    }
}

/// The search field names the kind it searches, in both languages.
#[test]
fn the_search_field_names_the_kind() {
    let (mut lib, svc) = opened(Page::Mods);
    let mut seen = Vec::new();
    for kind in ContentKind::ALL {
        edit_kind(&mut lib, &svc, kind);
        seen.push((
            crate::i18n::t(Lang::Pl, lib.search_label()),
            crate::i18n::t(Lang::En, lib.search_label()),
        ));
    }
    assert_eq!(
        seen,
        [
            ("Szukaj modów", "Search mods"),
            ("Szukaj shaderów", "Search shaders"),
            ("Szukaj paczek zasobów", "Search resource packs"),
        ]
    );
}

/// Installed rows ask for their icons as hits do, and a mod made for another game version says
/// so with what to do (nothing is removed: the row keeps its buttons).
#[test]
fn installed_rows_have_icons_and_name_another_version() {
    let (lib, _svc) = opened(Page::Mods);
    let mods = lib.mods.ready().expect("listed").clone();
    for m in &mods {
        let url = m.icon.clone().expect("a sample icon");
        assert!(
            matches!(lib.icons.get(&url), Some(IconState::Ready(_))),
            "{url}: {:?}",
            lib.icons.get(&url)
        );
    }
    let at = mods
        .iter()
        .position(|m| m.other_version)
        .expect("one sample");
    assert!(
        lib.rows(Page::Mods, BACK)
            .iter()
            .any(|r| r.first() == Some(&ids::installed(at)) && r.contains(&ids::mod_remove(at)))
    );
    assert!(crate::i18n::t(Lang::Pl, Str::LibOtherVersion).contains("Aktualizuj albo usuń"));
    assert!(crate::i18n::t(Lang::En, Str::LibOtherVersion).contains("Update or remove"));
    // Without an update to offer the row names only what it has (review 1.0 #25: „Aktualizuj” on a row without it).
    for lang in [Lang::Pl, Lang::En] {
        let none = crate::i18n::t(lang, Str::LibOtherVersionNoUpdate).to_lowercase();
        assert!(
            !none.contains("aktualizuj") && !none.contains("update or"),
            "{none}"
        );
    }
}

/// Split screen's player count: A (the mouse's click) counts on and wraps from four to one, so
/// the mouse reaches every count; Left and Right step and stop at the ends.
#[test]
fn the_player_count_wraps_on_a_and_stops_on_the_arrows() {
    let (mut lib, _svc) = opened(Page::Split);
    let start = lib.players;
    let mut seen = Vec::new();
    for _ in 0..MAX_PLAYERS - 1 {
        lib.activate(Page::Split, ids::PLAYERS);
        seen.push(lib.players);
    }
    assert_eq!(lib.players, start);
    assert!((2..=MAX_PLAYERS).all(|n| seen.contains(&n)), "{seen:?}");
    lib.players = MAX_PLAYERS;
    lib.adjust(Page::Split, ids::PLAYERS, true);
    assert_eq!(lib.players, MAX_PLAYERS);
    lib.players = 2;
    lib.adjust(Page::Split, ids::PLAYERS, false);
    assert_eq!(lib.players, 2);
}

/// Moje gry: each game with Graj, its star and Usuń („Moja gra” too); the star is one at most, Graj
/// plays that game, Usuń asks first and the chosen game falls back to the first one listed.
#[test]
fn my_games_play_star_and_remove() {
    let (mut lib, svc) = opened(Page::Instances);
    let rows = lib.rows(Page::Instances, BACK);
    assert_eq!(rows[0], vec![ids::NEW_GAME], "„Stwórz własną grę” first");
    assert_eq!(rows[1], vec![ids::ADD_GAME], "„Dodaj grę” next");
    assert_eq!(
        rows[2],
        vec![
            ids::inst(0),
            ids::inst_fav(0),
            ids::inst_duplicate(0),
            ids::inst_remove(0)
        ],
        "„Moja gra” has Duplikuj and Usuń too"
    );
    assert_eq!(
        rows[3],
        vec![
            ids::inst(1),
            ids::inst_fav(1),
            ids::inst_duplicate(1),
            ids::inst_remove(1)
        ]
    );
    assert_eq!(rows.len(), 2 + 4 + 1);
    // „Duplikuj” asks whether the worlds come along (off at first), then copies.
    let Effect::Ask(confirm) = lib.activate(Page::Instances, ids::inst_duplicate(1)) else {
        panic!("Duplikuj asks first");
    };
    assert!(
        matches!(&confirm, Confirm::Duplicate { id, worlds: false, .. } if id == "optymalizacja")
    );
    lib.confirmed(&confirm);
    let asked = lib.take_requests();
    assert!(
        asked.iter().any(|r| matches!(
            r,
            Request::Act(Act::Duplicate { instance, worlds: false }) if instance == "optymalizacja"
        )),
        "{asked:?}"
    );
    // The copy is listed after it is made.
    for r in asked {
        for e in svc.serve(r) {
            lib.on_event(e, Some(Page::Instances), BACK);
        }
    }
    settle(&mut lib, &svc, Some(Page::Instances));
    assert!(lib.instance_list().iter().any(|i| i.id.contains("kopia")));
    assert_eq!(
        lib.activate(Page::Instances, ids::inst(2)),
        Effect::Play("przygoda".into())
    );
    // The star: on, moved, off.
    assert_eq!(
        lib.activate(Page::Instances, ids::inst_fav(1)),
        Effect::Favourite(Some("optymalizacja".into()))
    );
    assert_eq!(
        lib.accept_label(Page::Instances, ids::inst_fav(1)),
        Some(Str::LibUnfavourite)
    );
    assert_eq!(
        lib.activate(Page::Instances, ids::inst_fav(2)),
        Effect::Favourite(Some("przygoda".into()))
    );
    assert_eq!(
        lib.activate(Page::Instances, ids::inst_fav(2)),
        Effect::Favourite(None)
    );
    // Removing the chosen favourite: asked first, then gone, the default chosen, the star off.
    lib.activate(Page::Instances, ids::inst_fav(1));
    lib.choose("optymalizacja", None);
    let Effect::Ask(confirm) = lib.activate(Page::Instances, ids::inst_remove(1)) else {
        panic!("no question");
    };
    assert!(matches!(&confirm, Confirm::RemoveInstance { id, .. } if id == "optymalizacja"));
    assert!(
        lib.take_requests().is_empty(),
        "asking alone removes nothing"
    );
    lib.confirmed(&confirm);
    let effects = settle(&mut lib, &svc, Some(Page::Instances));
    assert!(effects.contains(&Effect::InstancesChanged(Str::LibInstanceRemoved)));
    assert_eq!(lib.instance, "main");
    assert_eq!(lib.favourite, None);
    assert!(lib.instance_of("optymalizacja").is_none());
    // Removing the game removes the world sending's target too, and the Act is a write.
    assert!(
        Act::RemoveInstance {
            id: "x".into(),
            keep_worlds: true,
            keep_servers: true,
        }
        .writes_game_files()
            && Act::NewPackInstance {
                pack: Box::new(packs::ready().unwrap()[0].clone())
            }
            .writes_game_files()
    );
    // A removal that failed half-way (its settings gone, a folder left) answers Failed; the list
    // read again no longer has it, and the star leaves `launcher.toml` too, without a word.
    lib.favourite = Some("optymalizacja".into());
    let listed = lib.instances.ready().unwrap().clone();
    assert_eq!(
        lib.on_event(
            Event::Instances(Ok(listed.clone())),
            Some(Page::Instances),
            BACK
        ),
        Effect::FavouriteGone
    );
    assert_eq!(lib.favourite, None);
    // A listed favourite stays, and nothing is saved.
    lib.favourite = Some("przygoda".into());
    assert_eq!(
        lib.on_event(Event::Instances(Ok(listed)), Some(Page::Instances), BACK),
        Effect::Nothing
    );
    assert_eq!(lib.favourite.as_deref(), Some("przygoda"));
}

/// Serwery and Światy: every game with its own listed under it on one page, those with servers
/// (worlds) first and the games' order otherwise; a row's id keeps its game, an action on it is about that game (the
/// chosen game follows), and a chosen game that went leaves the default.
#[test]
fn servers_and_worlds_list_every_games_own_under_it_and_act_on_the_rows_game() {
    let (mut lib, svc) = opened(Page::Servers);
    // Every game's list was read, our server put on each first.
    let games = lib.instance_list().len();
    assert_eq!(lib.game_servers.len(), games);
    // „Moja gra” (game 0) and „Przygoda” (game 2) have servers: they come first.
    assert_eq!(lib.overview(Page::Servers)[..2], [0, 2]);
    let rows = lib.rows(Page::Servers, BACK);
    let at = |id: FocusId| rows.iter().position(|r| r[0] == id).unwrap();
    assert!(at(ids::server_add(0)) < at(ids::server_add(2)));
    assert!(at(ids::server_add(2)) < at(ids::server_add(1)));
    // „Przygoda”'s server sits under its own „Dodaj serwer”, its id naming the game.
    let theirs = super::game_item(2, 0);
    assert_eq!(rows[at(ids::server_add(2)) + 1][0], ids::server(theirs));
    assert_eq!(lib.server_at(theirs).unwrap().address, "mc.playergency.com");
    // Remove on it: the question is about „Przygoda”, which becomes the chosen game.
    let effect = lib.activate(Page::Servers, ids::server_remove(theirs));
    assert!(
        matches!(effect, Effect::Ask(Confirm::RemoveServer { .. })),
        "{effect:?}"
    );
    assert_eq!(lib.instance, "przygoda");
    // „Dodaj serwer” of game 1 opens the form for that game.
    assert_eq!(
        lib.activate(Page::Servers, ids::server_add(1)),
        Effect::Open(Page::ServerForm)
    );
    assert_eq!(lib.instance, "optymalizacja");
    assert_eq!(
        lib.accept_label(Page::Servers, ids::server_edit(0)),
        Some(Str::LibEdit)
    );
    // Światy: only „Moja gra” has worlds; its rows come first, the others have none (named under the rows).
    lib.open(Page::Worlds);
    settle(&mut lib, &svc, Some(Page::Worlds));
    assert_eq!(lib.overview(Page::Worlds)[0], 0);
    let rows = lib.rows(Page::Worlds, BACK);
    assert_eq!(rows[0][0], ids::world(0));
    assert_eq!(lib.game_count(Page::Worlds, 1), 0);
    // A late list for one game never lands on another.
    lib.on_event(
        Event::Worlds {
            instance: "klasyka".into(),
            result: Ok(Vec::new()),
        },
        Some(Page::Worlds),
        BACK,
    );
    assert_eq!(lib.game_count(Page::Worlds, 0), 5);
    // A chosen game that went (removed elsewhere) leaves the default chosen.
    let mut gone = LibraryState::new("przygoda");
    gone.on_event(
        Event::Instances(Ok(fake::instances()[..2].to_vec())),
        None,
        BACK,
    );
    assert_eq!(gone.instance, "main");
}

/// A server copied or moved to another game: on its list once, off the first one when moved; an address the
/// target has already is not added twice.
/// A game before b1.8 keeps no server list. Serwery gives it no „Dodaj serwer”, reads and seeds
/// nothing there and names it under the last row; Kopiuj/przenieś never offers it, and with no other game left the
/// page says why.
#[test]
fn a_game_without_a_server_list_gets_no_servers_and_is_no_target() {
    let (mut lib, svc) = opened(Page::Servers);
    let mut games = fake::instances();
    games
        .iter_mut()
        .find(|g| g.id == "klasyka")
        .unwrap()
        .minecraft = "b1.7.3".into();
    lib.on_event(
        Event::Instances(Ok(games.clone())),
        Some(Page::Servers),
        BACK,
    );
    let g = (lib.instance_list().iter())
        .position(|i| i.id == "klasyka")
        .unwrap();
    assert!(!lib.has_server_list_in("klasyka"));
    assert!(lib.has_server_list_in("przygoda"));
    let rows = lib.rows(Page::Servers, BACK).concat();
    assert!(!rows.contains(&ids::server_add(g)), "{rows:?}");
    assert_eq!(lib.games_without_server_list(), [g]);
    // Reading the lists again asks nothing of it, and seeds nothing there.
    lib.take_requests();
    lib.open(Page::Servers);
    let asked = lib.take_requests();
    assert!(
        !asked.iter().any(|r| matches!(r,
            Request::Servers { instance } | Request::Act(Act::SeedServer { instance }) if instance == "klasyka")),
        "{asked:?}"
    );
    settle(&mut lib, &svc, Some(Page::Servers));
    lib.on_event(
        Event::Instances(Ok(games.clone())),
        Some(Page::Servers),
        BACK,
    );
    // Not a target.
    let home = super::game_item(0, 0);
    lib.activate(Page::Servers, ids::server_send(home));
    let targets: Vec<&str> = lib.targets().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(targets, ["optymalizacja", "przygoda"]);
    // Only old games besides: nothing to send to, and the page says why.
    for g in games.iter_mut().filter(|g| g.id != "main") {
        g.minecraft = "a1.2.6".into();
    }
    lib.on_event(Event::Instances(Ok(games)), Some(Page::WorldTarget), BACK);
    assert!(lib.targets().is_empty());
}

#[test]
fn a_server_is_copied_or_moved_to_another_games_list() {
    let (mut lib, svc) = opened(Page::Servers);
    let home = super::game_item(0, 0);
    let name = lib.server_at(home).unwrap().name.clone();
    assert_eq!(
        lib.activate(Page::Servers, ids::server_send(home)),
        Effect::Open(Page::WorldTarget)
    );
    lib.open(Page::WorldTarget);
    settle(&mut lib, &svc, Some(Page::WorldTarget));
    // The targets are the other games; „Szybka gra” first.
    assert_eq!(lib.targets()[0].id, "optymalizacja");
    lib.activate(Page::WorldTarget, ids::target(0));
    let effects = settle(&mut lib, &svc, Some(Page::WorldTarget));
    assert!(
        effects.contains(&Effect::Leave(Page::WorldTarget, Str::LibServerCopied)),
        "{effects:?}"
    );
    let there = svc.servers.servers("optymalizacja").unwrap();
    assert_eq!(there.iter().filter(|s| s.name == name).count(), 1);
    assert_eq!(svc.servers.servers("main").unwrap().len(), 5);
    // Again: the target has that address, nothing changes and the toast says so.
    let copied = lib.server_at(home).unwrap().id.clone();
    let again = svc.servers.send_to(
        "main",
        &copied,
        "optymalizacja",
        "26.3",
        false,
        crate::i18n::Lang::Pl,
    );
    assert!(matches!(again, Outcome::Note(_)), "{again:?}");
    assert_eq!(svc.servers.servers("optymalizacja").unwrap().len(), 1);
    // Moved: off „Moja gra”.
    let moved = svc.servers.send_to(
        "main",
        "creative",
        "klasyka",
        "1.8.9",
        true,
        crate::i18n::Lang::Pl,
    );
    assert_eq!(moved, Outcome::Done);
    assert_eq!(svc.servers.servers("main").unwrap().len(), 4);
    assert_eq!(svc.servers.servers("klasyka").unwrap().len(), 1);
}

/// Serwery reads every game's list, our server put on each first: the requests carry the game.
#[test]
fn servers_are_read_and_seeded_for_every_game() {
    let mut lib = LibraryState::new("main");
    lib.on_event(Event::Instances(Ok(fake::instances())), None, BACK);
    lib.take_requests();
    lib.open(Page::Servers);
    let asked = lib.take_requests();
    assert!(asked.contains(&Request::Servers {
        instance: "przygoda".into()
    }));
    assert!(asked.contains(&Request::Act(Act::SeedServer {
        instance: "przygoda".into()
    })));
}

/// „Stwórz własną paczkę”: Moje gry opens Nowa gra; a name is needed; the version is a release
/// with Fabric, the pad mod's own by default, stepped both ways; „Utwórz” makes the game (one
/// write, answered after its id), it is chosen, and its Mody opens on Przeglądaj with „Od
/// Playergency” under the kind: the pad mod on, switched off and on with A.
#[test]
fn a_game_of_the_players_own_is_made_and_proposes_our_mods_first() {
    let (mut lib, svc) = opened(Page::Instances);
    assert_eq!(
        lib.activate(Page::Instances, ids::NEW_GAME),
        Effect::Open(Page::NewGame)
    );
    lib.open(Page::NewGame);
    assert!(lib.loading(Page::NewGame));
    settle(&mut lib, &svc, Some(Page::NewGame));
    assert_eq!(
        lib.rows(Page::NewGame, BACK),
        vec![
            vec![ids::NEW_NAME],
            vec![ids::NEW_KIND],
            vec![ids::NEW_VERSION],
            vec![ids::NEW_LOADER],
            vec![ids::NEW_CREATE],
            vec![BACK]
        ]
    );
    // Every release (old versions: one without Fabric is made vanilla), newest first;
    // the pad mod's version chosen first.
    let versions: Vec<String> = (lib.new_game_versions().into_iter())
        .map(str::to_string)
        .collect();
    assert!(
        versions.iter().all(|v| !v.contains("snapshot")),
        "{versions:?}"
    );
    assert_eq!(versions.last().map(String::as_str), Some("1.8.9"));
    assert_eq!(lib.new_game_version(), Some(pgl_core::pad::MINECRAFT));
    assert!(lib.steps(Page::NewGame, ids::NEW_VERSION));
    lib.adjust(Page::NewGame, ids::NEW_VERSION, true);
    assert_eq!(lib.new_game_version(), Some(versions[1].as_str()));
    lib.adjust(Page::NewGame, ids::NEW_VERSION, false);
    assert_eq!(lib.new_game_version(), Some(pgl_core::pad::MINECRAFT));
    // A opens the list to pick from, a modal over the form (`in_the_app` drives it); a version
    // picked there is the game's.
    assert_eq!(
        lib.activate(Page::NewGame, ids::NEW_VERSION),
        Effect::PickVersion
    );
    assert!(lib.choose_new_game_version(2));
    assert_eq!(lib.new_game_version(), Some(versions[2].as_str()));
    assert!(!lib.choose_new_game_version(versions.len()));
    assert_eq!(lib.new_game_version(), Some(versions[2].as_str()));
    lib.adjust(Page::NewGame, ids::NEW_VERSION, false);
    lib.adjust(Page::NewGame, ids::NEW_VERSION, false);
    // No name: said, nothing sent.
    assert_eq!(
        lib.activate(Page::NewGame, ids::NEW_CREATE),
        Effect::Toast(ToastKind::Warning, Str::LibGameNeedsName)
    );
    assert!(lib.take_requests().is_empty());
    assert!(lib.field(Page::NewGame, ids::NEW_NAME).is_some());
    assert_eq!(
        lib.accept_label(Page::NewGame, ids::NEW_NAME),
        Some(Str::OskType)
    );
    lib.field_mut(Page::NewGame, ids::NEW_NAME)
        .unwrap()
        .set_text("  Moja paczka ");
    assert_eq!(
        lib.submit(Page::NewGame, ids::NEW_NAME),
        Effect::Focus(ids::NEW_VERSION)
    );
    assert_eq!(
        lib.activate(Page::NewGame, ids::NEW_CREATE),
        Effect::Nothing
    );
    let sent = lib.take_requests();
    let act = Act::NewOwnInstance {
        title: "Moja paczka".into(),
        minecraft: pgl_core::pad::MINECRAFT.into(),
        loader: Loader::Fabric,
    };
    assert_eq!(sent, vec![Request::Act(act.clone())]);
    assert!(act.writes_game_files() && Services::slow(&sent[0]));
    assert!(!lib.accepts(Page::NewGame, ids::NEW_CREATE));
    assert_eq!(
        lib.activate(Page::NewGame, ids::NEW_CREATE),
        Effect::Nothing,
        "a second A while it is made"
    );
    assert!(lib.take_requests().is_empty());
    // Served: its id first, then the answer (the write's end).
    let events = svc.serve(sent[0].clone());
    assert!(
        matches!(&events[..], [Event::OwnInstance(_), Event::Answer(a, Outcome::Done)] if *a == act)
    );
    let mut effects = Vec::new();
    for e in events {
        effects.push(lib.on_event(e, Some(Page::NewGame), BACK));
    }
    assert_eq!(effects.last(), Some(&Effect::NewGameMade));
    assert_eq!(lib.instance, "moja-paczka");
    assert_eq!(lib.new_game, NewGameForm::default());
    lib.open(Page::Mods);
    settle(&mut lib, &svc, Some(Page::Mods));
    assert_eq!(lib.mods_tab, ModsTab::Browse);
    let made = lib.instance_of("moja-paczka").unwrap();
    assert!(made.own && made.pad == Some(true));
    assert_eq!(made.name.pl, "Moja paczka");
    let rows = lib.rows(Page::Mods, BACK);
    assert_eq!(rows[1], vec![ids::SEARCH], "the field stays under the tabs");
    assert_eq!(
        rows[2],
        vec![ids::OUR_PAD, ids::PAD_CONTROLS],
        "ours before Modrinth's"
    );
    assert_eq!(rows[3], vec![ids::OUR_SPLIT], "an own game's split row");
    assert_eq!(rows[4], vec![ids::hit(0)]);
    // „Wsparcie pada” on: the pad stays; A says where it is switched off.
    assert_eq!(lib.accept_label(Page::Mods, ids::OUR_PAD), None);
    assert_eq!(
        lib.activate(Page::Mods, ids::OUR_PAD),
        Effect::Toast(ToastKind::Info, Str::LibPadFixed)
    );
    assert!(lib.take_requests().is_empty());
    // Zainstalowane lists it „od Playergency”, with no Usuń beside it.
    lib.tab(Page::Mods, false);
    settle(&mut lib, &svc, Some(Page::Mods));
    let installed = lib.rows(Page::Mods, BACK);
    assert!(
        installed.contains(&vec![ids::PAD_INSTALLED]),
        "{installed:?}"
    );
    // A says nothing to switch: the hint bar's plain „Wybierz”, never „Włącz”/„Wyłącz”.
    assert_eq!(lib.accept_label(Page::Mods, ids::PAD_INSTALLED), None);
    assert_eq!(
        lib.activate(Page::Mods, ids::PAD_INSTALLED),
        Effect::Toast(ToastKind::Info, Str::LibPadFixed)
    );
    lib.tab(Page::Mods, true);
    settle(&mut lib, &svc, Some(Page::Mods));
    // A game whose pad is off (from before the rule) can have it switched on, then it stays.
    for e in svc.serve(Request::Act(Act::SetPad {
        instance: "moja-paczka".into(),
        on: false,
    })) {
        lib.on_event(e, Some(Page::Mods), BACK);
    }
    settle(&mut lib, &svc, Some(Page::Mods));
    assert_eq!(lib.instance_of("moja-paczka").unwrap().pad, Some(false));
    assert!(
        !lib.rows(Page::Mods, BACK)
            .contains(&vec![ids::PAD_INSTALLED])
    );
    assert_eq!(
        lib.accept_label(Page::Mods, ids::OUR_PAD),
        Some(Str::LibTurnOn)
    );
    for (on, said) in [(true, Str::LibPadOn)] {
        assert_eq!(lib.activate(Page::Mods, ids::OUR_PAD), Effect::Nothing);
        let sent = lib.take_requests();
        let act = Act::SetPad {
            instance: "moja-paczka".into(),
            on,
        };
        assert_eq!(sent, vec![Request::Act(act.clone())]);
        assert!(act.writes_game_files());
        let mut effects = Vec::new();
        for e in svc.serve(sent[0].clone()) {
            effects.push(lib.on_event(e, Some(Page::Mods), BACK));
        }
        effects.extend(settle(&mut lib, &svc, Some(Page::Mods)));
        assert!(
            effects.contains(&Effect::Toast(ToastKind::Info, said)),
            "{effects:?}"
        );
        assert_eq!(lib.instance_of("moja-paczka").unwrap().pad, Some(on));
    }
    // Only mods: shaders and resource packs have none of ours.
    edit_kind(&mut lib, &svc, ContentKind::Shader);
    lib.tab(Page::Mods, true);
    assert!(
        !lib.rows(Page::Mods, BACK)
            .contains(&vec![ids::OUR_PAD, ids::PAD_CONTROLS])
    );
}

/// Nowa gra's loader row: every loader the version runs (Fabric, Vanilla, Quilt,
/// NeoForge on 1.20.6; no NeoForge on 1.19.4, older than NeoForge), by pad (Right, Left, A) as by keyboard and mouse (the same `adjust`/`activate`); a NeoForge game is made
/// and saved with NeoForge's version, as Wersja gry saves one.
#[test]
fn nowa_gra_offers_every_loader_the_version_runs_and_makes_a_neoforge_game() {
    let (mut lib, svc) = opened(Page::NewGame);
    settle(&mut lib, &svc, Some(Page::NewGame));
    let at = |lib: &LibraryState, v: &str| {
        lib.new_game_versions()
            .iter()
            .position(|x| *x == v)
            .unwrap()
    };
    let i = at(&lib, "1.20.6");
    assert!(lib.choose_new_game_version(i));
    assert_eq!(
        lib.new_game_loaders(),
        [
            Loader::Fabric,
            Loader::Vanilla,
            Loader::Quilt,
            Loader::NeoForge
        ]
    );
    assert!(
        lib.rows(Page::NewGame, BACK)
            .contains(&vec![ids::NEW_LOADER])
    );
    assert!(lib.steps(Page::NewGame, ids::NEW_LOADER));
    assert_eq!(lib.new_game_loader(), Loader::Fabric);
    lib.adjust(Page::NewGame, ids::NEW_LOADER, false);
    assert_eq!(
        lib.new_game_loader(),
        Loader::NeoForge,
        "Left from Fabric wraps to the last"
    );
    lib.adjust(Page::NewGame, ids::NEW_LOADER, true);
    assert_eq!(lib.new_game_loader(), Loader::Fabric);
    assert_eq!(
        lib.activate(Page::NewGame, ids::NEW_LOADER),
        Effect::Nothing
    );
    assert_eq!(
        lib.new_game_loader(),
        Loader::Vanilla,
        "A steps as Right does"
    );
    lib.adjust(Page::NewGame, ids::NEW_LOADER, true);
    lib.adjust(Page::NewGame, ids::NEW_LOADER, true);
    assert_eq!(lib.new_game_loader(), Loader::NeoForge);
    // A version NeoForge does not run: the choice falls back to the first offered.
    let j = at(&lib, "1.19.4");
    assert!(lib.choose_new_game_version(j));
    assert_eq!(
        lib.new_game_loaders(),
        [Loader::Fabric, Loader::Vanilla, Loader::Quilt]
    );
    assert_eq!(lib.new_game_loader(), Loader::Fabric);
    assert!(lib.choose_new_game_version(i));
    assert_eq!(
        lib.new_game_loader(),
        Loader::NeoForge,
        "the choice is kept where it runs"
    );
    lib.field_mut(Page::NewGame, ids::NEW_NAME)
        .unwrap()
        .set_text("Neo");
    assert_eq!(
        lib.activate(Page::NewGame, ids::NEW_CREATE),
        Effect::Nothing
    );
    let sent = lib.take_requests();
    assert_eq!(
        sent,
        vec![Request::Act(Act::NewOwnInstance {
            title: "Neo".into(),
            minecraft: "1.20.6".into(),
            loader: Loader::NeoForge,
        })]
    );
    // The game is NeoForge from the moment it is made (Mody opens on it at once): no save comes after it
    // (1.0.0-test.1: a vanilla game saved as NeoForge later browsed vanilla until its first Play).
    let mut effects = Vec::new();
    for e in svc.serve(sent[0].clone()) {
        effects.push(lib.on_event(e, Some(Page::NewGame), BACK));
    }
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, Effect::SaveVersion { .. })),
        "{effects:?}"
    );
    assert_eq!(effects.last(), Some(&Effect::NewGameMade), "{effects:?}");
    let made = (svc.instances.instances().unwrap().into_iter())
        .find(|i| i.name.get(Lang::Pl) == "Neo")
        .unwrap();
    assert_eq!(
        (made.loader, made.minecraft.as_str()),
        (Loader::NeoForge, "1.20.6")
    );
}

/// Nowa gra on Forge: the loader row reaches Forge where Forge's listing has the version (not elsewhere), the game is
/// made a Forge game at once, and it has no pad (our mod has no Forge build).
#[test]
fn nowa_gra_makes_a_forge_game_without_our_pad() {
    let (mut lib, svc) = opened(Page::NewGame);
    settle(&mut lib, &svc, Some(Page::NewGame));
    let at = |lib: &LibraryState, v: &str| {
        lib.new_game_versions()
            .iter()
            .position(|x| *x == v)
            .unwrap()
    };
    assert!(lib.choose_new_game_version(at(&lib, "1.20.6")));
    assert!(!lib.new_game_loaders().contains(&Loader::Forge));
    assert!(lib.choose_new_game_version(at(&lib, "1.20.1")));
    assert_eq!(lib.new_game_loaders().last(), Some(&Loader::Forge));
    lib.adjust(Page::NewGame, ids::NEW_LOADER, false);
    assert_eq!(
        lib.new_game_loader(),
        Loader::Forge,
        "Left from Fabric wraps to the last"
    );
    lib.field_mut(Page::NewGame, ids::NEW_NAME)
        .unwrap()
        .set_text("Kuźnia");
    assert_eq!(
        lib.activate(Page::NewGame, ids::NEW_CREATE),
        Effect::Nothing
    );
    let sent = lib.take_requests();
    assert_eq!(
        sent,
        vec![Request::Act(Act::NewOwnInstance {
            title: "Kuźnia".into(),
            minecraft: "1.20.1".into(),
            loader: Loader::Forge,
        })]
    );
    let mut effects = Vec::new();
    for e in svc.serve(sent[0].clone()) {
        effects.push(lib.on_event(e, Some(Page::NewGame), BACK));
    }
    assert_eq!(effects.last(), Some(&Effect::NewGameMade), "{effects:?}");
    let made = (svc.instances.instances().unwrap().into_iter())
        .find(|i| i.name.get(Lang::Pl) == "Kuźnia")
        .unwrap();
    assert_eq!(
        (made.loader, made.minecraft.as_str(), made.pad, made.split),
        (Loader::Forge, "1.20.1", None, None)
    );
}

/// „Od Playergency” is not on the default game (a ready pack's game has it: the pack test), nor on a game of a version
/// whose module is not released (1.20.1 in 1.0: it runs vanilla, the switches are hidden; `pgl_core::modules`).
#[test]
fn our_mods_show_only_in_the_players_own_game_and_never_on_where_they_cannot_run() {
    let (mut lib, svc) = opened(Page::Mods);
    lib.tab(Page::Mods, true);
    assert!(
        !lib.rows(Page::Mods, BACK)
            .contains(&vec![ids::OUR_PAD, ids::PAD_CONTROLS])
    );
    let act = Act::NewOwnInstance {
        title: "Stara".into(),
        minecraft: "1.20.1".into(),
        loader: Loader::Fabric,
    };
    let mut made = None;
    for e in svc.serve(Request::Act(act)) {
        if let Event::OwnInstance(id) = &e {
            made = Some(id.clone());
        }
        lib.on_event(e, Some(Page::Mods), BACK);
    }
    assert_eq!(made.as_deref(), Some("stara"));
    lib.open(Page::Mods);
    settle(&mut lib, &svc, Some(Page::Mods));
    let made = lib.instance_of("stara").unwrap();
    assert_eq!((made.pad, made.split), (None, None));
    let rows = lib.rows(Page::Mods, BACK);
    assert!(
        !rows
            .iter()
            .flatten()
            .any(|r| *r == ids::OUR_PAD || *r == ids::OUR_SPLIT),
        "{rows:?}"
    );
    assert!(lib.take_requests().is_empty());
    // A failed make frees „Utwórz” again and says why.
    let mut lib = LibraryState::new("main");
    lib.new_game.creating = true;
    let failed = Act::NewOwnInstance {
        title: String::new(),
        minecraft: "26.3".into(),
        loader: Loader::Fabric,
    };
    let effect = lib.on_event(
        Event::Answer(failed, Outcome::Failed("Podaj nazwę gry.".into())),
        Some(Page::NewGame),
        BACK,
    );
    assert_eq!(
        effect,
        Effect::Say(ToastKind::Error, "Podaj nazwę gry.".into())
    );
    assert!(!lib.new_game.creating);
}

/// Release 1.0 (`pgl_core::modules`): a new game of a version whose module is not released (Beta
/// b1.7.3, whose pad jar is built) is made vanilla – no Ornithe loader, no pad – and Mody shows none of our rows; a
/// released version (26.3) gets Fabric, the pad and the rows.
#[test]
fn a_version_not_released_is_made_vanilla_and_shows_none_of_our_rows() {
    let (mut lib, svc) = opened(Page::Mods);
    let make = |lib: &mut LibraryState, title: &str, minecraft: &str| {
        let act = Act::NewOwnInstance {
            title: title.into(),
            minecraft: minecraft.into(),
            loader: Loader::Fabric,
        };
        for e in svc.serve(Request::Act(act)) {
            lib.on_event(e, Some(Page::Mods), BACK);
        }
        lib.open(Page::Mods);
        settle(lib, &svc, Some(Page::Mods));
        if lib.mods_tab != ModsTab::Browse {
            lib.tab(Page::Mods, true);
            settle(lib, &svc, Some(Page::Mods));
        }
    };
    make(&mut lib, "Beta", "b1.7.3");
    let beta = lib.instance_of("beta").unwrap();
    assert_eq!(
        (beta.loader, beta.pad, beta.split),
        (Loader::Vanilla, None, None)
    );
    assert_eq!(lib.instance, "beta");
    let rows = lib.rows(Page::Mods, BACK);
    assert!(
        !rows
            .iter()
            .flatten()
            .any(|r| *r == ids::OUR_PAD || *r == ids::OUR_SPLIT),
        "{rows:?}"
    );
    make(&mut lib, "Nowa", "26.3");
    let new = lib.instance_of("nowa").unwrap();
    assert_eq!((new.loader, new.pad), (Loader::Fabric, Some(true)));
    assert_eq!(lib.instance, "nowa");
    assert!(
        lib.rows(Page::Mods, BACK)
            .contains(&vec![ids::OUR_PAD, ids::PAD_CONTROLS])
    );
}

/// Wersja gry has four tabs (Wydania, Snapshoty, Beta, Alpha) on LB and RB, round both ways; an old version is set
/// with the loader shown (Ornithe's, picked by `resolve`).
#[test]
fn versions_have_four_kinds_and_an_old_version_gets_the_loader() {
    // Needs the unreleased modules' jars: runs in the `all-jars` build (the private workspace's tests).
    if !pgl_core::pad::ALL_JARS {
        return;
    }
    // A module not released in 1.0: its code stays and is tested with every module on (pgl_core::modules).
    pgl_core::modules::scoped(true, || {
        let (mut lib, svc) = opened(Page::Versions);
        let kinds: Vec<VersionKind> = (0..4)
            .map(|_| {
                let k = lib.kind;
                lib.tab(Page::Versions, true);
                k
            })
            .collect();
        assert_eq!(kinds, VersionKind::ALL);
        assert_eq!(lib.kind, VersionKind::Release, "round");
        lib.tab(Page::Versions, false);
        assert_eq!(lib.kind, VersionKind::Alpha);
        assert_eq!(lib.tab_index(Page::Versions), 3);
        lib.tab(Page::Versions, false);
        assert_eq!(lib.kind, VersionKind::Beta);
        let shown: Vec<&str> = lib
            .shown_versions()
            .iter()
            .map(|(v, _)| v.id.as_str())
            .collect();
        assert_eq!(shown, ["b1.7.3", "b1.6.6"]);
        assert_eq!(lib.shown_loader(), Loader::Fabric);
        assert_eq!(
            lib.activate(Page::Versions, ids::version(0)),
            Effect::Nothing
        );
        let sent = lib.take_requests();
        assert!(
            matches!(&sent[..], [Request::Act(Act::SetVersion { version, loader: Loader::Fabric, .. })] if version == "b1.7.3"),
            "{sent:?}"
        );
        let _ = svc;
    });
}

/// Wersja gry on Legacy Fabric: the loader row reaches it, only the releases its meta lists are shown,
/// none marked „bez Fabric”'s way, and a pick saves Legacy Fabric (never vanilla, never Ornithe's Fabric); Babric
/// lists b1.7.3 on Beta.
#[test]
fn legacy_fabric_and_babric_are_loader_choices_on_their_versions() {
    let (mut lib, _svc) = opened(Page::Versions);
    let info = lib.versions.ready().expect("versions").clone();
    assert!(info.offers("1.8.9", Loader::LegacyFabric));
    assert!(!info.offers("26.3", Loader::LegacyFabric));
    assert!(info.offers("b1.7.3", Loader::Babric));
    assert!(info.loaders_of("b1.7.3").contains(&Loader::Babric));
    lib.loader = Some(Loader::LegacyFabric);
    let shown: Vec<String> = (lib.shown_versions().iter())
        .map(|(v, _)| v.id.clone())
        .collect();
    assert!(!shown.is_empty(), "Legacy Fabric's releases are listed");
    assert!(
        shown.iter().all(|id| info.offers(id, Loader::LegacyFabric)),
        "{shown:?}"
    );
    assert_eq!(
        lib.activate(Page::Versions, ids::version(0)),
        Effect::Nothing
    );
    let sent = lib.take_requests();
    assert!(
        matches!(&sent[..], [Request::Act(Act::SetVersion { loader: Loader::LegacyFabric, version, .. })] if *version == shown[0]),
        "{sent:?}"
    );
}

/// Nowa gra: „Rodzaj wersji” chooses the kind, the version row steps through it, LB and RB jump
/// ten versions (stopping at the ends); a Beta game gets Ornithe's loader (no choice, easy by
/// default) and the Beta pad jar; an Alpha game gets the loader and the pad.
#[test]
fn new_game_on_an_old_version_gets_ornithe_and_the_version_row_pages() {
    // Needs the unreleased modules' jars: runs in the `all-jars` build (the private workspace's tests).
    if !pgl_core::pad::ALL_JARS {
        return;
    }
    // A module not released in 1.0: its code stays and is tested with every module on (pgl_core::modules).
    pgl_core::modules::scoped(true, || {
        let (mut lib, svc) = opened(Page::NewGame);
        let rows = lib.rows(Page::NewGame, BACK);
        assert_eq!(rows[1], vec![ids::NEW_KIND]);
        assert_eq!(rows[2], vec![ids::NEW_VERSION]);
        assert!(lib.steps(Page::NewGame, ids::NEW_KIND));
        // Releases: the pad's version first; RB pages to the tenth older, again to the oldest; LB back.
        assert_eq!(lib.new_game_version(), Some(pgl_core::pad::MINECRAFT));
        let all: Vec<String> = lib
            .new_game_versions()
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(all.len(), 14);
        assert!(lib.page(Page::NewGame, ids::NEW_VERSION, true));
        assert_eq!(lib.new_game_version(), Some(all[10].as_str()));
        assert!(lib.page(Page::NewGame, ids::NEW_VERSION, true));
        assert_eq!(
            lib.new_game_version(),
            Some(all[13].as_str()),
            "stops at the oldest"
        );
        assert!(lib.page(Page::NewGame, ids::NEW_VERSION, false));
        assert_eq!(lib.new_game_version(), Some(all[3].as_str()));
        assert!(lib.page(Page::NewGame, ids::NEW_VERSION, false));
        assert_eq!(
            lib.new_game_version(),
            Some(all[0].as_str()),
            "stops at the newest"
        );
        assert!(
            !lib.page(Page::NewGame, ids::NEW_KIND, true),
            "only the version row pages"
        );
        // Beta.
        lib.adjust(Page::NewGame, ids::NEW_KIND, true);
        lib.adjust(Page::NewGame, ids::NEW_KIND, true);
        assert_eq!(lib.new_game.kind, VersionKind::Beta);
        assert_eq!(lib.new_game_versions(), ["b1.7.3", "b1.6.6"]);
        assert_eq!(lib.new_game_version(), Some("b1.7.3"));
        assert!(lib.has_fabric("b1.7.3"));
        lib.field_mut(Page::NewGame, ids::NEW_NAME)
            .unwrap()
            .set_text("Beta");
        assert_eq!(
            lib.activate(Page::NewGame, ids::NEW_CREATE),
            Effect::Nothing
        );
        let sent = lib.take_requests();
        for e in svc.serve(sent[0].clone()) {
            lib.on_event(e, Some(Page::NewGame), BACK);
        }
        lib.open(Page::Mods);
        settle(&mut lib, &svc, Some(Page::Mods));
        let made = lib.instance_of("beta").unwrap();
        assert_eq!(
            (made.loader, made.pad),
            (Loader::Fabric, Some(true)),
            "Beta has its pad module (mod/dist-beta.lock lists b1.7.3)"
        );
        // Alpha: the loader and the Alpha pad jar.
        lib.open(Page::NewGame);
        settle(&mut lib, &svc, Some(Page::NewGame));
        while lib.new_game.kind != VersionKind::Alpha {
            lib.adjust(Page::NewGame, ids::NEW_KIND, true);
        }
        assert_eq!(lib.new_game_version(), Some("a1.2.6"));
        lib.field_mut(Page::NewGame, ids::NEW_NAME)
            .unwrap()
            .set_text("Alpha");
        assert_eq!(
            lib.activate(Page::NewGame, ids::NEW_CREATE),
            Effect::Nothing
        );
        let sent = lib.take_requests();
        for e in svc.serve(sent[0].clone()) {
            lib.on_event(e, Some(Page::NewGame), BACK);
        }
        lib.open(Page::Mods);
        settle(&mut lib, &svc, Some(Page::Mods));
        let made = lib.instance_of("alpha").unwrap();
        assert_eq!(
            (made.minecraft.as_str(), made.loader, made.pad),
            ("a1.2.6", Loader::Fabric, Some(true))
        );
    });
}

/// B2 review: Fabric's list not readable (no network) on the pad's own version: the game is still
/// made, on the loader the pad was built with.
#[test]
fn a_new_game_on_the_pads_version_survives_fabric_being_unreachable() {
    struct NoFabric;
    impl VersionCatalog for NoFabric {
        fn versions(&self) -> Result<Vec<GameVersion>, String> {
            Err("offline".into())
        }
        fn current(&self, _: &str) -> Result<(String, Loader), String> {
            Err("offline".into())
        }
        fn fabric_supports(&self, _: &str) -> bool {
            false
        }
        fn resolve(&self, _: &str, loader: Loader) -> Result<Option<String>, String> {
            match loader {
                Loader::Fabric
                | Loader::Quilt
                | Loader::NeoForge
                | Loader::Forge
                | Loader::LegacyFabric
                | Loader::Babric => Err("Fabric: offline".into()),
                Loader::Vanilla => Ok(None),
            }
        }
    }
    let svc = Services {
        versions: std::sync::Arc::new(NoFabric),
        ..Services::fake()
    };
    let (id, outcome) = svc.new_own_instance("Na padzie", pgl_core::pad::MINECRAFT, Loader::Fabric);
    assert_eq!(outcome, Outcome::Done);
    let mut lib = LibraryState::new("main");
    lib.open(Page::Mods);
    settle(&mut lib, &svc, Some(Page::Mods));
    let made = lib.instance_of(id.as_deref().unwrap()).unwrap();
    assert_eq!(made.loader, Loader::Fabric);
    assert_eq!(made.pad, Some(true), "the pad's own loader keeps the pad");
}

/// Note 17: a ready pack's Mody list is read-only with one action, „Zrób z tego swoją grę”;
/// a change asked of it anyway (a switch, an install from Przeglądaj) makes an own copy first,
/// says so in one sentence, lands there, and the copy is the chosen (current) game.
#[test]
fn a_ready_packs_mods_are_read_only_and_a_change_lands_in_an_own_copy() {
    let svc = Services::fake();
    let pack = (packs::ready().unwrap().into_iter())
        .find(|p| p.id == "split")
        .unwrap();
    let id = svc.instances.create(&pack, None).unwrap();
    let mut lib = LibraryState::new(&id);
    lib.open(Page::Instances);
    settle(&mut lib, &svc, Some(Page::Instances));
    lib.open(Page::Mods);
    settle(&mut lib, &svc, Some(Page::Mods));
    assert!(lib.ready_pack_shown());
    // A pack's own mod row does nothing, so the hint bar offers no verb for it.
    assert_eq!(lib.accept_label(Page::Mods, ids::installed(0)), None);
    let rows = lib.rows(Page::Mods, BACK);
    let flat: Vec<FocusId> = rows.iter().flatten().copied().collect();
    assert!(flat.contains(&ids::OWN_COPY));
    assert!(
        !flat
            .iter()
            .any(|f| matches!(f.name, "mod-remove" | "mod-update" | "mod-update-all"))
    );
    let n = lib.mods.ready().map_or(0, Vec::len);
    assert!(n > 0);
    assert!(!lib.accepts(Page::Mods, ids::installed(0)));
    assert_eq!(lib.activate(Page::Mods, ids::installed(0)), Effect::Nothing);
    assert!(
        lib.take_requests().is_empty(),
        "a row of a ready pack switches nothing"
    );

    // A change asked of the service anyway: the copy first, the change there, one sentence.
    let events = svc.serve(Request::Act(Act::ToggleMod {
        instance: id.clone(),
        id: "x.jar".into(),
        on: false,
    }));
    let Some(Event::Copied { from, to }) = events.first().cloned() else {
        panic!("{events:?}");
    };
    assert_eq!(from, id);
    assert_eq!(to, "lekka-moja");
    match events.last() {
        Some(Event::Answer(Act::ToggleMod { instance, .. }, Outcome::Note(n)))
        | Some(Event::Answer(Act::ToggleMod { instance, .. }, Outcome::Failed(n))) => {
            assert_eq!(instance, &to);
            assert!(n.starts_with("Gotowa paczka zostaje"), "{n}");
        }
        other => panic!("{other:?}"),
    }
    for e in events {
        lib.on_event(e, Some(Page::Mods), BACK);
    }
    settle(&mut lib, &svc, Some(Page::Mods));
    assert_eq!(lib.instance, to);
    assert!(!lib.ready_pack_shown());
    assert_eq!(svc.instances.pack_of(&id).as_deref(), Some("split"));

    // „Zrób z tego swoją grę” itself: a second copy, chosen.
    lib.choose(&id, Some(Page::Mods));
    settle(&mut lib, &svc, Some(Page::Mods));
    assert_eq!(lib.activate(Page::Mods, ids::OWN_COPY), Effect::Nothing);
    let effects = settle(&mut lib, &svc, Some(Page::Mods));
    assert!(
        effects.contains(&Effect::Toast(ToastKind::Info, Str::LibMadeOwn)),
        "{effects:?}"
    );
    assert_eq!(lib.instance, "lekka-moja-2");
}

/// Notes 16 and 19 and the redesign: Graj's slider has the three ready packs, an installed
/// one's card menu „Graj · Duplikuj · Eksportuj · Odinstaluj”, a ready pack not installed none; the Library's
/// „Edytuj” of a game is „Mody · Wersja gry · Duplikuj · Eksportuj · Usuń” (a ready pack's without Wersja gry and
/// with Odinstaluj), never Graj; Mody opens that game's Mody. Usuń and Odinstaluj ask first with both keeps on,
/// Odinstaluj's other way makes the pack the player's own.
#[test]
fn a_cards_menu_has_the_items_of_its_kind_and_asks_before_removing() {
    let mut lib = LibraryState::new("main");
    let mut list = fake::instances();
    list[1].pack = Some("split".into());
    // On the pack's version: no move starts by itself here.
    list[1].minecraft = packs::PACKS_MINECRAFT.into();
    list[2].own = true;
    lib.on_event(Event::Instances(Ok(list)), None, BACK);
    lib.on_event(Event::Packs(packs::ready()), None, BACK);
    let slides = lib.slides();
    assert_eq!(slides.len(), 3, "the three ready packs");
    let at = |s: Slide| slides.iter().position(|x| *x == s).unwrap();
    let items = |i: usize| lib.card_menu(i).map(|m| m.items);
    use CardItem::*;
    assert_eq!(
        items(at(Slide::Game("optymalizacja".into()))),
        Some(vec![Play, Duplicate, Export, Folder, Uninstall])
    );
    let not_installed = slides
        .iter()
        .position(|s| matches!(s, Slide::Ready(_)))
        .unwrap();
    assert_eq!(items(not_installed), None);
    // Edytuj in the Library.
    let edit = |id: &str| lib.edit_menu(id).map(|m| m.items);
    // Ikona for a game of the player's own only.
    assert_eq!(
        edit("przygoda"),
        Some(vec![
            Mods,
            Shaders,
            ResourcePacks,
            Version,
            Logo,
            Duplicate,
            Export,
            Folder,
            Remove
        ])
    );
    assert_eq!(
        edit("main"),
        Some(vec![
            Mods,
            Shaders,
            ResourcePacks,
            Version,
            Logo,
            Duplicate,
            Export,
            Folder,
            Remove
        ])
    );
    assert_eq!(
        edit("optymalizacja"),
        Some(vec![
            Mods,
            Shaders,
            ResourcePacks,
            Duplicate,
            Export,
            Folder,
            Uninstall
        ])
    );
    // Where no folder opens (Steam's gaming mode, no file manager): no „Otwórz folder”, as Skórka's files.
    let card = at(Slide::Game("optymalizacja".into()));
    lib.open_folders = false;
    assert!(!lib.edit_menu("main").unwrap().items.contains(&Folder));
    assert!(!lib.card_menu(card).unwrap().items.contains(&Folder));
    lib.open_folders = true;
    // „Otwórz folder” asks the service to open the game's own folder; nothing else changes.
    let menu = lib.edit_menu("main").unwrap();
    assert_eq!(lib.card_chosen(&menu, Folder), Effect::Nothing);
    assert!(
        lib.take_requests()
            .contains(&Request::Act(Act::OpenGameFolder {
                instance: "main".into()
            })),
        "the folder is asked for"
    );
    let menu = lib.edit_menu("przygoda").unwrap();
    assert_eq!(lib.card_chosen(&menu, Mods), Effect::Open(Page::Mods));
    assert_eq!(lib.instance, "przygoda", "Mody of the tile's game");
    assert_eq!(
        lib.card_chosen(&menu, Version),
        Effect::Open(Page::Versions)
    );
    assert_eq!(lib.card_chosen(&menu, Logo), Effect::Open(Page::Logo));
    // Usuń asks, both keeps on; „Tak” removes keeping both.
    let Effect::Ask(confirm) = lib.card_chosen(&menu, Remove) else {
        panic!()
    };
    assert!(matches!(
        &confirm,
        Confirm::RemoveInstance {
            ready: false,
            keep_worlds: true,
            keep_servers: true,
            ..
        }
    ));
    assert!(!LibraryState::has_alt(&confirm));
    lib.confirmed(&confirm);
    assert_eq!(
        lib.take_requests(),
        [Request::Act(Act::RemoveInstance {
            id: "przygoda".into(),
            keep_worlds: true,
            keep_servers: true
        })]
    );
    // Odinstaluj asks too, and its other way is „Zrób z tego swoją grę”, in place.
    let menu = lib
        .card_menu(at(Slide::Game("optymalizacja".into())))
        .unwrap();
    let Effect::Ask(confirm) = lib.card_chosen(&menu, Uninstall) else {
        panic!()
    };
    assert!(LibraryState::has_alt(&confirm));
    lib.confirmed_alt(&confirm);
    assert_eq!(
        lib.take_requests(),
        [Request::Act(Act::MakeOwn {
            instance: "optymalizacja".into()
        })]
    );
}

/// Note 20 on real stores in a temp data folder: removing with both keeps copies the worlds out of
/// `instances/` and the servers into the kept list before the folder goes; a copy that fails
/// removes nothing and says so; a kept world goes back into a game on the same or a newer
/// Minecraft, or – with none – into a new own pack on its version, the current one after; kept
/// servers merge into a list without doubles.
#[test]
fn a_removed_packs_worlds_and_servers_are_kept_and_come_back() {
    use pgl_core::instance::{self, DEFAULT_INSTANCE, InstanceConfig};
    let dir = tempfile::tempdir().unwrap();
    let layout = pgl_core::Layout::new(dir.path());
    let dirs = instances::GameDirs::core(layout.clone());
    let lang = Arc::new(LangCell::default());
    let svc = Services {
        instances: Arc::new(instances::GameInstances::new(dirs.clone(), lang.clone())),
        worlds: Arc::new(worlds::SavesFolder::of(dirs.clone(), lang.clone(), false)),
        servers: Arc::new(servers::DatServers::of(dirs.clone(), lang.clone())),
        ..Services::fake()
    };
    instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "1.21.4")).unwrap();
    instance::create(&layout, &InstanceConfig::new("stara", "26.3")).unwrap();
    let saves = dirs.game("stara").unwrap().join("saves");
    let level = |name: &str| worlds::Level {
        name: name.into(),
        mode: GameMode::Survival,
        version: "26.3".into(),
        last_played: 0,
        storage: Some(19133),
    };
    for w in ["Dom", "Wyspa"] {
        std::fs::create_dir_all(saves.join(w).join("region")).unwrap();
        worlds::write_level(&saves.join(w), &level(w), false).unwrap();
    }
    assert_eq!(
        svc.servers
            .add("stara", "Playergency", "mc.playergency.com"),
        Outcome::Done
    );
    assert_eq!(
        svc.servers.add("stara", "Kolega", "kolega.pl"),
        Outcome::Done
    );
    assert_eq!(
        svc.servers.add(DEFAULT_INSTANCE, "Kolega", "KOLEGA.pl"),
        Outcome::Done
    );
    let remove = |keep| {
        svc.serve(Request::Act(Act::RemoveInstance {
            id: "stara".into(),
            keep_worlds: keep,
            keep_servers: keep,
        }))
    };

    // A copy that cannot be made (the kept folder is a file): nothing removed, the player told.
    let kept_dir = dir.path().join(worlds::KEPT_DIR);
    std::fs::write(&kept_dir, "x").unwrap();
    let Some(Event::Answer(_, Outcome::Failed(why))) = remove(true).pop() else {
        panic!()
    };
    assert!(why.contains("Nic nie zostało usunięte"), "{why}");
    assert!(saves.join("Dom/level.dat").is_file());
    assert!(layout.instance("stara").unwrap().is_dir());
    std::fs::remove_file(&kept_dir).unwrap();

    // Kept, then removed.
    assert!(matches!(
        remove(true).pop(),
        Some(Event::Answer(_, Outcome::Done))
    ));
    assert!(!layout.instance("stara").unwrap().exists());
    let kept = svc.worlds.kept();
    let names: Vec<&str> = kept.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(names, ["Dom", "Wyspa"]);
    assert!(kept_dir.join("Dom/region").is_dir());
    assert_eq!(svc.servers.kept().len(), 2);

    // Kept servers into the default game: the address it has already is skipped.
    assert!(matches!(
        svc.serve(Request::Act(Act::RestoreKeptServers {
            instance: DEFAULT_INSTANCE.into()
        }))
        .pop(),
        Some(Event::Answer(_, Outcome::Done))
    ));
    let list = svc.servers.servers(DEFAULT_INSTANCE).unwrap();
    let addresses: Vec<&str> = list.iter().map(|s| s.address.as_str()).collect();
    assert_eq!(addresses.len(), 2, "{addresses:?}");

    // No game is on 26.3 or newer (the default is 1.21.4): A offers a new pack on 26.3.
    let mut lib = LibraryState::new(DEFAULT_INSTANCE);
    lib.open(Page::Worlds);
    settle(&mut lib, &svc, Some(Page::Worlds));
    assert_eq!(lib.kept_worlds.len(), 2);
    let rows = lib.rows(Page::Worlds, BACK);
    assert!(rows.contains(&vec![ids::kept_world(0), ids::kept_forget(0)]));
    let Effect::Ask(confirm) = lib.activate(Page::Worlds, ids::kept_world(0)) else {
        panic!()
    };
    assert!(matches!(&confirm, Confirm::NewPackWithWorld { minecraft, .. } if minecraft == "26.3"));
    lib.confirmed(&confirm);
    settle(&mut lib, &svc, Some(Page::Worlds));
    let made = lib.instance.clone();
    assert_ne!(made, DEFAULT_INSTANCE, "the new pack is the current one");
    let cfg = instance::load(&layout, &made).unwrap();
    assert_eq!(
        (cfg.minecraft.as_str(), cfg.title.as_deref()),
        ("26.3", Some("Dom"))
    );
    assert!(
        dirs.game(&made)
            .unwrap()
            .join("saves/Dom/level.dat")
            .is_file()
    );
    // The kept copy stays until it is removed; now a game fits, so A restores into it.
    assert_eq!(svc.worlds.kept().len(), 2);
    assert_eq!(
        lib.activate(Page::Worlds, ids::kept_world(0)),
        Effect::Nothing
    );
    settle(&mut lib, &svc, Some(Page::Worlds));
    assert!(
        dirs.game(&made)
            .unwrap()
            .join("saves/Dom (2)/level.dat")
            .is_file()
    );
    lib.activate(Page::Worlds, ids::kept_forget(0));
    settle(&mut lib, &svc, Some(Page::Worlds));
    assert_eq!(lib.kept_worlds.len(), 1);
}

#[cfg(unix)]
/// Review 4–6 and 8: keeping before a removal keeps every folder in `saves/` (a world without a
/// readable `level.dat` too) and fails – removing nothing – on a link inside a world; a kept
/// servers file that does not read is never overwritten and stops the removal, and the worlds
/// kept by that attempt are taken back (a retry makes no „(2)”); a world on an unknown version
/// is offered no new pack, and a restore into a game on an older Minecraft is refused by the
/// service too.
#[test]
fn keeping_is_all_or_nothing_and_a_kept_world_goes_only_where_it_fits() {
    use pgl_core::instance::{self, DEFAULT_INSTANCE, InstanceConfig};
    let dir = tempfile::tempdir().unwrap();
    let layout = pgl_core::Layout::new(dir.path());
    let dirs = instances::GameDirs::core(layout.clone());
    let lang = Arc::new(LangCell::default());
    let svc = Services {
        instances: Arc::new(instances::GameInstances::new(dirs.clone(), lang.clone())),
        worlds: Arc::new(worlds::SavesFolder::of(dirs.clone(), lang.clone(), false)),
        servers: Arc::new(servers::DatServers::of(dirs.clone(), lang.clone())),
        ..Services::fake()
    };
    instance::create(&layout, &InstanceConfig::new(DEFAULT_INSTANCE, "1.21.4")).unwrap();
    instance::create(&layout, &InstanceConfig::new("stara", "26.3")).unwrap();
    let saves = dirs.game("stara").unwrap().join("saves");
    let level = worlds::Level {
        name: "Dom".into(),
        mode: GameMode::Survival,
        version: "26.3".into(),
        last_played: 0,
        storage: Some(19133),
    };
    worlds::write_level(&saves.join("Dom"), &level, false).unwrap();
    std::fs::create_dir_all(saves.join("Bez/region")).unwrap();
    std::fs::write(saves.join("Bez/region/r.0.0.mca"), b"chunks").unwrap();
    assert_eq!(
        svc.servers.add("stara", "Kolega", "kolega.pl"),
        Outcome::Done
    );
    let remove = || {
        svc.serve(Request::Act(Act::RemoveInstance {
            id: "stara".into(),
            keep_worlds: true,
            keep_servers: true,
        }))
        .pop()
    };
    let kept_dir = dir.path().join(worlds::KEPT_DIR);
    let kept_names = || -> Vec<String> {
        let mut v: Vec<String> = (std::fs::read_dir(&kept_dir).into_iter().flatten().flatten())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    };
    let failed_nothing_removed = |out: Option<Event>| {
        let Some(Event::Answer(_, Outcome::Failed(why))) = out else {
            panic!("{out:?}")
        };
        assert!(why.contains("Nic nie zostało usunięte"), "{why}");
        assert!(layout.instance("stara").unwrap().is_dir());
        assert!(saves.join("Dom/level.dat").is_file());
    };

    // A kept servers file that does not read: never overwritten, and the worlds of this
    // attempt are taken back.
    let servers_file = dir.path().join(servers::KEPT_FILE);
    std::fs::write(&servers_file, "not json").unwrap();
    failed_nothing_removed(remove());
    assert_eq!(std::fs::read_to_string(&servers_file).unwrap(), "not json");
    assert_eq!(kept_names(), Vec::<String>::new());
    std::fs::remove_file(&servers_file).unwrap();

    // A link inside a world cannot be kept: nothing is.
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, b"x").unwrap();
    std::os::unix::fs::symlink(&outside, saves.join("Dom/link.txt")).unwrap();
    failed_nothing_removed(remove());
    assert_eq!(kept_names(), Vec::<String>::new());
    std::fs::remove_file(saves.join("Dom/link.txt")).unwrap();

    // Every folder kept, once.
    assert!(matches!(remove(), Some(Event::Answer(_, Outcome::Done))));
    assert_eq!(kept_names(), ["Bez", "Dom"]);
    assert!(kept_dir.join("Bez/region/r.0.0.mca").is_file());
    let kept = svc.worlds.kept();
    assert_eq!(kept.len(), 2, "{kept:?}");

    // The world with no version: no new pack offered for it.
    let mut lib = LibraryState::new(DEFAULT_INSTANCE);
    lib.open(Page::Worlds);
    settle(&mut lib, &svc, Some(Page::Worlds));
    assert_eq!(lib.kept_worlds.len(), 2);
    let at = (lib.kept_worlds.iter())
        .position(|w| w.id == "Bez")
        .unwrap();
    let chosen = lib.activate(Page::Worlds, ids::kept_world(at));
    assert!(
        matches!(chosen, Effect::Toast(..) | Effect::ToastFill(..)),
        "{chosen:?}"
    );
    let Some(Event::Answer(_, Outcome::Failed(_))) = svc
        .serve(Request::Act(Act::NewPackWithWorld { kept: "Bez".into() }))
        .pop()
    else {
        panic!("a new pack on no version")
    };
    // A 26.3 world into the 1.21.4 game: refused at the service as well.
    let out = svc
        .serve(Request::Act(Act::RestoreKeptWorld {
            kept: "Dom".into(),
            instance: DEFAULT_INSTANCE.into(),
        }))
        .pop();
    assert!(
        matches!(out, Some(Event::Answer(_, Outcome::Failed(_)))),
        "{out:?}"
    );
    assert!(
        !dirs
            .game(DEFAULT_INSTANCE)
            .unwrap()
            .join("saves/Dom")
            .exists()
    );
}

/// Review 8: numbered versions fit the same or a newer game; a snapshot, Alpha or Beta id only
/// exactly that id; a world with no version none.
#[test]
fn a_world_fits_a_newer_numbered_game_and_any_other_id_only_exactly() {
    assert!(world_fits("26.3", "1.21.4") && world_fits("1.21.4", "1.21.4"));
    assert!(!world_fits("1.21.4", "26.3"));
    for id in ["24w14a", "b1.7.3", "a1.2.6"] {
        assert!(world_fits(id, id), "{id}");
        assert!(!world_fits("26.3", id), "{id}");
        assert!(!world_fits(id, "1.21.4"), "{id}");
    }
    assert!(!world_fits("26.3", "") && !world_fits("", ""));
}

/// Sterowanie padem (note 10): the pad's row on Mody opens it; its four views are tabs that A, LB/RB and
/// Left/Right step (stopping at the ends); every visit starts in game; it knows whether the game has Simple
/// Voice Chat.
#[test]
fn pad_controls_open_from_the_pad_row_and_step_their_views() {
    let (mut lib, _) = opened(Page::Mods);
    assert_eq!(
        lib.activate(Page::Mods, ids::PAD_CONTROLS),
        Effect::Open(Page::PadControls)
    );
    let (mut lib2, _) = opened(Page::PadControls);
    assert_eq!(
        lib2.rows(Page::PadControls, BACK),
        vec![(0..4).map(ids::tab).collect(), vec![BACK]]
    );
    assert!(lib2.instance_of(&lib2.instance).is_some());
    assert!(LibraryState::has_tabs(Page::PadControls));
    assert_eq!(lib2.tab(Page::PadControls, false), Some(ids::tab(0)));
    for want in [1, 2, 3, 3] {
        assert_eq!(lib2.tab(Page::PadControls, true), Some(ids::tab(want)));
    }
    assert!(lib2.steps(Page::PadControls, ids::tab(3)));
    assert!(!lib2.steps(Page::PadControls, BACK));
    lib2.adjust(Page::PadControls, ids::tab(3), false);
    assert_eq!(lib2.tab_index(Page::PadControls), 2);
    assert_eq!(
        lib2.activate(Page::PadControls, ids::tab(0)),
        Effect::Nothing
    );
    assert_eq!(lib2.pad_view, 0);
    lib2.activate(Page::PadControls, ids::tab(3));
    lib2.open(Page::PadControls);
    assert_eq!(lib2.pad_view, 0, "a new visit starts in game");
    lib.open(Page::PadControls);
    assert!(lib.take_requests().contains(&Request::Instances));
}

/// „Moja gra” goes like any other game: its card's Usuń asks with both keeps on, the chosen game
/// falls back to one that exists (the favourite, else the first listed), and with every game gone
/// the list is known to be empty (Home's tile then leads to Biblioteka).
#[test]
fn the_default_game_can_be_removed_and_the_choice_falls_back_to_a_game_that_exists() {
    let (mut lib, svc) = opened(Page::Instances);
    // Its tile's Edytuj in the Library.
    let menu = lib.edit_menu("main").unwrap();
    assert!(menu.items.contains(&CardItem::Remove));
    let Effect::Ask(confirm) = lib.card_chosen(&menu, CardItem::Remove) else {
        panic!("no question");
    };
    assert!(matches!(
        &confirm,
        Confirm::RemoveInstance { id, ready: false, keep_worlds: true, keep_servers: true, .. }
            if id == "main"
    ));
    lib.favourite = Some("przygoda".into());
    lib.confirmed(&confirm);
    let effects = settle(&mut lib, &svc, Some(Page::Instances));
    assert!(effects.contains(&Effect::InstancesChanged(Str::LibInstanceRemoved)));
    assert!(lib.instance_of("main").is_none());
    assert_eq!(lib.instance, "przygoda", "the favourite, which exists");
    assert!(!lib.no_games());
    // The favourite gone too: the first one listed.
    lib.favourite = None;
    assert_eq!(lib.fallback_instance("przygoda"), lib.instance_list()[0].id);
    assert_ne!(lib.fallback_instance("przygoda"), "main");
    // Every game removed: nothing listed, nothing made up.
    for id in (lib.instance_list().iter())
        .map(|i| i.id.clone())
        .collect::<Vec<_>>()
    {
        lib.confirmed(&Confirm::RemoveInstance {
            ready: false,
            keep_worlds: false,
            keep_servers: false,
            id,
            name: Text::new("", ""),
        });
        settle(&mut lib, &svc, Some(Page::Instances));
    }
    assert!(lib.no_games());
    assert!(lib.slides().is_empty());
}

/// No game at all (`main` removed, nothing else): the real services never make `main`'s folder
/// again – adding a server, the start-up seed and the per-game reads touch nothing – and the
/// game pages offer only the way back with their „no game” line.
#[test]
fn with_no_game_the_real_services_make_no_folder_and_the_pages_say_so() {
    let dir = tempfile::tempdir().unwrap();
    let layout = pgl_core::Layout::new(dir.path());
    pgl_core::instance::create(&layout, &pgl_core::InstanceConfig::new("main", "26.3")).unwrap();
    pgl_core::instance::remove(&layout, "main").unwrap();
    let svc = Services::real(
        instances::GameDirs::core(layout.clone()),
        Arc::new(|| None),
        false,
        None,
    );
    let main = || "main".to_string();
    let mut events = Vec::new();
    for r in [
        Request::Servers { instance: main() },
        Request::Worlds { instance: main() },
        Request::Mods {
            instance: main(),
            kind: ContentKind::Mod,
        },
        Request::Updates { instance: main() },
        Request::Snapshot { instance: main() },
        Request::Act(Act::SeedServer { instance: main() }),
        Request::Act(Act::AddServer {
            instance: main(),
            name: "Dom".into(),
            address: "192.168.1.20".into(),
        }),
    ] {
        events.extend(svc.serve(r));
    }
    assert!(!dir.path().join("instances/main").exists(), "{events:?}");
    assert!(
        events.iter().all(|e| match e {
            Event::Servers { result: r, .. } => r.as_ref().is_ok_and(Vec::is_empty),
            Event::Worlds { result: r, .. } => r.as_ref().is_ok_and(Vec::is_empty),
            Event::Mods { result, .. } => result.as_ref().is_ok_and(Vec::is_empty),
            Event::Updates(r) => r.as_ref().is_ok_and(Vec::is_empty),
            Event::Answer(_, o) => !matches!(o, Outcome::Failed(_)),
            _ => true,
        }),
        "{events:?}"
    );
    let mut lib = LibraryState::new("main");
    lib.on_event(Event::Instances(Ok(Vec::new())), None, BACK);
    for page in [Page::Servers, Page::Worlds, Page::Mods, Page::Versions] {
        assert!(lib.no_game_for(page));
        assert_eq!(lib.rows(page, BACK), vec![vec![BACK]], "{page:?}");
    }
    assert!(!lib.no_game_for(Page::Hub));
}

/// Moje gry → „Dodaj grę”: Modrinth first, the file chooser's two ways on a desktop only, then the instances found
/// in other launchers; one of another loader asks with only „Anuluj” and the reason.
#[test]
fn add_a_game_offers_modrinth_files_and_found_instances() {
    let (mut lib, svc) = opened(Page::Instances);
    assert_eq!(lib.rows(Page::Instances, BACK)[1], vec![ids::ADD_GAME]);
    assert_eq!(
        lib.activate(Page::Instances, ids::ADD_GAME),
        Effect::Open(Page::AddGame)
    );
    lib.open(Page::AddGame);
    settle(&mut lib, &svc, Some(Page::AddGame));
    assert_eq!(
        lib.rows(Page::AddGame, BACK),
        vec![
            vec![ids::ADD_MODRINTH],
            vec![ids::ADD_CURSEFORGE],
            vec![ids::ADD_ATLAUNCHER],
            vec![ids::ADD_FILE, ids::ADD_FOLDER],
            vec![ids::found(0)],
            vec![ids::found(1)],
            // Better than Adventure's MultiMC zip and its updater (sample_found).
            vec![ids::found(2)],
            vec![ids::found(3)],
            vec![BACK]
        ]
    );
    lib.gaming = true;
    assert_eq!(
        lib.rows(Page::AddGame, BACK),
        vec![
            vec![ids::ADD_MODRINTH],
            vec![ids::ADD_CURSEFORGE],
            vec![ids::ADD_ATLAUNCHER],
            vec![ids::found(0)],
            vec![ids::found(1)],
            vec![ids::found(2)],
            vec![ids::found(3)],
            vec![BACK]
        ]
    );
    assert_eq!(
        lib.activate(Page::AddGame, ids::ADD_MODRINTH),
        Effect::Open(Page::Modpacks)
    );
    // The file chooser is the shell's; its answer is checked before the question.
    lib.gaming = false;
    assert_eq!(
        lib.activate(Page::AddGame, ids::ADD_FOLDER),
        Effect::Nothing
    );
    assert_eq!(lib.pick.take(), Some(true));
    lib.on_event(Event::Picked(None), Some(Page::AddGame), BACK);
    assert!(lib.take_requests().is_empty(), "closed without a choice");
    lib.on_event(
        Event::Picked(Some("/tmp/x.mrpack".into())),
        Some(Page::AddGame),
        BACK,
    );
    let effects = settle(&mut lib, &svc, Some(Page::AddGame));
    let Some(Effect::Ask(Confirm::Import(info))) = effects.last().cloned() else {
        panic!("{effects:?}");
    };
    assert_eq!(info.name, "x");
    lib.confirmed(&Confirm::Import(info.clone()));
    let sent = lib.take_requests();
    let act = Act::Import {
        path: "/tmp/x.mrpack".into(),
    };
    assert_eq!(sent, vec![Request::Act(act.clone())]);
    assert!(act.writes_game_files() && Services::slow(&sent[0]));
    assert!(
        !lib.accepts(Page::AddGame, ids::found(0)),
        "one install at a time"
    );
    let events = svc.serve(sent[0].clone());
    assert!(matches!(
        &events[..],
        [Event::Progress(_), Event::Made(_), Event::Answer(..)]
    ));
    let mut effects = Vec::new();
    for e in events {
        effects.push(lib.on_event(e, Some(Page::AddGame), BACK));
    }
    assert_eq!(
        effects.last(),
        Some(&Effect::InstancesChanged(Str::LibImported))
    );
    assert_eq!(lib.instance, "import-1");
    assert!(lib.mods_busy.is_none());
    // Quilt: only „Zamknij”, nothing sent.
    lib.take_requests();
    let Effect::Ask(forge) = lib.activate(Page::AddGame, ids::found(1)) else {
        panic!("no question");
    };
    assert!(LibraryState::only_cancel(&forge));
    lib.confirmed(&forge);
    assert!(lib.take_requests().is_empty());
}

/// Paczki z Modrinth pages like Mody's search: reaching the last hit asks once for the next 20 of the same search,
/// added below; a page of an older search is dropped.
#[test]
fn modpack_search_pages_past_twenty_hits() {
    let (mut lib, _svc) = opened(Page::Modpacks);
    let hit = |i: usize| addgame::PackHit {
        id: format!("p{i}"),
        title: format!("Pack {i}"),
        author: String::new(),
        description: String::new(),
        downloads: Some(0),
        icon: None,
        installable: true,
        others: Vec::new(),
        newest: None,
    };
    let (mc, all) = (lib.pack_mc.clone(), lib.pack_all);
    let event = |query: &str, offset: u32, n: usize| Event::PackHits {
        source: addgame::PackSource::Modrinth,
        query: query.into(),
        minecraft: mc.clone(),
        all,
        offset,
        result: Ok(addgame::PackHits {
            hits: (offset as usize..offset as usize + n).map(hit).collect(),
            total: 30,
        }),
    };
    let q = lib.pack_query.clone();
    lib.on_event(event(&q, 0, 20), Some(Page::Modpacks), BACK);
    lib.take_requests();
    lib.reached(Page::Modpacks, ids::pack_hit(18));
    assert!(lib.take_requests().is_empty());
    lib.reached(Page::Modpacks, ids::pack_hit(19));
    lib.reached(Page::Modpacks, ids::pack_hit(19));
    let next = lib.take_requests();
    assert!(
        matches!(&next[..], [Request::PackSearch { offset: 20, .. }]),
        "{next:?}"
    );
    lib.on_event(event("other", 20, 10), Some(Page::Modpacks), BACK);
    assert_eq!(lib.pack_hits.ready().unwrap().len(), 20);
    // A page of the same words under another filter is dropped too.
    let mut other_filter = event(&q, 20, 10);
    if let Event::PackHits { all, .. } = &mut other_filter {
        *all = !*all;
    }
    lib.on_event(other_filter, Some(Page::Modpacks), BACK);
    assert_eq!(lib.pack_hits.ready().unwrap().len(), 20);
    lib.on_event(event(&q, 20, 10), Some(Page::Modpacks), BACK);
    assert_eq!(lib.pack_hits.ready().unwrap().len(), 30);
    assert!(!lib.pack_more);
    // Everything listed: the last hit asks for nothing more.
    lib.take_requests();
    lib.reached(Page::Modpacks, ids::pack_hit(29));
    assert!(lib.take_requests().is_empty());
}

/// Paczki z Modrinth: Fabric only by default (Minecraft of the pad first), every loader on request with the
/// others marked; a hit opens its page, a version installs as a new game that becomes the chosen one.
#[test]
fn a_modrinth_pack_installs_as_a_new_game() {
    let (mut lib, svc) = opened(Page::Modpacks);
    assert_eq!(lib.pack_mc.as_deref(), Some(packs::PACKS_MINECRAFT));
    let hits = lib.pack_hits.ready().unwrap().clone();
    assert!(hits.iter().all(|h| h.installable), "{hits:?}");
    assert_eq!(lib.rows(Page::Modpacks, BACK)[3], vec![ids::pack_hit(0)]);
    assert!(lib.steps(Page::Modpacks, ids::PACK_LOADER));
    lib.adjust(Page::Modpacks, ids::PACK_LOADER, true);
    settle(&mut lib, &svc, Some(Page::Modpacks));
    let all = lib.pack_hits.ready().unwrap().clone();
    assert_eq!(all.len(), 3);
    let neo = all.iter().position(|h| !h.installable).unwrap();
    assert_eq!(
        lib.activate(Page::Modpacks, ids::pack_hit(neo)),
        Effect::Toast(ToastKind::Info, Str::LibPackNotFabric)
    );
    // The Minecraft filter steps through „any”, then the releases.
    let choices = lib.pack_mc_choices();
    assert_eq!(choices[0], None);
    assert!(choices.contains(&Some(pgl_core::pad::MINECRAFT.to_string())));
    lib.adjust(Page::Modpacks, ids::PACK_MC, false);
    assert_eq!(lib.pack_mc, None);
    let sent = lib.take_requests();
    assert!(
        matches!(
            &sent[..],
            [Request::PackSearch {
                minecraft: None,
                all: true,
                ..
            }]
        ),
        "{sent:?}"
    );
    // A search by name.
    lib.field_mut(Page::Modpacks, ids::PACK_SEARCH)
        .unwrap()
        .set_text("fps");
    lib.submit(Page::Modpacks, ids::PACK_SEARCH);
    settle(&mut lib, &svc, Some(Page::Modpacks));
    let hits = lib.pack_hits.ready().unwrap().clone();
    assert_eq!(hits.len(), 1);
    assert_eq!(
        lib.activate(Page::Modpacks, ids::pack_hit(0)),
        Effect::Open(Page::ModpackPage)
    );
    lib.open(Page::ModpackPage);
    assert!(lib.loading(Page::ModpackPage));
    settle(&mut lib, &svc, Some(Page::ModpackPage));
    let page = lib.pack_page.ready().unwrap().clone();
    assert_eq!(page.title, "FPS Modpack");
    assert_eq!(
        lib.rows(Page::ModpackPage, BACK).len(),
        page.versions.len() + 1
    );
    let neo = page.versions.iter().position(|v| !v.installable).unwrap();
    assert_eq!(
        lib.activate(Page::ModpackPage, ids::pack_version(neo)),
        Effect::Toast(ToastKind::Info, Str::LibPackNotFabric)
    );
    // A version opens its lists first; „Zainstaluj” there asks.
    assert!(matches!(
        lib.activate(Page::ModpackPage, ids::pack_version(0)),
        Effect::Open(Page::Mods)
    ));
    lib.open(Page::Mods);
    settle(&mut lib, &svc, Some(Page::Mods));
    let Effect::Ask(c @ Confirm::InstallModpack { .. }) =
        lib.activate(Page::Mods, ids::PREVIEW_INSTALL)
    else {
        panic!("no question");
    };
    lib.open(Page::ModpackPage);
    settle(&mut lib, &svc, Some(Page::ModpackPage));
    lib.confirmed(&c);
    let sent = lib.take_requests();
    let act = Act::NewModpack {
        project: "nJ2Rn3SV".into(),
        version: "XhA2gbcw".into(),
    };
    assert_eq!(sent, vec![Request::Act(act.clone())]);
    assert!(act.writes_game_files() && Services::slow(&sent[0]));
    assert!(lib.mods_busy.is_some());
    let mut effects = Vec::new();
    for e in svc.serve(sent[0].clone()) {
        effects.push(lib.on_event(e, Some(Page::ModpackPage), BACK));
    }
    assert_eq!(
        effects.last(),
        Some(&Effect::InstancesChanged(Str::LibModpackInstalled))
    );
    assert_eq!(lib.instance, "modrinth-1");
    assert!(lib.mods_busy.is_none());
}

/// A game's Edytuj (the Library's tile; was the slider card's menu): „Eksportuj (.mrpack)” on every game (asks whether the worlds go in; the toast says where
/// it was saved), „Aktualizuj paczkę” only where its Modrinth pack has a newer version.
#[test]
fn a_card_exports_and_offers_its_packs_update() {
    let (mut lib, svc) = opened(Page::Hub);
    let id = lib.instance_list()[0].id.clone();
    let menu = lib.edit_menu(&id).unwrap();
    assert!(menu.items.contains(&CardItem::Export));
    assert!(!menu.items.contains(&CardItem::UpdatePack));
    let Effect::Ask(c @ Confirm::Export { worlds: false, .. }) =
        lib.card_chosen(&menu, CardItem::Export)
    else {
        panic!("no question");
    };
    lib.confirmed(&c);
    let sent = lib.take_requests();
    assert_eq!(
        sent,
        vec![Request::Act(Act::Export {
            instance: id.clone(),
            worlds: false
        })]
    );
    let effects: Vec<Effect> = (svc.serve(sent[0].clone()).into_iter())
        .map(|e| lib.on_event(e, Some(Page::Hub), BACK))
        .collect();
    assert!(
        matches!(effects.last(), Some(Effect::ToastFill(_, Str::LibExported, p)) if p[0].ends_with(".mrpack")),
        "{effects:?}"
    );
    // A newer version of the game's pack.
    let version = addgame::FakeGames::sample_page().versions[0].clone();
    lib.on_event(
        Event::PackUpdates(vec![addgame::PackUpdate {
            instance: id.clone(),
            version: version.clone(),
            minecraft: None,
            stay: None,
        }]),
        Some(Page::Hub),
        BACK,
    );
    let menu = lib.edit_menu(&id).unwrap();
    if lib.instance_of(&id).is_some_and(|i| i.pack.is_none()) {
        assert!(menu.items.contains(&CardItem::UpdatePack));
        // The fullest Edytuj there is (an own game with an update): every entry has its place on the menu.
        assert_eq!(
            menu.items.len(),
            crate::state::ids::MODAL_ITEM.len(),
            "{menu:?}"
        );
        let Effect::Ask(c) = lib.card_chosen(&menu, CardItem::UpdatePack) else {
            panic!("no question");
        };
        lib.confirmed(&c);
        assert_eq!(
            lib.take_requests(),
            vec![Request::Act(Act::UpdateModpack {
                instance: id.clone(),
                version: version.id.clone(),
                moves: false,
            })]
        );
        let effects: Vec<Effect> = (svc
            .serve(Request::Act(Act::UpdateModpack {
                instance: id.clone(),
                version: version.id,
                moves: false,
            }))
            .into_iter())
        .map(|e| lib.on_event(e, Some(Page::Hub), BACK))
        .collect();
        assert_eq!(
            effects.last(),
            Some(&Effect::Toast(ToastKind::Info, Str::LibModpackUpdated))
        );
        assert!(lib.pack_updates.is_empty());
    }
}

/// A pack's newer version for a newer Minecraft: the game's card is marked, the question says the move, „Tak” runs
/// the moving update, the third answer the update on the game's own Minecraft; the marks are asked for again each
/// time Biblioteka opens, one question at a time, and an answer replaces them.
#[test]
fn a_packs_update_to_a_newer_minecraft_is_marked_asked_and_run() {
    let (mut lib, _svc) = opened(Page::Hub);
    let id = lib.instance.clone();
    let from = lib.instance_of(&id).unwrap().minecraft.clone();
    // Biblioteka opened: the marks were asked for; opened again while the answer is on its way: not twice.
    let asked = |lib: &mut LibraryState| {
        (lib.take_requests().iter())
            .filter(|r| **r == Request::PackUpdates)
            .count()
    };
    lib.open(Page::Hub);
    assert_eq!(asked(&mut lib), 1);
    lib.open(Page::Hub);
    assert_eq!(asked(&mut lib), 0);
    assert_eq!(lib.pack_update_of(&id), None);
    let version = |number: &str, mc: &str| addgame::PackVersion {
        id: format!("v{number}"),
        number: number.into(),
        minecraft: vec![mc.into()],
        installable: true,
        loaders: vec!["fabric".into()],
        date: "2026-12-01".into(),
        beta: false,
    };
    let update = addgame::PackUpdate {
        instance: id.clone(),
        version: version("2.0", "99.1"),
        minecraft: Some("99.1".into()),
        stay: Some(version("1.9", &from)),
    };
    lib.on_event(
        Event::PackUpdates(vec![update.clone()]),
        Some(Page::Hub),
        BACK,
    );
    assert_eq!(lib.pack_update_of(&id), Some(&update));
    assert_eq!(lib.pack_update_of("another"), None);
    // Answered: the next opening asks again.
    lib.open(Page::Hub);
    assert_eq!(asked(&mut lib), 1);
    lib.on_event(
        Event::PackUpdates(vec![update.clone()]),
        Some(Page::Hub),
        BACK,
    );
    let menu = lib.edit_menu(&id).unwrap();
    // Its own line on the menu.
    let at = menu
        .items
        .iter()
        .position(|i| *i == CardItem::UpdatePack)
        .unwrap();
    assert!(menu.lines().0.contains(&vec![at]), "{:?}", menu.lines());
    let Effect::Ask(c) = lib.card_chosen(&menu, CardItem::UpdatePack) else {
        panic!("no question");
    };
    let Confirm::UpdateModpack { moves, stay, .. } = &c else {
        panic!("{c:?}");
    };
    assert_eq!(moves.as_deref(), Some(&(from.clone(), "99.1".to_string())));
    assert_eq!(stay.as_ref().map(|v| v.number.as_str()), Some("1.9"));
    assert!(LibraryState::has_alt(&c));
    lib.take_requests();
    lib.confirmed(&c);
    assert_eq!(
        lib.take_requests(),
        vec![Request::Act(Act::UpdateModpack {
            instance: id.clone(),
            version: "v2.0".into(),
            moves: true,
        })]
    );
    // The moved game is read again and said in the update's own words.
    let act = Act::UpdateModpack {
        instance: id.clone(),
        version: "v2.0".into(),
        moves: true,
    };
    let effect = lib.on_event(
        Event::Answer(act, Outcome::Note("moved".into())),
        Some(Page::Hub),
        BACK,
    );
    assert_eq!(effect, Effect::InstancesSaid("moved".into()));
    assert!(lib.take_requests().contains(&Request::Instances));
    assert_eq!(lib.pack_update_of(&id), None);
    // „Przywróć stan sprzed aktualizacji” with the game's versions: the older pack is back, so its update is asked
    // for again at once (the card's mark returns without Biblioteka being opened again).
    let effect = lib.on_event(
        Event::Answer(
            Act::RestoreSnapshot {
                instance: id.clone(),
            },
            Outcome::Note("back".into()),
        ),
        Some(Page::Mods),
        BACK,
    );
    assert_eq!(effect, Effect::InstancesSaid("back".into()));
    assert_eq!(asked(&mut lib), 1);
    // The third answer: the update that keeps the game's Minecraft.
    lib.on_event(Event::PackUpdates(vec![update]), Some(Page::Hub), BACK);
    lib.take_requests();
    lib.confirmed_alt(&c);
    assert_eq!(
        lib.take_requests(),
        vec![Request::Act(Act::UpdateModpack {
            instance: id.clone(),
            version: "v1.9".into(),
            moves: false,
        })]
    );
    // An update without a move has two answers only.
    let plain = Confirm::UpdateModpack {
        instance: id,
        name: Text::new("Gra", "Game"),
        version: version("1.9", &from),
        moves: None,
        stay: None,
    };
    assert!(!LibraryState::has_alt(&plain));
}

/// alpha8: a pre-1.3 game's worlds offer „Otwórz na LAN” (Play with our server for that world, open to the LAN), its
/// Serwery list the LAN games of its version; a 26.3 game has neither (it opens itself to the LAN).
#[test]
fn a_pre_1_3_games_worlds_open_to_the_lan_and_its_servers_list_lan_games_of_its_version() {
    // Needs the unreleased modules' jars: runs in the `all-jars` build (the private workspace's tests).
    if !pgl_core::pad::ALL_JARS {
        return;
    }
    // A module not released in 1.0: its code stays and is tested with every module on (pgl_core::modules).
    pgl_core::modules::scoped(true, || {
        let (mut lib, svc) = opened(Page::Worlds);
        assert!(!lib.lan_hostable());
        assert!(!lib.rows(Page::Worlds, BACK)[1].contains(&ids::world_lan(0)));
        let game = |mc: &str, ip: &str| pgl_core::lan::Game {
            minecraft: mc.into(),
            address: format!("{ip}:25601"),
            host: "Gospodarz".into(),
        };
        lib.lan_games = vec![
            game("b1.7.3", "192.168.1.5"),
            game("26.3", "192.168.1.6"),
            game("a1.2.6", "192.168.1.7"),
            game("b1.7.3", "192.168.1.8"),
        ];
        // A 26.3 game lists none of them.
        assert!(lib.lan_games_here().is_empty());
        if let Load::Ready(list) = &mut lib.instances {
            list.iter_mut().find(|i| i.id == "main").unwrap().minecraft = "b1.7.3".into();
        }
        assert!(lib.lan_hostable());
        assert_eq!(
            lib.rows(Page::Worlds, BACK)[0],
            vec![
                ids::world(0),
                ids::world_edit(0),
                ids::world_lan(0),
                ids::world_backup(0),
                ids::world_send(0),
                ids::world_delete(0)
            ]
        );
        let world = lib.worlds.ready().unwrap()[0].id.clone();
        assert_eq!(
            lib.activate(Page::Worlds, ids::world_lan(0)),
            Effect::PlayLan {
                instance: "main".into(),
                world
            }
        );
        // Serwery: the two b1.7.3 games, in the order heard; no „Dodaj serwer” (b1.7.3 keeps no server list); A joins the one picked.
        lib.open(Page::Servers);
        settle(&mut lib, &svc, Some(Page::Servers));
        // (The sample services read the list again with main on 26.3.)
        if let Load::Ready(list) = &mut lib.instances {
            list.iter_mut().find(|i| i.id == "main").unwrap().minecraft = "b1.7.3".into();
        }
        let rows = lib.rows(Page::Servers, BACK);
        assert!(!rows.concat().contains(&ids::SERVER_ADD), "{rows:?}");
        assert!(!lib.has_server_list_in("main"));
        assert!(rows.contains(&vec![ids::lan_game(0)]) && rows.contains(&vec![ids::lan_game(1)]));
        assert!(!rows.contains(&vec![ids::lan_game(2)]));
        assert_eq!(
            lib.activate(Page::Servers, ids::lan_game(1)),
            Effect::JoinLan {
                instance: "main".into(),
                address: "192.168.1.8:25601".into()
            }
        );
        assert_eq!(
            lib.accept_label(Page::Servers, ids::lan_game(0)),
            Some(Str::LibLanJoin)
        );
    });
}

/// „Gra w sieci LAN” sits beside the pad's and the split's switches, on by default and
/// independent of the pad (it works with the pad off); off, the launcher's own LAN rows go (Otwórz na LAN is not
/// offered, no LAN games are listed). Each change is sent to every game at once.
#[test]
fn the_hubs_lan_switch_works_without_the_pad_and_hides_the_launchers_lan() {
    let (mut lib, _svc) = opened(Page::Hub);
    assert!(lib.lan_support, "on by default");
    assert_eq!(
        lib.accept_label(Page::Hub, ids::LAN_SUPPORT),
        Some(Str::LibTurnOff)
    );
    lib.take_requests();
    // The pad off: the LAN switch still switches (split would refuse).
    assert_eq!(lib.activate(Page::Hub, ids::PAD_SUPPORT), Effect::Switched);
    lib.take_requests();
    assert!(lib.lan_support);
    assert_eq!(lib.activate(Page::Hub, ids::LAN_SUPPORT), Effect::Switched);
    assert_eq!(
        lib.take_requests(),
        [Request::Act(Act::SetLanSupport { on: false })]
    );
    assert!(!lib.lan_support);
    assert_eq!(
        lib.accept_label(Page::Hub, ids::LAN_SUPPORT),
        Some(Str::LibTurnOn)
    );
    lib.lan_games = vec![pgl_core::lan::Game {
        host: "Ania".into(),
        address: "192.168.1.5:25565".into(),
        minecraft: "a1.2.6".into(),
    }];
    assert!(lib.lan_games_here().is_empty() && !lib.lan_hostable());
    assert_eq!(lib.activate(Page::Hub, ids::LAN_SUPPORT), Effect::Switched);
    assert_eq!(
        lib.take_requests(),
        [Request::Act(Act::SetLanSupport { on: true })]
    );
    assert!(lib.lan_support);
}

/// A game made from a Modrinth modpack wears the pack's own icon: Dodaj grę → Modrinth with a
/// project that has an icon gives the new game that picture, one without keeps the default icon; a ready pack with a
/// Modrinth project (`packs.toml` `modrinth`) gets its icon the same way, one without (all of today's) keeps none.
#[test]
fn a_game_from_a_modrinth_modpack_wears_the_packs_own_icon() {
    let svc = Services::fake();
    let icon_of = |id: &str| {
        (svc.instances.instances().unwrap().into_iter())
            .find(|i| i.id == id)
            .map(|i| i.icon)
    };
    // FakeGames names its games modrinth-1, modrinth-2…: they are made in the store first, as the real install does.
    for (n, project) in [(1, addgame::FakeGames::WITH_ICON), (2, "1KVo5zza")] {
        let id = svc
            .instances
            .create_own(&format!("modrinth-{n}"), "26.3", Loader::Vanilla, None)
            .unwrap();
        assert_eq!(id, format!("modrinth-{n}"));
        let events = svc.serve(Request::Act(Act::NewModpack {
            project: project.into(),
            version: "v".into(),
        }));
        assert!(events.contains(&Event::Made(id.clone())), "{events:?}");
    }
    assert!(matches!(icon_of("modrinth-1"), Some(PackIcon::Custom(_))));
    assert_eq!(icon_of("modrinth-2"), Some(PackIcon::Default));
    // Ready packs: today's have no Modrinth project; one that had would wear its icon.
    let packs = packs::ready().unwrap();
    assert!(packs.iter().all(|p| p.modrinth.is_none()));
    for (pack, icon) in [
        (
            Modpack {
                modrinth: Some(addgame::FakeGames::WITH_ICON.into()),
                ..packs[0].clone()
            },
            true,
        ),
        (packs[1].clone(), false),
    ] {
        let id = pack.id.clone();
        svc.serve(Request::Act(Act::NewPackInstance {
            pack: Box::new(pack),
        }));
        let worn = (svc.instances.instances().unwrap().into_iter())
            .find(|i| i.pack.as_deref() == Some(id.as_str()))
            .unwrap()
            .icon;
        assert_eq!(matches!(worn, PackIcon::Custom(_)), icon, "{id}: {worn:?}");
    }
}

/// A ready pack's view lists its items before the first install: of the kind shown, what is not
/// installed (matched by Modrinth project) comes after what is, marked pending, never „in use”; its beta says so.
#[test]
fn a_ready_packs_items_not_installed_yet_are_listed_as_pending() {
    let pack = packs::ready().unwrap()[0].clone();
    let all = with_pending(Vec::new(), &pack, ContentKind::Mod);
    let mods: Vec<&PackItem> = (pack.items.iter())
        .filter(|i| i.kind == ContentKind::Mod)
        .collect();
    assert_eq!(all.len(), mods.len());
    assert!(
        all.iter()
            .all(|m| m.pending && !m.enabled && m.in_use.is_none())
    );
    assert!(all.iter().all(|m| m.id.starts_with(PENDING_PREFIX)));
    assert_eq!(all[0].name, mods[0].name);
    assert_eq!(
        all.iter().filter(|m| m.beta).count(),
        mods.iter().filter(|i| i.beta).count()
    );
    assert_eq!(all[0].summary.get(Lang::Pl), "jeszcze nie zainstalowane");
    assert_eq!(all[0].summary.get(Lang::En), "not installed yet");
    // One installed: listed as it is, first; the rest pending after it.
    let sodium = InstalledMod {
        project: Some("AANobbMI".into()),
        ..fake::FakeMods::default()
            .installed("x", ContentKind::Mod)
            .unwrap()[1]
            .clone()
    };
    let merged = with_pending(vec![sodium.clone()], &pack, ContentKind::Mod);
    assert_eq!(merged[0], sodium);
    assert_eq!(merged.len(), mods.len());
    assert!(!merged[1..].iter().any(|m| m.name == "Sodium"));
    // Another kind: only its items.
    let shaders = with_pending(Vec::new(), &pack, ContentKind::Shader);
    assert_eq!(
        shaders.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        ["Complementary Unbound"]
    );
}

/// The real service's answer for a ready pack's game holds the missing items too; an own game's does not.
#[test]
fn a_ready_packs_game_lists_what_is_still_missing() {
    let svc = Services::fake();
    let pack = packs::ready().unwrap()[2].clone();
    svc.serve(Request::Act(Act::NewPackInstance {
        pack: Box::new(pack.clone()),
    }));
    let id = (svc.instances.instances().unwrap().into_iter())
        .find(|i| i.pack.as_deref() == Some(pack.id.as_str()))
        .unwrap()
        .id;
    let list = |instance: &str| match svc
        .serve(Request::Mods {
            instance: instance.into(),
            kind: ContentKind::Mod,
        })
        .pop()
    {
        Some(Event::Mods { result: Ok(l), .. }) => l,
        other => panic!("{other:?}"),
    };
    let ready = list(&id);
    let pending: Vec<&str> = (ready.iter())
        .filter(|m| m.pending)
        .map(|m| m.name.as_str())
        .collect();
    // The samples have Sodium, Lithium and Fabric API among others; Lekka's Mouse Tweaks is not among them.
    assert!(pending.contains(&"Mouse Tweaks"), "{pending:?}");
    assert!(!pending.contains(&"Sodium"), "{pending:?}");
    assert!(list("main").iter().all(|m| !m.pending));
}

/// Edytuj on a ready pack not installed: its Mody opens on the pack's own list, every item „jeszcze
/// nie zainstalowane”, with Zainstaluj (asking first) in place of „Zrób z tego swoją grę”, Zainstalowane alone and
/// nothing asked of the services (a late answer for the game chosen before does not replace it); the kind steps
/// through the pack's shaders and resource packs. Once installed and listed, Mody is that game's real one.
#[test]
fn a_ready_pack_not_installed_shows_its_list_from_edytuj_and_installs_from_there() {
    let (mut lib, svc) = opened(Page::Hub);
    let k = 1;
    let pack = lib.packs.ready().unwrap()[k].clone();
    assert!(
        lib.pack_instance(&pack.id).is_none(),
        "not installed in the samples"
    );
    let tile = (lib.tiles().iter())
        .position(|t| *t == Tile::Pack(k))
        .unwrap();
    assert!(
        lib.tile_rows()
            .iter()
            .flatten()
            .any(|f| *f == ids::tile_edit(tile))
    );
    assert_eq!(
        lib.activate(Page::Hub, ids::tile_edit(tile)),
        Effect::Open(Page::Mods)
    );
    lib.open(Page::Mods);
    assert!(
        lib.take_requests().is_empty(),
        "nothing asked for a pack not installed"
    );
    let shown = lib.mods.ready().unwrap().clone();
    let mods = (pack.items.iter())
        .filter(|i| i.kind == ContentKind::Mod)
        .count();
    assert_eq!(shown.len(), mods);
    assert!(shown.iter().all(|m| m.pending));
    // The title names the pack, not the game chosen before.
    assert_eq!(
        lib.chosen_name(Lang::Pl).as_deref(),
        Some(pack.title.get(Lang::Pl))
    );
    let rows = lib.rows(Page::Mods, BACK);
    assert_eq!(rows[0], vec![ids::tab(0)], "no Przeglądaj");
    assert_eq!(
        rows[1],
        vec![ids::KIND],
        "a pack before its install: its kinds stepped here"
    );
    assert_eq!(rows[2], vec![ids::PREVIEW_INSTALL]);
    assert_eq!(rows[3], vec![ids::installed(0)]);
    assert_eq!(rows.len(), 3 + mods + 1);
    assert!(!rows.iter().flatten().any(|f| *f == ids::PAD_INSTALLED));
    // Its rows are shown, never switched.
    assert!(!lib.accepts(Page::Mods, ids::installed(0)));
    assert_eq!(lib.activate(Page::Mods, ids::installed(0)), Effect::Nothing);
    assert!(lib.take_requests().is_empty());
    assert_eq!(lib.tab(Page::Mods, true), Some(ids::tab(0)));
    assert_eq!(lib.mods_tab, ModsTab::Installed);
    // A late list of the game chosen before is not this one.
    lib.on_event(
        Event::Mods {
            kind: ContentKind::Mod,
            result: Ok(Vec::new()),
        },
        Some(Page::Mods),
        BACK,
    );
    assert_eq!(lib.mods.ready().unwrap().len(), mods);
    // The kind: the pack's shader.
    lib.adjust(Page::Mods, ids::KIND, true);
    assert_eq!(lib.mods_kind, ContentKind::Shader);
    assert!(lib.take_requests().is_empty());
    assert_eq!(
        (lib.mods.ready().unwrap().iter())
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["Mellow"]
    );
    // Zainstaluj asks first, then installs; the game is chosen when listed and Mody is its own.
    assert_eq!(
        lib.accept_label(Page::Mods, ids::PREVIEW_INSTALL),
        Some(Str::VerbInstall)
    );
    let Effect::Ask(confirm) = lib.activate(Page::Mods, ids::PREVIEW_INSTALL) else {
        panic!("no question")
    };
    assert_eq!(confirm, Confirm::InstallPack(pack.clone()));
    lib.confirmed(&confirm);
    settle(&mut lib, &svc, Some(Page::Mods));
    let made = lib.pack_instance(&pack.id).expect("installed").id.clone();
    assert_eq!(lib.instance, made);
    assert_eq!(lib.preview, None);
    assert_eq!(
        lib.rows(Page::Mods, BACK)[0],
        vec![ids::tab(0), ids::tab(1)]
    );
    assert!(
        lib.rows(Page::Mods, BACK)
            .iter()
            .flatten()
            .any(|f| *f == ids::OWN_COPY)
    );
}

/// The preview ends with any other page or game: back on the Library, Mody is the chosen game's again.
#[test]
fn leaving_a_ready_packs_preview_shows_the_chosen_games_mody_again() {
    let (mut lib, svc) = opened(Page::Hub);
    let tile = (lib.tiles().iter())
        .position(|t| *t == Tile::Pack(1))
        .unwrap();
    lib.activate(Page::Hub, ids::tile_edit(tile));
    lib.open(Page::Mods);
    assert!(lib.preview.is_some());
    lib.open(Page::Hub);
    assert_eq!(lib.preview, None);
    settle(&mut lib, &svc, Some(Page::Hub));
    lib.open(Page::Mods);
    settle(&mut lib, &svc, Some(Page::Mods));
    assert!(
        lib.mods.ready().unwrap().iter().all(|m| !m.pending),
        "main's own mods"
    );
    assert_eq!(
        lib.rows(Page::Mods, BACK)[0],
        vec![ids::tab(0), ids::tab(1)]
    );
}

/// A Modrinth modpack's lists before its install: a version on its page opens Mody on the lists
/// read from its `.mrpack` (loading until they come, a late answer for another version ignored), every item „jeszcze
/// nie zainstalowane”, by kind with nothing asked again; „Zainstaluj” there asks the pack's usual question for that
/// version; leaving Mody ends the preview.
#[test]
fn a_modrinth_modpacks_lists_show_before_its_install() {
    let (mut lib, svc) = opened(Page::Modpacks);
    let hit = (lib.pack_hits.ready().unwrap().iter())
        .position(|h| h.installable)
        .unwrap();
    assert!(matches!(
        lib.activate(Page::Modpacks, ids::pack_hit(hit)),
        Effect::Open(Page::ModpackPage)
    ));
    lib.open(Page::ModpackPage);
    settle(&mut lib, &svc, Some(Page::ModpackPage));
    let page = lib.pack_page.ready().unwrap().clone();
    let v = page.versions.iter().position(|v| v.installable).unwrap();
    let version = page.versions[v].clone();
    assert!(matches!(
        lib.activate(Page::ModpackPage, ids::pack_version(v)),
        Effect::Open(Page::Mods)
    ));
    lib.open(Page::Mods);
    assert!(lib.previewing());
    assert!(matches!(lib.mods, Load::Loading));
    // While the list is read, Zainstaluj is not offered yet (the install takes the same file).
    assert!(!lib.accepts(Page::Mods, ids::PREVIEW_INSTALL));
    let asked = lib.take_requests();
    assert_eq!(
        asked,
        vec![Request::PackContents {
            project: page.id.clone(),
            version: version.id.clone(),
        }]
    );
    // An answer for another version is not this one's list.
    lib.on_event(
        Event::PackContents {
            project: page.id.clone(),
            version: "another".into(),
            result: Ok(Vec::new()),
        },
        Some(Page::Mods),
        BACK,
    );
    assert!(matches!(lib.mods, Load::Loading));
    for r in asked {
        for e in svc.serve(r) {
            lib.on_event(e, Some(Page::Mods), BACK);
        }
    }
    let names = |lib: &LibraryState| {
        (lib.mods.ready().unwrap().iter())
            .map(|m| (m.name.clone(), m.pending))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&lib),
        ["Sodium", "Iris Shaders", "Fabric API", "own-tweaks"].map(|n| (n.to_string(), true))
    );
    let rows = lib.rows(Page::Mods, BACK);
    assert_eq!(rows[0], vec![ids::tab(0)], "nothing to browse yet");
    assert!(rows.iter().flatten().any(|f| *f == ids::PREVIEW_INSTALL));
    assert!(!rows.iter().flatten().any(|f| *f == ids::OWN_COPY));
    // The kinds step through the same list, nothing asked again.
    lib.adjust(Page::Mods, ids::KIND, true);
    assert_eq!(lib.mods_kind, ContentKind::Shader);
    assert!(lib.take_requests().is_empty());
    assert_eq!(
        names(&lib),
        [("Complementary Shaders - Reimagined".to_string(), true)]
    );
    // „Zainstaluj”: the pack's question for this version.
    let Effect::Ask(confirm) = lib.activate(Page::Mods, ids::PREVIEW_INSTALL) else {
        panic!("no question")
    };
    assert!(
        matches!(&confirm, Confirm::InstallModpack { project, version: asked, .. }
            if *project == page.id && asked.id == version.id),
        "{confirm:?}"
    );
    // Leaving Mody ends it.
    lib.open(Page::ModpackPage);
    assert!(!lib.previewing());
}

/// A game of the player's own goes through the backend before its Play too: a copy made
/// from a ready pack follows that pack to a newer Minecraft version (`pgl_core::packmove`); with nothing to move the
/// Play goes on at once.
#[test]
fn a_game_of_the_players_own_asks_to_follow_its_pack_before_play() {
    let (mut lib, svc) = opened(Page::Hub);
    lib.on_event(Event::Instances(Ok(own_sample())), None, BACK);
    assert!(lib.sync_pack("main"));
    let requests = lib.take_requests();
    assert!(
        matches!(&requests[..], [Request::Act(Act::SyncPack { instance, pack, items })]
            if instance == "main" && pack.is_empty() && items.is_empty()),
        "{requests:?}"
    );
    let mut effects = Vec::new();
    for r in requests {
        for e in svc.serve(r) {
            effects.push(lib.on_event(e, None, BACK));
        }
    }
    assert_eq!(
        effects.last(),
        Some(&Effect::PackSynced {
            instance: "main".into(),
            failed: None
        })
    );
}

/// What a version move did is said in the moved game's line (Światy, Moje gry) and the first sentence on its pack's
/// card; the player's own items switched off and the pack's left out are named.
#[test]
fn a_moved_packs_note_names_what_changed() {
    let m = pgl_core::packmove::Moved {
        pack: "split".into(),
        from: "26.3".into(),
        to: "26.4".into(),
        kept: Vec::new(),
        kept_game: Some(("split-26-3".into(), "Lekka (26.3)".into())),
        dropped: vec!["AppleSkin".into()],
        disabled: vec!["Mój mod".into()],
        updated: vec!["Inny mod".into()],
    };
    let t = super::instances::moved_text(&m);
    assert!(
        t.pl.starts_with("Przeniesiona na Minecraft 26.4. "),
        "{}",
        t.pl
    );
    for part in [
        "Wersja 26.3 została w Bibliotece jako „Lekka (26.3)”",
        "AppleSkin",
        "Wyłączone (brak wersji na 26.4): Mój mod",
        "Inny mod",
    ] {
        assert!(t.pl.contains(part), "{part}: {}", t.pl);
    }
    assert!(t.en.starts_with("Moved to Minecraft 26.4. "), "{}", t.en);
    assert!(
        t.en.contains("Switched off (no version for 26.4): Mój mod"),
        "{}",
        t.en
    );
    let quiet = super::instances::moved_text(&pgl_core::packmove::Moved {
        from: "26.3".into(),
        to: "26.4".into(),
        ..Default::default()
    });
    assert_eq!(quiet.pl, "Przeniesiona na Minecraft 26.4.");
}

/// A game as the moves see it: `pack`'s game (or the player's copy following `follows`) on `minecraft`.
fn pack_game(id: &str, minecraft: &str, pack: Option<&str>, follows: Option<&str>) -> Instance {
    Instance {
        id: id.into(),
        name: Text::new(id, id),
        minecraft: minecraft.into(),
        loader: Loader::Fabric,
        mods: 3,
        last_played: None,
        pack: pack.map(Into::into),
        own: pack.is_none(),
        pad: None,
        split: None,
        voice_chat: false,
        retired_note: false,
        follows: follows.map(Into::into),
        neoforge_beta: false,
        moved_note: None,
        made: true,
        icon: Default::default(),
    }
}

#[test]
fn a_pack_game_shows_its_packs_newest_version_marked_latest_and_the_target_while_its_move_is_pending()
 {
    let v = |minecraft: &str, latest, pending| ShownVersion {
        minecraft: minecraft.into(),
        latest,
        pending,
    };
    // Behind its pack: the target, pending; on it: latest; no pack: as it is, unmarked.
    assert_eq!(shown_version("26.3", Some("26.4")), v("26.4", true, true));
    assert_eq!(shown_version("26.4", Some("26.4")), v("26.4", true, false));
    assert_eq!(shown_version("26.3", None), v("26.3", false, false));
    // Never backwards, never on a version that is no plain release number, never for a game not made yet.
    assert_eq!(shown_version("26.5", Some("26.4")), v("26.5", false, false));
    assert_eq!(
        shown_version("26.5-snapshot-1", Some("26.4")),
        v("26.5-snapshot-1", false, false)
    );
    assert_eq!(shown_version("", Some("26.4")), v("", false, false));
    // Through the Library: a ready pack's game and the player's copy that follows a pack; his own game is left alone.
    let mut lib = LibraryState::new("main");
    lib.packs = Load::Ready(packs::ready().unwrap());
    let newest = packs::PACKS_MINECRAFT;
    let old = pack_game("plynne", "26.3", Some("shadery-plynne"), None);
    let copy = pack_game("moja", "26.3", None, Some("split"));
    let own = pack_game("swoja", "26.3", None, None);
    lib.instances = Load::Ready(vec![old.clone(), copy.clone(), own.clone()]);
    assert_eq!(lib.game_version(&old), v(newest, true, true));
    assert_eq!(lib.game_version(&copy), v(newest, true, true));
    assert_eq!(lib.game_version(&own), v("26.3", false, false));
    assert_eq!(lib.pending_moves(), ["plynne", "moja"]);
}

/// The VR pack's pin: its game and the player's copy that follows it are never pending, never marked
/// „Najnowsza” (26.3 is not the newest), and no move starts for them, even where the pack names a newer version.
#[test]
fn a_pinned_packs_games_show_their_own_version_and_never_move() {
    let v = |minecraft: &str| ShownVersion {
        minecraft: minecraft.into(),
        latest: false,
        pending: false,
    };
    let mut packs = packs::ready().unwrap();
    let k = packs.iter().position(|p| p.id == "vr").unwrap();
    assert!(packs[k].pinned.is_some() && packs[k].minecraft == "26.3");
    for minecraft in ["26.3", "26.4"] {
        packs[k].minecraft = minecraft.into();
        let mut lib = LibraryState::new("main");
        lib.vr_support = true;
        lib.on_event(Event::Packs(Ok(packs.clone())), None, BACK);
        let list = vec![
            pack_game("vr", "26.2", Some("vr"), None),
            pack_game("vr-moja", "26.3", None, Some("vr")),
        ];
        lib.on_event(Event::Instances(Ok(list.clone())), None, BACK);
        assert_eq!(lib.game_version(&list[0]), v("26.2"), "{minecraft}");
        assert_eq!(lib.game_version(&list[1]), v("26.3"), "{minecraft}");
        assert!(lib.pending_moves().is_empty(), "{minecraft}");
        assert!(
            !(lib.take_requests().iter()).any(|r| matches!(r, Request::Act(Act::MovePack { .. }))),
            "{minecraft}"
        );
    }
}

/// „Wsparcie VR”: off, no VR pack and no VR game is a tile or listed anywhere (they stay on disk);
/// on, the VR section follows Polecamy: the VR pack where an OpenVR runtime was found, else „Potrzebny SteamVR” and
/// the VR pack's game as a plain tile; the player's copies of it with it. Polecamy stays the three packs either way.
#[test]
fn the_vr_section_shows_only_with_vr_support_on() {
    let mut lib = LibraryState::new("main");
    lib.on_event(Event::Packs(Ok(packs::ready().unwrap())), None, BACK);
    let vr_k = (lib.packs.ready().unwrap().iter())
        .position(|p| p.vr)
        .unwrap();
    let list = vec![
        pack_game("plynne", "26.4", Some("shadery-plynne"), None),
        pack_game("vr", "26.3", Some("vr"), None),
        pack_game("vr-moja", "26.3", None, Some("vr")),
        pack_game("swoja", "26.4", None, None),
    ];
    lib.on_event(Event::Instances(Ok(list)), None, BACK);
    let ids = |lib: &LibraryState| -> Vec<String> {
        lib.instance_list().iter().map(|i| i.id.clone()).collect()
    };
    let games = |lib: &LibraryState| -> Vec<Tile> { lib.tiles().into_iter().skip(3).collect() };
    // Off (the default): nothing of VR.
    assert!(!lib.vr_support && !lib.vr_section() && !lib.vr_needs_runtime());
    assert_eq!(ids(&lib), ["plynne", "swoja"]);
    assert_eq!(lib.recommended_count(), 3);
    assert_eq!(lib.vr_count(), 0);
    assert_eq!(games(&lib), [Tile::Game("swoja".into())]);
    assert!(!lib.tiles().contains(&Tile::Pack(vr_k)));
    assert_eq!(lib.tile_rows().len(), 3, "Polecamy, the games, Nowa gra");
    // On, no runtime: „Potrzebny SteamVR”, no VR pack tile; the VR games in the section.
    lib.vr_probe = VrProbe(|| false);
    lib.set_vr_support(true);
    assert!(lib.vr_section() && lib.vr_needs_runtime());
    assert_eq!(ids(&lib), ["plynne", "vr", "vr-moja", "swoja"]);
    assert_eq!(lib.vr_count(), 2);
    assert_eq!(
        games(&lib),
        [
            Tile::Game("vr".into()),
            Tile::Game("vr-moja".into()),
            Tile::Game("swoja".into())
        ]
    );
    assert_eq!(
        lib.tile_rows().len(),
        4,
        "Polecamy, VR, the games, Nowa gra"
    );
    // On with SteamVR: the VR pack's tile (its game is the pack's), the copy beside it.
    lib.vr_probe = VrProbe(|| true);
    lib.set_vr_support(true);
    assert!(!lib.vr_needs_runtime());
    assert_eq!(lib.vr_count(), 2);
    assert_eq!(
        games(&lib),
        [
            Tile::Pack(vr_k),
            Tile::Game("vr-moja".into()),
            Tile::Game("swoja".into())
        ]
    );
    assert_eq!(lib.tile_game(3).map(|g| g.id.as_str()), Some("vr"));
    // Off again: hidden, not removed (the full list is kept and shown again).
    lib.set_vr_support(false);
    assert_eq!(ids(&lib), ["plynne", "swoja"]);
    assert_eq!(lib.vr_count(), 0);
    lib.set_vr_support(true);
    assert_eq!(ids(&lib).len(), 4);
    // The switch's A on Ustawienia (the hub's logic): it flips and says what it does.
    assert_eq!(
        lib.accept_label(Page::Hub, ids::VR_SUPPORT),
        Some(Str::LibTurnOff)
    );
    assert_eq!(lib.activate(Page::Hub, ids::VR_SUPPORT), Effect::Switched);
    assert!(!lib.vr_support);
    assert_eq!(
        lib.accept_label(Page::Hub, ids::VR_SUPPORT),
        Some(Str::LibTurnOn)
    );
}

#[test]
fn a_pending_move_starts_when_the_games_are_listed_one_at_a_time_and_a_failed_one_waits_for_the_library_to_open()
 {
    let mut lib = LibraryState::new("main");
    lib.on_event(Event::Packs(Ok(packs::ready().unwrap())), None, BACK);
    assert!(lib.take_requests().is_empty(), "no games listed yet");
    let list = vec![
        pack_game("plynne", "26.3", Some("shadery-plynne"), None),
        pack_game("moja", "26.3", None, Some("split")),
    ];
    lib.on_event(Event::Instances(Ok(list.clone())), None, BACK);
    let moves = |requests: Vec<Request>| -> Vec<String> {
        (requests.into_iter())
            .filter_map(|r| match r {
                Request::Act(Act::MovePack { instance }) => Some(instance),
                _ => None,
            })
            .collect()
    };
    assert_eq!(moves(lib.take_requests()), ["plynne"]);
    // Its card says the move runs, as an install's does.
    assert_eq!(lib.moving.as_deref(), Some("plynne"));
    let k = (lib.packs.ready().unwrap().iter())
        .position(|p| p.id == "shadery-plynne")
        .unwrap();
    assert!(matches!(lib.pack_state(k), PackState::Installing(_)));
    // Listed again meanwhile: nothing more starts.
    lib.on_event(Event::Instances(Ok(list.clone())), None, BACK);
    assert!(moves(lib.take_requests()).is_empty());
    // No network: quiet, the next one starts, the failed one is not tried again in a loop.
    let answer = |lib: &mut LibraryState, id: &str, outcome| {
        let act = Act::MovePack {
            instance: id.into(),
        };
        lib.on_event(Event::Answer(act, outcome), None, BACK)
    };
    assert_eq!(
        answer(&mut lib, "plynne", Outcome::Failed("sieć".into())),
        Effect::PackMoved { moved: false }
    );
    assert_eq!(lib.busy_pack, None);
    assert_eq!(moves(lib.take_requests()), ["moja"]);
    answer(&mut lib, "moja", Outcome::Failed("sieć".into()));
    lib.on_event(Event::Instances(Ok(list.clone())), None, BACK);
    assert!(moves(lib.take_requests()).is_empty());
    // The Library opens: tried again, once each.
    lib.open(Page::Hub);
    assert_eq!(moves(lib.take_requests()), ["plynne"]);
    // Moved: the games are read again (the new version, its note); the next starts from that list.
    assert_eq!(
        answer(&mut lib, "plynne", Outcome::Done),
        Effect::PackMoved { moved: true }
    );
    let requests = lib.take_requests();
    assert!(requests.contains(&Request::Instances), "{requests:?}");
    assert!(moves(requests).is_empty());
    let mut moved = list.clone();
    moved[0].minecraft = packs::PACKS_MINECRAFT.into();
    lib.on_event(Event::Instances(Ok(moved)), None, BACK);
    assert_eq!(moves(lib.take_requests()), ["moja"]);
    // Nothing starts beside an install or an update of mods.
    answer(&mut lib, "moja", Outcome::Failed("sieć".into()));
    lib.mods_busy = Some(ModProgress::default());
    lib.open(Page::Hub);
    assert!(moves(lib.take_requests()).is_empty());
}

#[test]
fn a_server_is_already_there_by_its_address_and_a_world_by_its_folder_or_its_name() {
    // Servers: any case, spaces, a trailing dot and the default port do not make another server; another port does.
    assert_eq!(server_key(" Play.Example.com:25565 "), "play.example.com");
    let server = |address: &str| Server {
        id: address.into(),
        name: "x".into(),
        address: address.into(),
        pinned: false,
        ping_ms: None,
        players: None,
        pinging: false,
    };
    let list = [server("play.example.com"), server("mc.other.pl:25570")];
    assert!(servers_hold(&list, "PLAY.example.com:25565"));
    assert!(servers_hold(&list, "mc.other.pl:25570"));
    assert!(!servers_hold(&list, "mc.other.pl"));
    assert!(!servers_hold(&list, ""));
    // Worlds: the same folder, or the same name on screen (any case); never an empty name.
    let base = fake::FakeWorlds::default().worlds("main").unwrap()[0].clone();
    let world = |id: &str, name: &str| World {
        id: id.into(),
        name: name.into(),
        ..base.clone()
    };
    let there = [world("labirynt", "Mapa przygodowa – Labirynt")];
    assert!(worlds_hold(&there, &world("labirynt", "Inna nazwa")));
    assert!(worlds_hold(
        &there,
        &world("kopia", " mapa PRZYGODOWA – labirynt ")
    ));
    assert!(!worlds_hold(&there, &world("nowy", "Nowy świat")));
    assert!(!worlds_hold(&[world("a", "")], &world("b", "")));
}

#[test]
fn sending_where_it_is_already_never_overwrites_a_world_asks_and_a_server_is_not_added_twice() {
    let mut lib = LibraryState::new("main");
    let mut games = fake::instances();
    games.retain(|g| g.minecraft == "26.3");
    assert!(games.len() >= 2, "{games:?}");
    let target = games[1].id.clone();
    lib.instances = Load::Ready(games);
    // A world the target has (the same name): the row says so, its A asks, Anuluj is nothing, „Kopiuj obok” copies.
    let world = fake::FakeWorlds::default().worlds("main").unwrap()[0].clone();
    lib.sending = Some(world.clone());
    lib.game_worlds.insert(
        target.clone(),
        Load::Ready(vec![World {
            id: "inny-folder".into(),
            ..world.clone()
        }]),
    );
    let k = (lib.targets().iter()).position(|t| t.id == target).unwrap();
    assert!(lib.already_there(&target));
    let Effect::Ask(confirm @ Confirm::WorldThere { moving: false, .. }) =
        lib.activate(Page::WorldTarget, ids::target(k))
    else {
        panic!("not asked");
    };
    assert!(
        lib.take_requests().is_empty(),
        "nothing sent before the answer"
    );
    lib.confirmed(&confirm);
    assert!(matches!(&lib.take_requests()[..],
        [Request::Act(Act::SendWorld { target: t, moving: false, .. })] if *t == target));
    // A world the target does not have goes as before.
    lib.game_worlds
        .insert(target.clone(), Load::Ready(Vec::new()));
    assert!(!lib.already_there(&target));
    lib.activate(Page::WorldTarget, ids::target(k));
    assert!(matches!(
        &lib.take_requests()[..],
        [Request::Act(Act::SendWorld { .. })]
    ));
    // A server on the target's list already: said, nothing sent.
    lib.sending = None;
    let server = fake::FakeServers::default().servers("main").unwrap()[0].clone();
    lib.sending_server = Some(server.clone());
    lib.game_servers.insert(
        target.clone(),
        Load::Ready(vec![Server {
            // Written another way: the default port left out, spaces around.
            address: format!(" {} ", server.address.trim_end_matches(":25565")),
            ..server.clone()
        }]),
    );
    let k = (lib.targets().iter()).position(|t| t.id == target).unwrap();
    assert_eq!(
        lib.activate(Page::WorldTarget, ids::target(k)),
        Effect::Toast(ToastKind::Info, Str::LibServerThere)
    );
    assert!(lib.take_requests().is_empty());
    // Not read yet: not claimed; the picker reads the targets' lists (servers only read, never seeded).
    lib.game_servers.clear();
    assert!(!lib.already_there(&target));
    lib.on_event(
        Event::Instances(Ok(lib.instance_list().to_vec())),
        Some(Page::WorldTarget),
        BACK,
    );
    let requests = lib.take_requests();
    assert!(requests.contains(&Request::Servers {
        instance: target.clone()
    }));
    assert!(
        !requests.iter().any(|r| matches!(r, Request::Act(_))),
        "{requests:?}"
    );
}

/// „Dodaj grę” offers CurseForge only in a build with its key, ATLauncher always; each opens the same search page for
/// its own source (ATLauncher's without the Minecraft and loader filters: its list names neither), and the search
/// asks the source chosen.
#[test]
fn add_a_game_offers_curseforge_with_a_key_and_atlauncher() {
    let (mut lib, svc) = opened(Page::Instances);
    lib.open(Page::AddGame);
    settle(&mut lib, &svc, Some(Page::AddGame));
    // The sample services offer CurseForge (an official build's); without its key the row is not there.
    assert!(lib.curseforge);
    assert_eq!(
        lib.rows(Page::AddGame, BACK)[..3],
        [
            vec![ids::ADD_MODRINTH],
            vec![ids::ADD_CURSEFORGE],
            vec![ids::ADD_ATLAUNCHER]
        ]
    );
    lib.on_event(
        Event::Found {
            list: Vec::new(),
            curseforge: false,
        },
        Some(Page::AddGame),
        BACK,
    );
    assert!(
        !lib.rows(Page::AddGame, BACK)
            .contains(&vec![ids::ADD_CURSEFORGE])
    );
    assert_eq!(
        lib.activate(Page::AddGame, ids::ADD_ATLAUNCHER),
        Effect::Open(Page::Modpacks)
    );
    assert_eq!(lib.pack_source, addgame::PackSource::AtLauncher);
    lib.open(Page::Modpacks);
    let sent = lib.take_requests();
    assert!(
        sent.iter().any(|r| matches!(
            r,
            Request::PackSearch {
                source: addgame::PackSource::AtLauncher,
                offset: 0,
                ..
            }
        )),
        "{sent:?}"
    );
    let rows = lib.rows(Page::Modpacks, BACK);
    assert_eq!(rows[0], vec![ids::PACK_SEARCH]);
    assert!(!rows.contains(&vec![ids::PACK_MC]) && !rows.contains(&vec![ids::PACK_LOADER]));
    // A late page of Modrinth's search is not this source's: dropped.
    let late = Event::PackHits {
        source: addgame::PackSource::Modrinth,
        query: String::new(),
        minecraft: lib.pack_mc.clone(),
        all: lib.pack_all,
        offset: 0,
        result: Ok(addgame::PackHits {
            total: 1,
            hits: Vec::new(),
        }),
    };
    lib.on_event(late, Some(Page::Modpacks), BACK);
    assert!(matches!(lib.pack_hits, Load::Loading));
    // Back to Modrinth: its filters again.
    lib.activate(Page::AddGame, ids::ADD_MODRINTH);
    assert!(lib.rows(Page::Modpacks, BACK).contains(&vec![ids::PACK_MC]));
}

/// A pack whose files the launcher may not fetch: the install makes nothing and „Pobierz ręcznie” lists the files
/// (found or still to download); its last row runs the same install again once every one is found, and a desktop
/// opens a file's page.
#[test]
fn files_to_download_by_hand_open_their_page_and_retry_the_install() {
    let (mut lib, _svc) = opened(Page::Instances);
    let act = Act::NewModpack {
        project: "atl:SomePack".into(),
        version: "1.0".into(),
    };
    let file = |name: &str, found: bool| addgame::ManualInfo {
        name: name.into(),
        file_name: format!("{name}.jar"),
        page: format!("https://www.curseforge.com/minecraft/mc-mods/{name}/download/1"),
        found,
    };
    let effect = lib.on_event(
        Event::Answer(
            act.clone(),
            Outcome::NeedFiles(vec![file("delta-cull", false), file("beta-menu", true)]),
        ),
        Some(Page::ModpackPage),
        BACK,
    );
    assert_eq!(effect, Effect::Open(Page::ManualFiles));
    assert!(lib.mods_busy.is_none());
    lib.open(Page::ManualFiles);
    assert_eq!(
        lib.rows(Page::ManualFiles, BACK),
        vec![
            vec![ids::manual_file(0)],
            vec![ids::manual_file(1)],
            vec![ids::MANUAL_RETRY],
            vec![BACK]
        ]
    );
    // A desktop: the page in the browser.
    lib.gaming = false;
    lib.open_folders = true;
    lib.activate(Page::ManualFiles, ids::manual_file(0));
    let sent = lib.take_requests();
    assert_eq!(
        sent,
        vec![Request::Act(Act::OpenLink {
            url: "https://www.curseforge.com/minecraft/mc-mods/delta-cull/download/1".into()
        })]
    );
    // Gaming mode: the QR code beside the list is the way; Enter opens nothing.
    lib.gaming = true;
    lib.activate(Page::ManualFiles, ids::manual_file(0));
    assert!(lib.take_requests().is_empty());
    // Sprawdź Pobrane i zainstaluj: the same install again.
    lib.activate(Page::ManualFiles, ids::MANUAL_RETRY);
    assert_eq!(lib.take_requests(), vec![Request::Act(act)]);
    assert!(lib.mods_busy.is_some());
}

/// „Wersja loadera” from Wersja gry: the game's loader's versions, newest first, each marked; the newest that fits
/// is named; a pick away from the pack's version or one a mod refuses asks first and says why; the game's own does
/// nothing; a pick saves the loader's version on the game's Minecraft as Wersja gry saves a version.
#[test]
fn loader_versions_list_the_loaders_versions_and_a_pick_saves_or_asks_first() {
    let (mut lib, svc) = opened(Page::Versions);
    assert!(
        lib.rows(Page::Versions, BACK)
            .concat()
            .contains(&ids::LOADER_VERSION)
    );
    assert_eq!(
        lib.activate(Page::Versions, ids::LOADER_VERSION),
        Effect::Open(Page::LoaderVersions)
    );
    lib.open(Page::LoaderVersions);
    settle(&mut lib, &svc, Some(Page::LoaderVersions));
    let l = lib.loader_list.ready().expect("the list").clone();
    assert_eq!(l.best.as_deref(), Some("0.20.4"));
    assert_eq!(l.rows.len(), 6);
    assert_eq!(
        lib.rows(Page::LoaderVersions, BACK).len(),
        7,
        "a row per version and the way back"
    );
    let current = l.rows.iter().position(|r| r.current).unwrap();
    assert!(l.rows[current].pack && l.rows[current].refused_by.as_deref() == Some("Sodium"));
    assert_eq!(
        lib.activate(Page::LoaderVersions, ids::loader_row(current)),
        Effect::Nothing
    );
    assert!(lib.take_requests().is_empty());
    // The newest that fits, away from the pack's version: asked, the pack named, no mod.
    let Effect::Ask(Confirm::LoaderPick { version, warn, .. }) =
        lib.activate(Page::LoaderVersions, ids::loader_row(1))
    else {
        panic!("no question");
    };
    assert_eq!(version, "0.20.4");
    assert!(
        warn.pl.contains("Paczka") && !warn.pl.contains("Sodium"),
        "{}",
        warn.pl
    );
    // One Sodium refuses: both reasons.
    let Effect::Ask(ask @ Confirm::LoaderPick { .. }) =
        lib.activate(Page::LoaderVersions, ids::loader_row(4))
    else {
        panic!("no question");
    };
    let Confirm::LoaderPick { warn, .. } = &ask else {
        unreachable!()
    };
    assert!(
        warn.en.contains("Sodium does not work with Fabric 0.18.4"),
        "{}",
        warn.en
    );
    lib.confirmed(&ask);
    let sent = lib.take_requests();
    let [Request::Act(act @ Act::SetLoader { .. })] = &sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(
        lib.on_event(
            Event::Answer(act.clone(), Outcome::Done),
            Some(Page::LoaderVersions),
            BACK
        ),
        Effect::SaveVersion {
            instance: "main".into(),
            version: "26.3".into(),
            fabric: Some("0.18.4".into()),
            loader: Loader::Fabric,
        }
    );
    assert!(lib.loader_list.ready().unwrap().rows[4].current);
}

/// Mody's resource packs: the switched-on ones (listed first, in the game's order) get Wyżej and Niżej from two on;
/// the one with nothing to do is off; a move asks the service and the focus goes with the pack to its new row.
#[test]
fn switched_on_resource_packs_move_up_and_down_and_the_focus_follows() {
    let mut lib = LibraryState::new("main");
    lib.open(Page::Mods);
    lib.mods_kind = ContentKind::ResourcePack;
    lib.take_requests();
    let pack = |id: &str, in_use: Option<u32>| InstalledMod {
        id: id.into(),
        name: id.into(),
        kind: ContentKind::ResourcePack,
        enabled: in_use.is_some(),
        in_use,
        ..fake::FakeMods::default()
            .installed("x", ContentKind::Mod)
            .unwrap()[0]
            .clone()
    };
    let list = vec![
        pack("Top.zip", Some(1)),
        pack("Low.zip", Some(2)),
        pack("Off.zip", None),
    ];
    lib.on_event(
        Event::Mods {
            kind: ContentKind::ResourcePack,
            result: Ok(list.clone()),
        },
        Some(Page::Mods),
        BACK,
    );
    let rows = lib.rows(Page::Mods, BACK);
    let row = |i: usize| {
        rows.iter()
            .find(|r| r[0] == ids::installed(i))
            .unwrap()
            .clone()
    };
    assert_eq!(
        row(0),
        [
            ids::installed(0),
            ids::mod_up(0),
            ids::mod_down(0),
            ids::mod_remove(0)
        ]
    );
    assert_eq!(
        row(1),
        [
            ids::installed(1),
            ids::mod_up(1),
            ids::mod_down(1),
            ids::mod_remove(1)
        ]
    );
    assert_eq!(row(2), [ids::installed(2), ids::mod_remove(2)]);
    assert!(!lib.accepts(Page::Mods, ids::mod_up(0)) && lib.accepts(Page::Mods, ids::mod_down(0)));
    assert!(lib.accepts(Page::Mods, ids::mod_up(1)) && !lib.accepts(Page::Mods, ids::mod_down(1)));
    assert_eq!(
        lib.accept_label(Page::Mods, ids::mod_up(1)),
        Some(Str::LibPackUp)
    );
    assert_eq!(
        lib.accept_label(Page::Mods, ids::installed(2)),
        Some(Str::LibTurnOn)
    );

    // Low up: the service is asked; its answer moves the focus to Wyżej of the row the pack is on now.
    assert_eq!(lib.activate(Page::Mods, ids::mod_up(1)), Effect::Nothing);
    let act = Act::OrderPack {
        instance: "main".into(),
        id: "Low.zip".into(),
        up: true,
    };
    assert!(lib.take_requests().contains(&Request::Act(act.clone())));
    assert!(act.writes_game_files(), "never while the game runs");
    assert_eq!(
        lib.on_event(Event::Answer(act, Outcome::Done), Some(Page::Mods), BACK),
        Effect::Focus(ids::mod_up(0))
    );
    assert!(lib.take_requests().iter().any(|r| matches!(
        r,
        Request::Mods {
            kind: ContentKind::ResourcePack,
            ..
        }
    )));

    // One pack on: no order buttons; shaders never have them.
    lib.on_event(
        Event::Mods {
            kind: ContentKind::ResourcePack,
            result: Ok(vec![pack("Top.zip", Some(1)), pack("Off.zip", None)]),
        },
        Some(Page::Mods),
        BACK,
    );
    let rows = lib.rows(Page::Mods, BACK);
    assert!(!rows.iter().flatten().any(|id| id.name == "mod-up"));
}

/// „bez Fabric” only where Fabric is the loader shown: under Forge, NeoForge, Quilt, Legacy Fabric, Babric or Vanilla a
/// version without a Fabric build says nothing (those lists hold only the versions their loader has a build for).
#[test]
fn only_fabric_shown_says_a_version_has_no_fabric() {
    assert!(super::lacks_shown_loader(Loader::Fabric, false));
    assert!(!super::lacks_shown_loader(Loader::Fabric, true));
    for loader in [
        Loader::Vanilla,
        Loader::Quilt,
        Loader::NeoForge,
        Loader::Forge,
        Loader::LegacyFabric,
        Loader::Babric,
    ] {
        assert!(!super::lacks_shown_loader(loader, false), "{loader:?}");
        assert!(!super::lacks_shown_loader(loader, true), "{loader:?}");
    }
}

/// Review 1.0 item 14: a card's menu is drawn one kind of thing to a line, at most three to a line, and the item
/// that removes the game is not among them (it stands apart, across from „Anuluj”). Biblioteka's menu says it is
/// „Edytuj”'s; a slider card's is not.
#[test]
fn a_cards_menu_is_one_kind_to_a_line_and_removal_apart() {
    use CardItem as I;
    let menu = |items: Vec<CardItem>| CardMenu {
        instance: "main".into(),
        name: Text::new("Moja gra", "My game"),
        items,
        edit: true,
    };
    // An own game's full Edytuj.
    let full = menu(vec![
        I::Mods,
        I::Shaders,
        I::ResourcePacks,
        I::Version,
        I::Logo,
        I::UpdatePack,
        I::Duplicate,
        I::Export,
        I::Folder,
        I::Remove,
    ]);
    assert_eq!(
        full.lines(),
        (
            vec![vec![0, 1, 2], vec![3, 4], vec![5], vec![6, 7, 8]],
            Some(9)
        )
    );
    // A slider card's menu: Graj with the star, then the copies; Odinstaluj apart.
    let card = menu(vec![
        I::Play,
        I::UpdatePack,
        I::Favourite(true),
        I::Duplicate,
        I::Export,
        I::Uninstall,
    ]);
    assert_eq!(
        card.lines(),
        (vec![vec![0, 2], vec![1], vec![3, 4]], Some(5))
    );
    // Without a removal, nothing apart.
    assert_eq!(menu(vec![I::Mods]).lines(), (vec![vec![0]], None));
    // The menus the Library builds: Edytuj's says so, a card's does not.
    let (mut lib, svc) = opened(Page::Hub);
    lib.on_event(
        Event::Instances(Ok(fake::instances())),
        Some(Page::Hub),
        BACK,
    );
    settle(&mut lib, &svc, Some(Page::Hub));
    let Some(edit) = lib.edit_menu("main") else {
        panic!("no Edytuj");
    };
    assert!(edit.edit);
    assert_eq!(edit.lines().1, Some(edit.items.len() - 1));
}

/// The showcase of a zip refused over one file name ends with the toast that names the file, and it stays for
/// the shot (the example holds the clock for it).
#[test]
fn the_refused_name_showcase_shows_its_toast() {
    let (_, msgs) = (crate::library::showcase().into_iter())
        .find(|(n, _)| *n == "lib-import-unsafe-name")
        .unwrap();
    let mut s = crate::ui::screens::home::showcase_base(&crate::settings::AppSettings::default());
    for m in msgs {
        s.update(m);
    }
    let toast = s.toast.clone().unwrap_or_default();
    assert!(toast.contains("„saves/Wyspa/nul.dat”"), "{toast:?}");
    let t0 = std::time::Instant::now();
    s.frozen_now = Some(t0);
    s.update(crate::state::Msg::Tick(t0 + crate::state::TOAST_TIME * 2));
    s.update(crate::state::Msg::Tick(t0 + crate::state::TOAST_TIME * 3));
    assert_eq!(s.toast.as_deref(), Some(toast.as_str()));
}

/// „Dołącz” on Serwery: beside every server while the game Graj starts (the set one, `target`) can be started straight
/// into one, first after the server (A on the server does the same, its verb „Dołącz”): Play of THAT game into the
/// row's address, whichever game's heading the server is under, and nothing is chosen. Where the set game takes no
/// server at start (before 1.6 without a Fabric loader; 1.14–1.19 without our Fabric jar) no button anywhere, A on a
/// server edits it as before; an address no game may be started into has no button either.
#[test]
fn dolacz_starts_the_set_game_into_the_rows_server_where_its_version_can() {
    let (mut lib, svc) = opened(Page::Servers);
    lib.target = "przygoda".into();
    let join = |k: usize| ids::server_join(k);
    let rows = lib.rows(Page::Servers, BACK);
    let row_of = |rows: &Vec<Vec<FocusId>>, k: usize| {
        rows.iter()
            .find(|r| r[0] == ids::server(k))
            .cloned()
            .unwrap_or_else(|| panic!("no row of server {k}: {rows:?}"))
    };
    // „Przygoda” (1.21.4, game 2): Dołącz right after its server, before Edytuj.
    let theirs = super::game_item(2, 0);
    assert_eq!(
        &row_of(&rows, theirs)[..3],
        [ids::server(theirs), join(theirs), ids::server_edit(theirs)]
    );
    assert_eq!(
        lib.accept_label(Page::Servers, ids::server(theirs)),
        Some(Str::LibJoin)
    );
    assert_eq!(
        lib.accept_label(Page::Servers, join(theirs)),
        Some(Str::LibJoin)
    );
    let address = lib.server_at(theirs).unwrap().address.clone();
    for id in [join(theirs), ids::server(theirs)] {
        lib.choose("main", None);
        assert_eq!(
            lib.activate(Page::Servers, id),
            Effect::JoinServer {
                instance: "przygoda".into(),
                address: address.clone(),
            },
            "{id:?}"
        );
        assert_eq!(lib.instance, "main", "a join chooses nothing");
        assert_eq!(lib.made_current, None);
    }
    // Every server of „Moja gra” (26.3) joins its own address, in the set game („Przygoda”), not in „Moja gra”.
    let n = lib.game_count(Page::Servers, 0);
    assert!(n >= 2);
    for i in 0..n {
        let k = super::game_item(0, i);
        let want = lib.server_at(k).unwrap().address.clone();
        assert!(row_of(&rows, k).contains(&join(k)));
        assert_eq!(
            lib.activate(Page::Servers, join(k)),
            Effect::JoinServer {
                instance: "przygoda".into(),
                address: want
            }
        );
    }
    // Another row action on a game's server (Edytuj) chooses that game for the form only, never as the current one.
    let k = super::game_item(0, 0);
    assert_eq!(
        lib.activate(Page::Servers, ids::server_edit(k)),
        Effect::Open(Page::ServerForm)
    );
    assert_eq!(lib.instance, "main");
    assert_eq!(lib.made_current, None);

    // The version decides; the backend checks it again.
    let set = |lib: &mut LibraryState, mc: &str, loader: Loader, pad: Option<bool>| {
        if let Load::Ready(list) = &mut lib.instances {
            let p = list.iter_mut().find(|i| i.id == "przygoda").unwrap();
            p.minecraft = mc.into();
            p.loader = loader;
            p.pad = pad;
        }
    };
    for (mc, loader, pad, joins) in [
        ("26.3", Loader::Fabric, Some(true), true),
        ("1.20.1", Loader::Vanilla, None, true),
        ("1.12.2", Loader::Forge, None, true),
        ("1.8.9", Loader::Vanilla, None, true),
        ("1.6.4", Loader::Vanilla, None, true),
        // Connects too early: only with our Fabric jar in the game.
        ("1.16.5", Loader::Fabric, Some(true), true),
        ("1.16.5", Loader::Vanilla, None, false),
        ("1.18.2", Loader::Forge, None, false),
        ("1.19", Loader::Fabric, Some(false), false),
        // Before 1.6: Mojang's own start drops --server; Fabric's applet launcher (Ornithe, Legacy Fabric) passes it.
        ("1.5.2", Loader::Vanilla, None, false),
        ("b1.8.1", Loader::Vanilla, None, false),
        ("1.5.2", Loader::Fabric, Some(true), true),
        ("b1.8.1", Loader::Fabric, None, true),
        ("1.4.7", Loader::LegacyFabric, None, true),
    ] {
        set(&mut lib, mc, loader, pad);
        assert_eq!(
            lib.joins_server_in("przygoda"),
            joins,
            "{mc} {loader:?} {pad:?}"
        );
        let rows = lib.rows(Page::Servers, BACK);
        assert_eq!(row_of(&rows, theirs).contains(&join(theirs)), joins, "{mc}");
        // „Moja gra”'s servers follow the set game too (its own 26.3 joins; Dołącz would start „Przygoda”).
        let mine = super::game_item(0, 0);
        assert_eq!(row_of(&rows, mine).contains(&join(mine)), joins, "{mc}");
        if !joins {
            // A on the server edits it, as before; its verb says so.
            assert_eq!(
                lib.accept_label(Page::Servers, ids::server(theirs)),
                Some(Str::LibEdit)
            );
            assert_eq!(
                lib.activate(Page::Servers, ids::server(theirs)),
                Effect::Open(Page::ServerForm)
            );
            assert_eq!(
                lib.activate(Page::Servers, join(theirs)),
                Effect::Nothing,
                "{mc}"
            );
        }
    }
    // 1.19 with the pad off everywhere but LAN play on: our jar is still in it (late join).
    set(&mut lib, "1.19", Loader::Fabric, Some(false));
    lib.pad_support = false;
    lib.lan_support = true;
    assert!(lib.joins_server_in("przygoda"));
    lib.lan_support = false;
    assert!(!lib.joins_server_in("przygoda"));

    // An address no game may be started into: no Dołącz, A edits.
    set(&mut lib, "26.3", Loader::Fabric, Some(true));
    lib.lan_support = true;
    lib.pad_support = true;
    if let Some(Load::Ready(list)) = lib.game_servers.get_mut("przygoda") {
        list[0].address = "-demo".into();
    }
    let rows = lib.rows(Page::Servers, BACK);
    assert!(!row_of(&rows, theirs).contains(&join(theirs)));
    assert_eq!(
        lib.activate(Page::Servers, ids::server(theirs)),
        Effect::Open(Page::ServerForm)
    );
    let _ = svc;
}

/// The shot state `real-mods-loaded` shows what it is for: Mody's rows of its game carry the last game's marks, the
/// three mods with raw new lines in their description loaded, the jar that is no mod said so.
#[test]
fn the_mods_loaded_shot_state_has_its_marks() {
    let dir = tempfile::tempdir().unwrap();
    let layout = mods_loaded_game(dir.path()).unwrap();
    let services = Services::real(
        instances::GameDirs::core(layout),
        Arc::new(|| None),
        false,
        None,
    );
    let events = services.serve(Request::Mods {
        instance: "main".into(),
        kind: ContentKind::Mod,
    });
    let rows = events
        .iter()
        .find_map(|e| match e {
            Event::Mods {
                result: Ok(rows), ..
            } => Some(rows),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{events:?}"));
    let loaded = |m: &&InstalledMod| m.loaded == Some(loaded::LoadMark::Loaded);
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert_eq!(rows.iter().filter(loaded).count(), 4, "{rows:?}");
    assert!(rows.iter().any(|m| m.loaded
        == Some(loaded::LoadMark::Failed(loaded::Reason::NotFor(
            loaded::Game::Fabric
        )))));
}
