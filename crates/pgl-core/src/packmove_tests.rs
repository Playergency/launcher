//! The version move against a wiremock Modrinth (no real call): an untouched pack, a copy the player changed, a
//! failed download rolled back, too little disk, and a killed move recovered.

use super::*;
use crate::instance::InstanceConfig;
use crate::layout::Layout;
use crate::{ClientOpts, Endpoints, ErrorKind};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use std::time::Duration;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

const LOADER: &str = "0.20.1";

/// A version of `project` for `game`, its file `<project>-<id>.jar` served (with `body` unless `served` differs:
/// a file that does not match its hash).
fn version(server: &MockServer, project: &str, id: &str, game: &str, date: &str) -> Value {
    let file = format!("{project}-{id}.jar");
    let body = format!("jar {project} {id}");
    json!({
        "id": id, "project_id": project, "name": id, "version_number": id, "version_type": "release",
        "date_published": date, "game_versions": [game], "loaders": ["fabric"], "environment": "client_only",
        "status": "listed",
        "files": [{
            "hashes": {"sha512": hex::encode(Sha512::digest(body.as_bytes())), "sha1": "00"},
            "url": format!("{}/files/{file}", server.uri()), "filename": file, "primary": true,
            "size": body.len(), "file_type": null
        }],
        "dependencies": []
    })
}

/// Project `id` with versions `(version id, game)`; each file served as its hash says, except `bad` ones.
async fn project(server: &MockServer, id: &str, versions: &[(&str, &str)], bad: &[&str]) {
    let vs: Vec<Value> = (versions.iter().enumerate())
        .map(|(i, (v, g))| version(server, id, v, g, &format!("2026-1{i}-01T00:00:00Z")))
        .collect();
    let proj = json!({
        "id": id, "slug": format!("{id}-slug"), "title": format!("Title {id}"), "description": "d",
        "icon_url": null, "project_type": "mod", "downloads": 5, "loaders": ["fabric"]
    });
    Mock::given(method("GET"))
        .and(path(format!("/project/{id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(&proj))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/project/{id}/version")))
        .respond_with(ResponseTemplate::new(200).set_body_json(&vs))
        .mount(server)
        .await;
    for v in &vs {
        let vid = v["id"].as_str().unwrap();
        Mock::given(method("GET"))
            .and(path(format!("/version/{vid}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(v))
            .mount(server)
            .await;
        let body = if bad.contains(&vid) {
            "not the file".to_string()
        } else {
            format!("jar {id} {vid}")
        };
        Mock::given(method("GET"))
            .and(path(format!("/files/{id}-{vid}.jar")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.into_bytes()))
            .mount(server)
            .await;
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    server: MockServer,
    ctx: Ctx,
    api: Modrinth,
}

impl Rig {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let server = MockServer::start().await;
        let ep = Endpoints::all(&server.uri());
        let ctx = Ctx::new(
            Layout::new(dir.path()),
            ep.clone(),
            ClientOpts { allow_http: true },
        )
        .unwrap();
        let api = Modrinth::new(&ep, ClientOpts { allow_http: true })
            .unwrap()
            .with_rate_max_wait(Duration::from_secs(2))
            .with_retry_base(Duration::from_millis(1));
        Self {
            _dir: dir,
            server,
            ctx,
            api,
        }
    }

    fn layout(&self) -> &Layout {
        &self.ctx.layout
    }

    fn inst(&self) -> PathBuf {
        self.layout().instance("lekka").unwrap()
    }

    fn game(&self) -> PathBuf {
        self.inst().join(".minecraft")
    }

    fn cfg(&self) -> InstanceConfig {
        instance::load(self.layout(), "lekka").unwrap()
    }

    /// The pack's game on 26.3 at `pins` (each installed with the launcher's solver), one world in it and one in a
    /// split player's folder.
    async fn pack_on_263(&self, pins: &[(&str, &str)]) {
        let mut cfg = InstanceConfig::new("lekka", "26.3");
        cfg.fabric_loader = Some(LOADER.into());
        cfg.pack = Some("split".into());
        instance::create(self.layout(), &cfg).unwrap();
        let t = Target::for_instance(self.layout(), &cfg).unwrap();
        let pins: modrinth::Pins = pins
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        for p in pins.keys() {
            let plan = modrinth::plan_install_pinned(&self.api, &t, p, &pins)
                .await
                .unwrap();
            assert!(!plan.is_blocked(), "{:?}", plan.problems);
            modrinth::apply_install_solved(&self.api, &t, &plan, &|_, _| {})
                .await
                .unwrap();
        }
        for (saves, world) in [
            (self.game().join("saves"), "Mój świat"),
            (self.inst().join("players/u2/saves"), "Gracz 2"),
        ] {
            std::fs::create_dir_all(saves.join(world).join("region")).unwrap();
            std::fs::write(saves.join(world).join("level.dat"), b"level").unwrap();
            std::fs::write(saves.join(world).join("region/r.0.0.mca"), vec![7u8; 4096]).unwrap();
        }
        std::fs::write(self.game().join("servers.dat"), b"servers").unwrap();
    }

    fn mods(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.game().join("mods"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| !n.starts_with(crate::pad::PREFIX))
            .collect();
        v.sort();
        v
    }

    /// Every instance there is (the moved one and the copy of its old version, when kept).
    fn games(&self) -> Vec<String> {
        instance::list(self.layout()).unwrap()
    }

    /// The copy of the old version's folder.
    fn copy(&self) -> PathBuf {
        self.layout().instance("lekka-26-3").unwrap()
    }

    fn mv(&self, pins: &[(&str, &str)], projects: &[&str], edited: bool) -> Move {
        Move {
            pack: "split".into(),
            to_minecraft: "26.4".into(),
            to_loader: Some(LOADER.into()),
            pins: pins
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            projects: projects.iter().map(|p| p.to_string()).collect(),
            edited,
            game_files: false,
            extra_files: vec![("memo.json".into(), b"{\"synced\":1}".to_vec())],
            old_title: "Lekka (26.3)".into(),
        }
    }

    /// The projects: A moves (26.3 and 26.4 builds), B has no 26.4 build, C is new in the pack, D (the player's
    /// own) has a 26.4 build, E (his own) has none.
    async fn projects(&self, bad: &[&str]) {
        let s = &self.server;
        project(s, "AAAAAAAA", &[("a263", "26.3"), ("a264", "26.4")], bad).await;
        project(s, "BBBBBBBB", &[("b263", "26.3")], bad).await;
        project(s, "CCCCCCCC", &[("c264", "26.4")], bad).await;
        project(s, "DDDDDDDD", &[("d263", "26.3"), ("d264", "26.4")], bad).await;
        project(s, "EEEEEEEE", &[("e263", "26.3")], bad).await;
    }
}

fn no_probe(_: &Path) -> Option<u64> {
    None
}

#[test]
fn only_a_later_release_is_a_move() {
    assert!(newer("26.4", "26.3"));
    assert!(newer("26.4.1", "26.4"));
    assert!(newer("27.1", "26.4"));
    assert!(!newer("26.3", "26.4"));
    assert!(!newer("26.4", "26.4"));
    assert!(!newer("26.4-pre-1", "26.3"));
    assert!(!newer("26.4", "b1.7.3"));
}

/// An untouched pack: our part moves to the new pins with no step of the player's (A updated, B left out of the
/// pack removed, C new installed), the config on 26.4, its worlds and servers carried (they stay in the moved game),
/// the memo written with the switch, the old version's restore points gone, nothing of the move left over; and the
/// old version stays a game of its own, „Lekka (26.3)”, with its own copy of every world (a split player's too), the
/// server list and the old mods, no pack and no pack markers. The next start moves nothing and copies nothing again.
#[tokio::test]
async fn an_untouched_pack_moves_and_its_old_version_stays_a_game_of_its_own() {
    let r = Rig::new().await;
    r.projects(&[]).await;
    r.pack_on_263(&[("AAAAAAAA", "a263"), ("BBBBBBBB", "b263")])
        .await;
    assert_eq!(r.mods(), ["AAAAAAAA-a263.jar", "BBBBBBBB-b263.jar"]);
    std::fs::create_dir_all(r.inst().join(".pgl-snapshot")).unwrap();
    let mv = r.mv(
        &[("AAAAAAAA", "a264"), ("CCCCCCCC", "c264")],
        &["AAAAAAAA", "CCCCCCCC"],
        false,
    );
    let moved = run(&r.ctx, &r.api, "lekka", &mv, &no_probe).await.unwrap();
    assert_eq!(r.cfg().minecraft, "26.4");
    assert_eq!(r.cfg().fabric_loader.as_deref(), Some(LOADER));
    assert_eq!(r.cfg().pack.as_deref(), Some("split"));
    assert_eq!(r.mods(), ["AAAAAAAA-a264.jar", "CCCCCCCC-c264.jar"]);
    assert!(
        (std::fs::read_dir(r.game().join("mods")).unwrap()).any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(crate::pad::PREFIX)),
        "our pad mod for 26.4"
    );
    assert_eq!(moved.dropped, ["Title BBBBBBBB"]);
    assert!(moved.disabled.is_empty() && moved.updated.is_empty());
    assert_eq!((moved.from.as_str(), moved.to.as_str()), ("26.3", "26.4"));
    assert_eq!(
        moved.kept_game,
        Some(("lekka-26-3".to_string(), "Lekka (26.3)".to_string()))
    );
    assert!(moved.kept.is_empty(), "no kept worlds any more");
    assert_eq!(r.games(), ["lekka", "lekka-26-3"]);
    // The moved game keeps its worlds and servers (the game migrates the worlds when it opens them).
    assert!(r.game().join("saves/Mój świat/level.dat").is_file());
    assert!(
        r.inst()
            .join("players/u2/saves/Gracz 2/level.dat")
            .is_file()
    );
    assert_eq!(
        std::fs::read(r.game().join("servers.dat")).unwrap(),
        b"servers"
    );
    // The old version: the player's own game on 26.3, everything of it there, nothing of a pack.
    let old = instance::load(r.layout(), "lekka-26-3").unwrap();
    assert_eq!(old.minecraft, "26.3");
    assert_eq!(old.fabric_loader.as_deref(), Some(LOADER));
    assert_eq!(old.pack, None);
    assert_eq!(old.title.as_deref(), Some("Lekka (26.3)"));
    let old_game = r.copy().join(".minecraft");
    assert_eq!(
        std::fs::read(old_game.join("saves/Mój świat/region/r.0.0.mca"))
            .unwrap()
            .len(),
        4096
    );
    assert!(
        r.copy()
            .join("players/u2/saves/Gracz 2/level.dat")
            .is_file()
    );
    assert_eq!(
        std::fs::read(old_game.join("servers.dat")).unwrap(),
        b"servers"
    );
    let mut old_mods: Vec<String> = std::fs::read_dir(old_game.join("mods"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| !n.starts_with(crate::pad::PREFIX))
        .collect();
    old_mods.sort();
    assert_eq!(old_mods, ["AAAAAAAA-a263.jar", "BBBBBBBB-b263.jar"]);
    for gone in [
        WORK,
        JOURNAL,
        MOVED,
        ORIGIN,
        "memo.json",
        crate::packact::MARKER,
    ] {
        assert!(!r.copy().join(gone).exists(), "{gone} in the copy");
    }
    assert_eq!(
        kept_copy(r.layout(), "lekka", "26.3").as_deref(),
        Some("lekka-26-3")
    );
    // The next start: nothing to recover, nothing newer, no second copy.
    assert_eq!(recover(r.layout(), "lekka").unwrap(), None);
    assert!(run(&r.ctx, &r.api, "lekka", &mv, &no_probe).await.is_err());
    assert_eq!(r.games(), ["lekka", "lekka-26-3"]);
    assert_eq!(
        std::fs::read(r.inst().join("memo.json")).unwrap(),
        b"{\"synced\":1}"
    );
    for gone in [WORK, JOURNAL, ".pgl-snapshot"] {
        assert!(!r.inst().join(gone).exists(), "{gone}");
    }
    assert_eq!(Moved::load(&r.inst()).unwrap(), moved);
    // The record names what is there.
    let t = Target::for_instance(r.layout(), &r.cfg()).unwrap();
    let mut recorded: Vec<String> = (content::scan(&t).unwrap().record().items.into_iter())
        .map(|i| i.version_id)
        .collect();
    recorded.sort();
    assert_eq!(recorded, ["a264", "c264"]);
}

/// A copy the player changed: our part moves (A to its pin, C installed); his own D gets its 26.4 build, his E (no
/// 26.4 build) and our B the pack left out are switched off, not deleted, and named; the origin follows the pack.
#[tokio::test]
async fn an_edited_copy_keeps_the_players_mods_updated_or_switched_off() {
    let r = Rig::new().await;
    r.projects(&[]).await;
    r.pack_on_263(&[
        ("AAAAAAAA", "a263"),
        ("BBBBBBBB", "b263"),
        ("DDDDDDDD", "d263"),
        ("EEEEEEEE", "e263"),
    ])
    .await;
    // A local jar of his own (nothing to look it up by): switched off too.
    std::fs::write(r.game().join("mods/own-local.jar"), b"local").unwrap();
    let mut cfg = r.cfg();
    cfg.pack = None;
    cfg.title = Some("Lekka (moja)".into());
    instance::save(r.layout(), &cfg).unwrap();
    let origin = Origin {
        pack: "split".into(),
        minecraft: "26.3".into(),
        pins: [("AAAAAAAA", "a263"), ("BBBBBBBB", "b263")]
            .into_iter()
            .map(|(a, b)| (a.into(), b.into()))
            .collect(),
    };
    origin.save(&r.inst()).unwrap();
    let mv = r.mv(
        &[("AAAAAAAA", "a264"), ("CCCCCCCC", "c264")],
        &["AAAAAAAA", "CCCCCCCC"],
        true,
    );
    let moved = run(&r.ctx, &r.api, "lekka", &mv, &no_probe).await.unwrap();
    assert_eq!(r.cfg().minecraft, "26.4");
    assert_eq!(r.cfg().pack, None, "still the player's own");
    assert_eq!(
        r.mods(),
        [
            "AAAAAAAA-a264.jar",
            "BBBBBBBB-b263.jar.disabled",
            "CCCCCCCC-c264.jar",
            "DDDDDDDD-d264.jar",
            "EEEEEEEE-e263.jar.disabled",
            "own-local.jar.disabled"
        ]
    );
    assert_eq!(moved.updated, ["Title DDDDDDDD"]);
    assert_eq!(
        moved.disabled,
        ["Title BBBBBBBB", "Title EEEEEEEE", "own-local.jar"]
    );
    assert!(moved.dropped.is_empty());
    let now = Origin::load(&r.inst()).unwrap();
    assert_eq!(now.minecraft, "26.4");
    assert_eq!(now.pins, mv.pins);
}

/// A download that fails its hash stops the move before the switch: the game is on 26.3 with its folders exactly as
/// they were, the world copies of this move gone, no journal or work left.
#[tokio::test]
async fn a_failed_move_leaves_the_old_pack_as_it_was() {
    let r = Rig::new().await;
    r.projects(&["c264"]).await;
    r.pack_on_263(&[("AAAAAAAA", "a263"), ("BBBBBBBB", "b263")])
        .await;
    let before = r.mods();
    let record_before = std::fs::read(r.inst().join(modrinth::RECORD_FILE)).unwrap();
    let mv = r.mv(
        &[("AAAAAAAA", "a264"), ("CCCCCCCC", "c264")],
        &["AAAAAAAA", "CCCCCCCC"],
        false,
    );
    let err = run(&r.ctx, &r.api, "lekka", &mv, &no_probe)
        .await
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::BadServerData, "{err}");
    assert_eq!(r.cfg().minecraft, "26.3");
    assert_eq!(r.mods(), before);
    assert_eq!(
        std::fs::read(r.inst().join(modrinth::RECORD_FILE)).unwrap(),
        record_before
    );
    assert_eq!(
        r.games(),
        ["lekka"],
        "this move's copy of the old version gone"
    );
    for gone in [WORK, JOURNAL, MOVED, "memo.json"] {
        assert!(!r.inst().join(gone).exists(), "{gone}");
    }
    assert!(r.game().join("saves/Mój świat/level.dat").is_file());
}

/// Too little free space for the copy of the old version: nothing is copied, nothing moves (the probe says 1 MB free).
#[tokio::test]
async fn too_little_disk_moves_nothing() {
    let r = Rig::new().await;
    r.projects(&[]).await;
    r.pack_on_263(&[("AAAAAAAA", "a263")]).await;
    let mv = r.mv(&[("AAAAAAAA", "a264")], &["AAAAAAAA"], false);
    let one_mb = |_: &Path| Some(1 << 20);
    let err = run(&r.ctx, &r.api, "lekka", &mv, &one_mb)
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::NoSpace { free, need } if free == 1 << 20 && need > SPACE_MARGIN),
        "{err}"
    );
    assert_eq!(err.kind(), ErrorKind::DiskFull);
    assert_eq!(r.cfg().minecraft, "26.3");
    assert_eq!(r.mods(), ["AAAAAAAA-a263.jar"]);
    assert_eq!(r.games(), ["lekka"]);
    assert!(!r.inst().join(JOURNAL).exists() && !r.inst().join(WORK).exists());
}

/// A copy of the old version an earlier try left (its marker names this game and version) is reused: never a second.
#[tokio::test]
async fn a_copy_an_earlier_try_left_is_reused() {
    let r = Rig::new().await;
    r.projects(&[]).await;
    r.pack_on_263(&[("AAAAAAAA", "a263")]).await;
    let mut cfg = r.cfg();
    cfg.name = "lekka-26-3".into();
    cfg.pack = None;
    cfg.title = Some("Lekka (26.3)".into());
    instance::create(r.layout(), &cfg).unwrap();
    write_json(
        &r.copy().join(KEPT_FROM),
        &KeptFrom {
            source: "lekka".into(),
            minecraft: "26.3".into(),
        },
    )
    .unwrap();
    let mv = r.mv(&[("AAAAAAAA", "a264")], &["AAAAAAAA"], false);
    let moved = run(&r.ctx, &r.api, "lekka", &mv, &no_probe).await.unwrap();
    assert_eq!(moved.kept_game.map(|k| k.0).as_deref(), Some("lekka-26-3"));
    assert_eq!(r.games(), ["lekka", "lekka-26-3"]);
}

/// A launcher killed mid-switch (the journal, mods/ already swapped, the config still on 26.3): the next start puts
/// the old folder back and removes this move's copy of the old version (whole or half built); killed after the config
/// was saved: the leftovers go, the copy stays and the note names it.
#[tokio::test]
async fn a_killed_move_is_put_back_or_finished_at_the_next_start() {
    let r = Rig::new().await;
    r.projects(&[]).await;
    r.pack_on_263(&[("AAAAAAAA", "a263")]).await;
    let old = r.inst().join(WORK).join("old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::rename(r.game().join("mods"), old.join("mods")).unwrap();
    std::fs::create_dir_all(r.game().join("mods")).unwrap();
    std::fs::write(r.game().join("mods/half.jar"), b"staged").unwrap();
    // The copy was whole (renamed into place) and a half-built one of an earlier crash is there too.
    let copy_cfg = InstanceConfig {
        name: "lekka-26-3".into(),
        pack: None,
        title: Some("Lekka (26.3)".into()),
        ..r.cfg()
    };
    instance::create(r.layout(), &copy_cfg).unwrap();
    let marker = KeptFrom {
        source: "lekka".into(),
        minecraft: "26.3".into(),
    };
    write_json(&r.copy().join(KEPT_FROM), &marker).unwrap();
    let part = r.layout().instances().join(".pgl-keep-lekka-26-3");
    std::fs::create_dir_all(part.join("saves")).unwrap();
    let journal = Journal {
        from: "26.3".into(),
        to: "26.4".into(),
        kept: Vec::new(),
        kept_game: Some(("lekka-26-3".into(), "Lekka (26.3)".into())),
        files: vec![modrinth::RECORD_FILE.into()],
    };
    write_json(&r.inst().join(JOURNAL), &journal).unwrap();
    assert_eq!(recover(r.layout(), "lekka").unwrap(), Some(false));
    assert_eq!(r.mods(), ["AAAAAAAA-a263.jar"]);
    assert_eq!(r.games(), ["lekka"]);
    assert!(!part.exists());
    assert!(!r.inst().join(JOURNAL).exists() && !r.inst().join(WORK).exists());
    assert_eq!(
        recover(r.layout(), "lekka").unwrap(),
        None,
        "nothing more to do"
    );

    // Killed after the commit (the copy whole).
    instance::create(r.layout(), &copy_cfg).unwrap();
    write_json(&r.copy().join(KEPT_FROM), &marker).unwrap();
    write_json(&r.inst().join(JOURNAL), &journal).unwrap();
    std::fs::create_dir_all(r.inst().join(WORK).join("old/mods")).unwrap();
    let mut cfg = r.cfg();
    cfg.minecraft = "26.4".into();
    instance::save(r.layout(), &cfg).unwrap();
    assert_eq!(recover(r.layout(), "lekka").unwrap(), Some(true));
    assert!(!r.inst().join(JOURNAL).exists() && !r.inst().join(WORK).exists());
    assert_eq!(
        r.mods(),
        ["AAAAAAAA-a263.jar"],
        "the live folder is the moved one"
    );
    let note = Moved::load(&r.inst()).unwrap();
    assert_eq!((note.from.as_str(), note.to.as_str()), ("26.3", "26.4"));
    assert_eq!(note.kept_game, journal.kept_game);
    assert_eq!(r.games(), ["lekka", "lekka-26-3"], "the copy stays");
}

/// A game folder nothing can be renamed in (a program holds it, a read-only disk): the undo of a killed move fails.
/// The old files stay where they are, the journal with them, and no later try builds a new move over them; once the
/// folder is free the next start puts everything back.
#[cfg(unix)]
#[tokio::test]
async fn a_move_that_cannot_be_undone_keeps_the_only_copy_and_starts_no_other() {
    use std::os::unix::fs::PermissionsExt;
    if !crate::testing::permissions_enforced() {
        return; // root (CI) writes anyway
    }
    let r = Rig::new().await;
    r.projects(&[]).await;
    r.pack_on_263(&[("AAAAAAAA", "a263")]).await;
    let old = r.inst().join(WORK).join("old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::rename(r.game().join("mods"), old.join("mods")).unwrap();
    // The copy of the old version the killed move had made.
    let copy = r.layout().instance("lekka-26-3").unwrap();
    std::fs::create_dir_all(&copy).unwrap();
    let from = KeptFrom {
        source: "lekka".into(),
        minecraft: "26.3".into(),
    };
    write_json(&copy.join(KEPT_FROM), &from).unwrap();
    let journal = Journal {
        from: "26.3".into(),
        to: "26.4".into(),
        kept: Vec::new(),
        kept_game: Some(("lekka-26-3".into(), "Lekka (26.3)".into())),
        files: vec![modrinth::RECORD_FILE.into()],
    };
    write_json(&r.inst().join(JOURNAL), &journal).unwrap();
    let mode = |m| std::fs::set_permissions(r.game(), std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o555);
    let first = recover(r.layout(), "lekka");
    let mv = r.mv(&[("AAAAAAAA", "a264")], &["AAAAAAAA"], false);
    let second = run(&r.ctx, &r.api, "lekka", &mv, &no_probe).await;
    mode(0o755);
    assert!(
        old.join("mods/AAAAAAAA-a263.jar").is_file(),
        "the only copy of the old mods is gone"
    );
    assert!(r.inst().join(JOURNAL).is_file());
    for e in [first.unwrap_err(), second.unwrap_err()] {
        assert!(
            matches!(&e, Error::HalfMoved { kept } if *kept == old),
            "{e}"
        );
        assert_eq!(e.kind(), ErrorKind::HalfMoved);
    }
    // The folder is free again.
    assert_eq!(recover(r.layout(), "lekka").unwrap(), Some(false));
    assert_eq!(r.mods(), ["AAAAAAAA-a263.jar"]);
    assert!(!r.inst().join(JOURNAL).exists() && !r.inst().join(WORK).exists());
    assert!(copy.is_dir(), "he may have played the copy meanwhile");
}

/// A start of the game never takes a move that is running for one a killed launcher left.
#[tokio::test]
async fn a_running_move_is_not_recovered() {
    let r = Rig::new().await;
    r.projects(&[]).await;
    r.pack_on_263(&[("AAAAAAAA", "a263")]).await;
    std::fs::write(r.inst().join(JOURNAL), b"{}").unwrap();
    let moving = Moving::begin(&r.inst()).unwrap();
    assert_eq!(recover(r.layout(), "lekka").unwrap(), None);
    assert!(r.inst().join(JOURNAL).exists());
    drop(moving);
    assert_eq!(recover(r.layout(), "lekka").unwrap(), Some(false));
}

/// A journal that cannot be read: with nothing moved aside the leftovers go and the game plays; with files aside
/// nothing is deleted and no new move starts.
#[tokio::test]
async fn a_journal_that_cannot_be_read_never_costs_the_old_files() {
    let r = Rig::new().await;
    r.projects(&[]).await;
    r.pack_on_263(&[("AAAAAAAA", "a263")]).await;
    let mv = r.mv(&[("AAAAAAAA", "a264")], &["AAAAAAAA"], false);
    let old = r.inst().join(WORK).join("old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::rename(r.game().join("mods"), old.join("mods")).unwrap();
    std::fs::write(r.inst().join(JOURNAL), b"\0\0\0").unwrap();
    assert!(recover(r.layout(), "lekka").is_err());
    assert!(run(&r.ctx, &r.api, "lekka", &mv, &no_probe).await.is_err());
    assert!(old.join("mods/AAAAAAAA-a263.jar").is_file());
    // Nothing aside: the move had not switched anything.
    std::fs::rename(old.join("mods"), r.game().join("mods")).unwrap();
    assert_eq!(recover(r.layout(), "lekka").unwrap(), Some(false));
    assert!(!r.inst().join(JOURNAL).exists() && !r.inst().join(WORK).exists());
    assert_eq!(r.mods(), ["AAAAAAAA-a263.jar"]);
}
