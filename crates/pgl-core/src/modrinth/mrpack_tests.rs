//! `.mrpack`: reading and checking, install, update, export and the round trip. wiremock only; the index fixture
//! `fixtures/fps.index.json` is a real pack's (FPS Modpack 3.4 for 26.3).

use super::mrpack::{self, ExportInfo, Installed, PackLoader, Side};
use super::*;
use crate::{ClientOpts, Endpoints};
use serde_json::{Value, json};
use sha1::Sha1;
use sha2::{Digest, Sha512};
use std::io::Write;
use std::path::Path;
use std::time::Duration;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

fn sha512(b: &[u8]) -> String {
    hex::encode(Sha512::digest(b))
}

fn sha1(b: &[u8]) -> String {
    hex::encode(Sha1::digest(b))
}

fn api(server: &MockServer) -> Modrinth {
    Modrinth::new(
        &Endpoints::all(&server.uri()),
        ClientOpts { allow_http: true },
    )
    .unwrap()
    .with_retry_base(Duration::from_millis(1))
}

/// A pack zip at `at`: the index and `(name, bytes)` entries (a name ending in `@link` is written as a link).
fn write_pack(at: &Path, index: &Value, entries: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(at).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    z.start_file(mrpack::INDEX, opts).unwrap();
    z.write_all(&serde_json::to_vec(index).unwrap()).unwrap();
    for (name, bytes) in entries {
        match name.strip_suffix("@link") {
            Some(n) => z.add_symlink(n, "/etc/passwd", opts).unwrap(),
            None => {
                z.start_file(*name, opts).unwrap();
                z.write_all(bytes).unwrap();
            }
        }
    }
    z.finish().unwrap();
}

fn file(server: &MockServer, p: &str, body: &[u8], client: &str) -> Value {
    let name = p.rsplit('/').next().unwrap();
    json!({
        "path": p,
        "hashes": {"sha1": sha1(body), "sha512": sha512(body)},
        "env": {"client": client, "server": "required"},
        "downloads": [format!("{}/data/x/{name}", server.uri())],
        "fileSize": body.len()
    })
}

fn index(files: Vec<Value>) -> Value {
    json!({
        "formatVersion": 1, "game": "minecraft", "versionId": "1.0", "name": "Test pack",
        "files": files, "dependencies": {"minecraft": "26.3", "fabric-loader": "0.19.5"}
    })
}

async fn serve(server: &MockServer, name: &str, body: &[u8]) {
    Mock::given(method("GET"))
        .and(path(format!("/data/x/{name}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body.to_vec()))
        .mount(server)
        .await;
}

fn target(dir: &Path, name: &str) -> Target {
    Target::new(dir.join(name), "26.3", true)
}

#[test]
fn paths_outside_the_game_folder_are_refused() {
    for bad in [
        "",
        "../x",
        "mods/../../x",
        "/etc/passwd",
        "\\x",
        "C:/x",
        "c:\\x",
        "a\\b",
        "a//b",
        "./a",
        "a/./b",
        "a/",
    ] {
        assert!(mrpack::safe_path(bad).is_err(), "{bad:?} accepted");
    }
    let long = "a/".repeat(300);
    assert!(mrpack::safe_path(&long).is_err());
    assert_eq!(
        mrpack::safe_path("mods/a b.jar").unwrap(),
        Path::new("mods/a b.jar")
    );
    assert_eq!(
        mrpack::safe_path("config/x/y.json").unwrap(),
        Path::new("config/x/y.json")
    );
}

#[test]
fn a_real_index_reads() {
    let idx: mrpack::Index = serde_json::from_str(include_str!("fixtures/fps.index.json")).unwrap();
    idx.check().unwrap();
    assert_eq!(idx.minecraft(), Some("26.3"));
    assert_eq!(idx.loader(), PackLoader::Fabric("0.19.5".into()));
    assert_eq!(idx.files.len(), 9);
    assert!(idx.files.iter().all(|f| f.for_client()));
    assert_eq!(
        (idx.files.iter())
            .filter(|f| f.env.is_some_and(|e| e.client == Side::Optional))
            .count(),
        1
    );
}

#[test]
fn other_loaders_are_named() {
    let mut i: mrpack::Index = serde_json::from_value(index(vec![])).unwrap();
    i.dependencies.remove("fabric-loader");
    assert_eq!(i.loader(), PackLoader::Vanilla);
    i.dependencies.insert("neoforge".into(), "21.1.1".into());
    assert_eq!(i.loader(), PackLoader::NeoForge("21.1.1".into()));
    // Two loaders at once: not a pack this launcher installs.
    i.dependencies.insert("fabric-loader".into(), "0.16".into());
    assert_eq!(i.loader(), PackLoader::Other("neoforge".into()));
    i.dependencies.remove("fabric-loader");
    i.dependencies.insert("forge".into(), "47.2.0".into());
    // Forge alone: a Forge pack; Forge beside another loader: not one this launcher installs.
    i.dependencies.remove("neoforge");
    assert_eq!(i.loader(), PackLoader::Forge("47.2.0".into()));
    i.dependencies.insert("fabric-loader".into(), "0.16".into());
    assert_eq!(i.loader(), PackLoader::Other("forge".into()));
    i.dependencies.remove("fabric-loader");
    // Quilt beside Forge: two loaders, named by Quilt's key.
    i.dependencies.insert("quilt-loader".into(), "0.29".into());
    assert_eq!(i.loader(), PackLoader::Other("quilt-loader".into()));
    // Quilt alone, or beside Fabric's loader (which Quilt provides): a Quilt pack; beside NeoForge: not one.
    i.dependencies.remove("forge");
    assert_eq!(i.loader(), PackLoader::Quilt("0.29".into()));
    i.dependencies.insert("fabric-loader".into(), "0.16".into());
    assert_eq!(i.loader(), PackLoader::Quilt("0.29".into()));
    i.dependencies.insert("neoforge".into(), "21.1.1".into());
    assert_eq!(i.loader(), PackLoader::Other("quilt-loader".into()));
    i.format_version = 2;
    assert!(i.check().is_err());
}

#[test]
fn hostile_packs_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("p.mrpack");
    let base = index(vec![]);
    // No index at all.
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        z.start_file("overrides/a", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.finish().unwrap();
    }
    assert!(mrpack::open(&p).is_err());
    // An override that climbs out.
    write_pack(&p, &base, &[("overrides/../evil", b"x")]);
    assert!(mrpack::open(&p).is_err());
    write_pack(&p, &base, &[("client-overrides//etc/x", b"x")]);
    assert!(mrpack::open(&p).is_err());
    // A link entry.
    write_pack(&p, &base, &[("overrides/mods/a.jar@link", b"")]);
    assert!(mrpack::open(&p).is_err());
    // An index path that climbs out.
    let mut bad = base.clone();
    bad["files"] = json!([{
        "path": "../../.bashrc", "hashes": {"sha1": "00", "sha512": "a".repeat(128)},
        "downloads": [], "fileSize": 1
    }]);
    write_pack(&p, &bad, &[]);
    assert!(mrpack::open(&p).is_err());
    // A file without a sha512.
    bad["files"] =
        json!([{"path": "mods/a.jar", "hashes": {"sha1": "00"}, "downloads": [], "fileSize": 1}]);
    write_pack(&p, &bad, &[]);
    assert!(mrpack::open(&p).is_err());
    // Client overrides win over overrides; server overrides are not a client's.
    write_pack(
        &p,
        &base,
        &[
            ("overrides/config/a.txt", b"base"),
            ("client-overrides/config/a.txt", b"client"),
            ("server-overrides/config/s.txt", b"server"),
        ],
    );
    let pack = mrpack::open(&p).unwrap();
    assert_eq!(pack.override_count(), 1);
}

#[test]
fn names_windows_cannot_hold_are_refused_on_every_system() {
    for bad in [
        "mods/x.jar:hidden",
        "mods:x/a.jar",
        "CON",
        "config/nul.txt",
        "config/Com1.tar.gz",
        "config/LPT9",
        "config/aux .json",
        "config/CONOUT$",
        "config/com\u{b9}.txt",
        "config/dir./a.txt",
        "config/a.txt.",
        "config/a.txt ",
        "config/a?.txt",
        "config/a*.txt",
        "config/a<b>.txt",
        "config/a|b.txt",
        "config/\"q\".txt",
        "config/a\tb.txt",
    ] {
        assert!(mrpack::safe_path(bad).is_err(), "{bad:?} accepted");
    }
    // Names that only look like those stay.
    for good in [
        "config/console.json",
        "config/nullify.toml",
        "config/com10.txt",
        "config/lpt.txt",
        "config/.hidden",
        "mods/a..b.jar",
        "config/con-fig/a.txt",
    ] {
        assert!(mrpack::safe_path(good).is_ok(), "{good:?} refused");
    }
    // A hostile pack: one such override or index path refuses the whole pack.
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("p.mrpack");
    let base = index(vec![]);
    for entry in [
        "overrides/mods/a.jar:stream",
        "overrides/config/NUL",
        "client-overrides/config/x.json.",
    ] {
        write_pack(&p, &base, &[(entry, b"x")]);
        // Refused whole, naming the entry inside the game folder.
        let rel = entry.split_once('/').unwrap().1;
        assert!(
            matches!(mrpack::open(&p), Err(Error::UnsafeName { name, .. }) if name == rel),
            "{entry}"
        );
    }
    let mut bad = base.clone();
    bad["files"] = json!([{
        "path": "mods/aux.jar", "hashes": {"sha1": "00", "sha512": "a".repeat(128)},
        "downloads": [], "fileSize": 1
    }]);
    write_pack(&p, &bad, &[]);
    assert!(
        matches!(mrpack::open(&p), Err(Error::UnsafeName { name, .. }) if name == "mods/aux.jar")
    );
}

#[test]
fn options_merge_keeps_the_players_other_keys() {
    let player = "version:4000\nkey_key.jump:key.keyboard.space\nrenderDistance:12\n";
    let pack = "renderDistance:8\nmaxFps:260\n";
    assert_eq!(
        mrpack::merge_options(player.as_bytes(), pack.as_bytes()),
        b"version:4000\nkey_key.jump:key.keyboard.space\nrenderDistance:8\nmaxFps:260\n"
    );
    // A line that is not UTF-8 (a legacy code page) stays byte for byte (review-1.0 N1); a pack's key over it too.
    let player = b"lastServer:\xbfwiat\nresourcePacks:[\"file/\xbf.zip\"]\nrenderDistance:12\n";
    assert_eq!(
        mrpack::merge_options(player, b"renderDistance:8\n"),
        b"lastServer:\xbfwiat\nresourcePacks:[\"file/\xbf.zip\"]\nrenderDistance:8\n"
    );
    assert_eq!(mrpack::merge_options(b"", b"lang:pl_pl\n"), b"lang:pl_pl\n");
}

#[tokio::test]
async fn install_downloads_verifies_and_writes_overrides() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let a = b"mod a".to_vec();
    let s = b"server only".to_vec();
    serve(&server, "a.jar", &a).await;
    serve(&server, "s.jar", &s).await;
    let idx = index(vec![
        file(&server, "mods/a.jar", &a, "required"),
        file(&server, "mods/s.jar", &s, "unsupported"),
    ]);
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &idx,
        &[
            ("overrides/config/a.json", b"{}"),
            ("overrides/options.txt", b"renderDistance:8\n"),
            ("overrides/mods/controlify-2.0.jar", b"jar"),
        ],
    );
    let pack = mrpack::open(&p).unwrap();
    assert_eq!(
        pack.controller_mods(),
        vec!["controlify-2.0.jar".to_string()]
    );
    let t = target(dir.path(), "inst");
    std::fs::create_dir_all(&t.game_dir).unwrap();
    std::fs::write(
        t.game_dir.join("options.txt"),
        "lang:pl_pl\nrenderDistance:12\n",
    )
    .unwrap();
    let steps = std::sync::Mutex::new(Vec::new());
    let installed = mrpack::install(&api(&server), &pack, &t, None, &|d, n| {
        steps.lock().unwrap().push((d, n))
    })
    .await
    .unwrap();
    assert_eq!(std::fs::read(t.game_dir.join("mods/a.jar")).unwrap(), a);
    assert!(
        !t.game_dir.join("mods/s.jar").exists(),
        "server-only file installed"
    );
    assert_eq!(
        std::fs::read_to_string(t.game_dir.join("options.txt")).unwrap(),
        "lang:pl_pl\nrenderDistance:8\n"
    );
    assert!(t.game_dir.join("config/a.json").is_file());
    assert_eq!(installed.files.get("mods/a.jar"), Some(&sha512(&a)));
    assert!(installed.files.contains_key("config/a.json"));
    assert_eq!(steps.lock().unwrap().last(), Some(&(2, 2)));
}

#[tokio::test]
async fn a_wrong_hash_or_a_foreign_host_fails() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    serve(&server, "a.jar", b"tampered").await;
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &index(vec![file(&server, "mods/a.jar", b"mod a", "required")]),
        &[],
    );
    let t = target(dir.path(), "inst");
    let pack = mrpack::open(&p).unwrap();
    assert!(
        mrpack::install(&api(&server), &pack, &t, None, &|_, _| {})
            .await
            .is_err()
    );
    assert!(!t.game_dir.join("mods/a.jar").exists());

    let mut f = file(&server, "mods/b.jar", b"b", "required");
    f["downloads"] = json!(["https://example.com/x/b.jar"]);
    write_pack(&p, &index(vec![f]), &[]);
    let pack = mrpack::open(&p).unwrap();
    let e = mrpack::install(&api(&server), &pack, &t, None, &|_, _| {})
        .await
        .unwrap_err();
    assert!(e.to_string().contains("mods/b.jar"), "{e}");
}

/// A file on another host Modrinth's pack format allows (a second mock server stands in for GitHub) is downloaded
/// and sha512-checked like a CDN file; it never becomes a Mody item (no Modrinth project).
#[tokio::test]
async fn a_file_from_an_allowed_pack_host_is_downloaded_and_checked() {
    let server = MockServer::start().await;
    let github = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    serve(&github, "g.jar", b"from github").await;
    serve(&github, "bad.jar", b"tampered").await;
    let hosts = || crate::net::Endpoints::all(&github.uri()).modrinth_file_hosts();
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &index(vec![file(
            &github,
            "mods/g.jar",
            b"from github",
            "required",
        )]),
        &[],
    );
    let t = target(dir.path(), "inst");
    let pack = mrpack::open(&p).unwrap();
    // Without the host on the list the pack is refused by the file's name.
    let e = mrpack::install(&api(&server), &pack, &t, None, &|_, _| {})
        .await
        .unwrap_err();
    assert!(e.to_string().contains("mods/g.jar"), "{e}");
    let api2 = api(&server).with_pack_hosts(hosts()).unwrap();
    let installed = mrpack::install(&api2, &pack, &t, None, &|_, _| {})
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(t.game_dir.join("mods/g.jar")).unwrap(),
        b"from github"
    );
    assert!(installed.projects.is_empty());

    let mut f = file(&github, "mods/bad.jar", b"the real one", "required");
    f["downloads"] = json!([format!("{}/data/x/bad.jar", github.uri())]);
    write_pack(&p, &index(vec![f]), &[]);
    let pack = mrpack::open(&p).unwrap();
    assert!(
        mrpack::install(&api2, &pack, &t, None, &|_, _| {})
            .await
            .is_err()
    );
    assert!(!t.game_dir.join("mods/bad.jar").exists());
}

#[tokio::test]
async fn a_pack_cannot_write_the_launchers_own_files() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("p.mrpack");
    for (i, entry) in [
        "overrides/.pgl-lang",
        "overrides/.PGL-frames-uncapped",
        "client-overrides/config/.pgl-pack-activated",
        "overrides/mods/playergency-pad-0.1.0.jar",
        "overrides/mods/Playergency-Pad-Join-x.jar",
        "overrides/config/.a.txt.pgl-part",
    ]
    .into_iter()
    .enumerate()
    {
        write_pack(&p, &index(vec![]), &[(entry, b"x")]);
        let pack = mrpack::open(&p).unwrap();
        let t = target(dir.path(), &format!("inst{i}"));
        let r = mrpack::install(&api(&server), &pack, &t, None, &|_, _| {}).await;
        assert!(
            r.as_ref()
                .is_err_and(|e| e.to_string().contains("launcher's own")),
            "{entry}: {r:?}"
        );
        let rel = entry.split_once('/').unwrap().1;
        assert!(!t.game_dir.join(rel).exists(), "{entry} written");
    }
    // An index file at our pad jar's name: refused before any download.
    let body = b"not our pad".to_vec();
    let idx = index(vec![file(
        &server,
        "mods/playergency-pad-9.jar",
        &body,
        "required",
    )]);
    write_pack(&p, &idx, &[]);
    let pack = mrpack::open(&p).unwrap();
    let t = target(dir.path(), "inst-index");
    assert!(
        mrpack::install(&api(&server), &pack, &t, None, &|_, _| {})
            .await
            .is_err()
    );
    assert!(!t.game_dir.join("mods/playergency-pad-9.jar").exists());
    // The author's settings stay allowed (installed 1:1).
    write_pack(
        &p,
        &index(vec![]),
        &[
            ("overrides/options.txt", b"renderDistance:8\n"),
            ("overrides/config/iris.properties", b"shaderPack=x.zip\n"),
            ("overrides/mods/playergency-other.jar", b"x"),
        ],
    );
    let pack = mrpack::open(&p).unwrap();
    let t = target(dir.path(), "inst-ok");
    mrpack::install(&api(&server), &pack, &t, None, &|_, _| {})
        .await
        .unwrap();
    assert!(t.game_dir.join("config/iris.properties").is_file());
}

#[cfg(unix)]
#[tokio::test]
async fn nothing_is_written_through_a_link_in_the_game_folder() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let t = target(dir.path(), "inst");
    std::fs::create_dir_all(&t.game_dir).unwrap();
    std::os::unix::fs::symlink(&outside, t.game_dir.join("config")).unwrap();
    let p = dir.path().join("p.mrpack");
    write_pack(&p, &index(vec![]), &[("overrides/config/x.txt", b"x")]);
    let pack = mrpack::open(&p).unwrap();
    assert!(
        mrpack::install(&api(&server), &pack, &t, None, &|_, _| {})
            .await
            .is_err()
    );
    assert!(!outside.join("x.txt").exists());
}

#[tokio::test]
async fn an_update_keeps_worlds_options_and_changed_files() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path(), "inst");
    let g = &t.game_dir;
    std::fs::create_dir_all(g.join("mods")).unwrap();
    std::fs::create_dir_all(g.join("config")).unwrap();
    std::fs::create_dir_all(g.join("saves/w")).unwrap();
    std::fs::write(g.join("mods/old.jar"), b"old").unwrap();
    std::fs::write(g.join("config/changed.json"), b"player").unwrap();
    std::fs::write(g.join("options.txt"), b"renderDistance:20\n").unwrap();
    std::fs::write(g.join("saves/w/level.dat"), b"world").unwrap();
    // The player's shader choice (made in the launcher; the old version shipped no Iris settings).
    std::fs::write(
        g.join("config/iris.properties"),
        b"enableShaders=false\nshaderPack=Mine.zip\n",
    )
    .unwrap();
    let old = Installed {
        format: 1,
        source: Default::default(),
        name: "Test pack".into(),
        project_id: Some("P".into()),
        version_id: Some("V1".into()),
        version_number: "0.9".into(),
        files: [
            ("mods/old.jar".to_string(), sha512(b"old")),
            ("config/changed.json".to_string(), sha512(b"pack")),
        ]
        .into(),
        projects: Default::default(),
    };
    let new = b"new".to_vec();
    serve(&server, "new.jar", &new).await;
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &index(vec![file(&server, "mods/new.jar", &new, "required")]),
        &[
            ("overrides/options.txt", b"renderDistance:2\n"),
            ("overrides/saves/w/level.dat", b"pack world"),
            ("overrides/config/new.json", b"{}"),
            // The new version ships Iris's and Oculus's settings: the game has Iris's (kept), not Oculus's (written).
            (
                "overrides/config/iris.properties",
                b"enableShaders=true\nshaderPack=Pack.zip\n",
            ),
            (
                "overrides/config/oculus.properties",
                b"shaderPack=Pack.zip\n",
            ),
        ],
    );
    let pack = mrpack::open(&p).unwrap();
    let got = mrpack::install(&api(&server), &pack, &t, Some(&old), &|_, _| {})
        .await
        .unwrap();
    assert!(
        !g.join("mods/old.jar").exists(),
        "the old version's file stays"
    );
    assert!(g.join("mods/new.jar").is_file());
    assert_eq!(
        std::fs::read(g.join("config/changed.json")).unwrap(),
        b"player"
    );
    assert_eq!(
        std::fs::read(g.join("options.txt")).unwrap(),
        b"renderDistance:20\n"
    );
    assert_eq!(
        std::fs::read(g.join("saves/w/level.dat")).unwrap(),
        b"world"
    );
    assert!(g.join("config/new.json").is_file());
    assert!(!got.files.contains_key("options.txt"));
    assert_eq!(
        std::fs::read(g.join("config/iris.properties")).unwrap(),
        b"enableShaders=false\nshaderPack=Mine.zip\n"
    );
    assert_eq!(
        std::fs::read(g.join("config/oculus.properties")).unwrap(),
        b"shaderPack=Pack.zip\n"
    );
}

fn version_json(server: &MockServer, project: &str, id: &str, name: &str, body: &[u8]) -> Value {
    json!({
        "id": id, "project_id": project, "name": id, "version_number": "1.0",
        "version_type": "release", "date_published": "2026-11-01T00:00:00Z",
        "game_versions": ["26.3"], "loaders": ["fabric"], "environment": "client_only",
        "files": [{
            "hashes": {"sha512": sha512(body), "sha1": sha1(body)},
            "url": format!("{}/data/x/{name}", server.uri()),
            "filename": name, "primary": true, "size": body.len()
        }],
        "dependencies": []
    })
}

#[cfg(unix)]
/// Export → a pack with Modrinth's files as downloads and the rest as overrides, never logs, the launcher's
/// files, the pad jar, disabled files or (unasked) worlds; that pack installed into a new game gives the same tree.
#[tokio::test]
async fn export_then_install_gives_the_same_game() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path(), "inst");
    let g = &t.game_dir;
    let known = b"known mod".to_vec();
    let local = b"hand placed".to_vec();
    for d in [
        "mods",
        "config/sub",
        "logs",
        "saves/w",
        "crash-reports",
        "resourcepacks",
    ] {
        std::fs::create_dir_all(g.join(d)).unwrap();
    }
    std::fs::write(g.join("mods/known.jar"), &known).unwrap();
    std::fs::write(g.join("mods/local.jar"), &local).unwrap();
    std::fs::write(g.join("mods/off.jar.disabled"), b"off").unwrap();
    std::fs::write(g.join(format!("mods/{}1.jar", crate::pad::PREFIX)), b"pad").unwrap();
    std::fs::write(g.join("config/sub/a.toml"), b"a=1").unwrap();
    std::fs::write(g.join("options.txt"), b"renderDistance:9\n").unwrap();
    std::fs::write(g.join("logs/latest.log"), b"accessToken=planted-secret").unwrap();
    std::fs::write(g.join("crash-reports/c.txt"), b"planted-secret").unwrap();
    std::fs::write(g.join("saves/w/level.dat"), b"world").unwrap();
    std::fs::write(g.join("launcher_accounts.json"), b"planted-secret").unwrap();
    std::fs::write(t.dir.join("pgl-content.json"), b"{}").unwrap();
    std::fs::write(g.join("hs_err_pid1.log"), b"planted-secret").unwrap();
    std::os::unix::fs::symlink("/etc", g.join("config/link")).unwrap();
    // Names a Linux folder holds but Windows cannot (an install anywhere refuses them) and the launcher's own
    // marker: left out, so the export installs on every system.
    for f in [
        "config/a:b.toml",
        "config/nul.txt",
        "config/Com1.tar.gz",
        "config/trail.",
        "config/sp ace ",
        "config/q?.json",
        ".pgl-lang",
    ] {
        std::fs::write(g.join(f), b"x").unwrap();
    }

    Mock::given(method("POST"))
        .and(path("/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            sha512(&known): version_json(&server, "PK", "VK", "known.jar", &known)
        })))
        .mount(&server)
        .await;
    serve(&server, "known.jar", &known).await;

    let out = dir.path().join("out/Game.mrpack");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    let info = ExportInfo {
        name: "Moja gra".into(),
        version: "1".into(),
        minecraft: "26.3".into(),
        fabric_loader: Some("0.19.5".into()),
        neoforge: None,
        forge: None,
        worlds: false,
    };
    let done = mrpack::export(&api(&server), &t, &info, &out)
        .await
        .unwrap();
    assert_eq!(done.downloads, 1);

    // Nothing planted got in.
    let bytes = std::fs::read(&out).unwrap();
    assert!(!bytes.windows(14).any(|w| w == b"planted-secret"));
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut names: Vec<String> = (0..z.len())
        .map(|i| z.by_index(i).unwrap().name().unwrap().to_string())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "modrinth.index.json",
            "overrides/config/sub/a.toml",
            "overrides/mods/local.jar",
            "overrides/options.txt",
        ]
    );
    let pack = mrpack::open(&out).unwrap();
    assert_eq!(pack.index.name, "Moja gra");
    assert_eq!(pack.index.files[0].path, "mods/known.jar");
    assert_eq!(pack.index.files[0].env.unwrap().server, Side::Unsupported);
    assert_eq!(pack.index.loader(), PackLoader::Fabric("0.19.5".into()));

    // The round trip.
    let t2 = target(dir.path(), "copy");
    mrpack::install(&api(&server), &pack, &t2, None, &|_, _| {})
        .await
        .unwrap();
    for f in [
        "mods/known.jar",
        "mods/local.jar",
        "config/sub/a.toml",
        "options.txt",
    ] {
        assert_eq!(
            std::fs::read(g.join(f)).unwrap(),
            std::fs::read(t2.game_dir.join(f)).unwrap(),
            "{f}"
        );
    }

    // A NeoForge game names NeoForge (Modrinth's `neoforge` key), never Fabric's loader.
    let neo = ExportInfo {
        fabric_loader: None,
        neoforge: Some("26.3.0.119".into()),
        ..info.clone()
    };
    mrpack::export(&api(&server), &t, &neo, &out).await.unwrap();
    assert_eq!(
        mrpack::open(&out).unwrap().index.loader(),
        PackLoader::NeoForge("26.3.0.119".into())
    );
    // A Forge game names Forge by its build number (Modrinth's `forge` key), not the maven version.
    let forge = ExportInfo {
        minecraft: "1.20.1".into(),
        fabric_loader: None,
        forge: Some("1.20.1-47.4.28".into()),
        ..info.clone()
    };
    mrpack::export(&api(&server), &t, &forge, &out)
        .await
        .unwrap();
    assert_eq!(
        mrpack::open(&out).unwrap().index.loader(),
        PackLoader::Forge("47.4.28".into())
    );
    // A Quilt game (Quilt's version in `fabric_loader`) names Quilt's loader, never Fabric's.
    let quilt_t = Target {
        quilt: true,
        ..t.clone()
    };
    mrpack::export(&api(&server), &quilt_t, &info, &out)
        .await
        .unwrap();
    assert_eq!(
        mrpack::open(&out).unwrap().index.loader(),
        PackLoader::Quilt("0.19.5".into())
    );
    // Worlds only when asked.
    let info = ExportInfo {
        worlds: true,
        ..info
    };
    mrpack::export(&api(&server), &t, &info, &out)
        .await
        .unwrap();
    let pack = mrpack::open(&out).unwrap();
    assert_eq!(pack.override_count(), 4);
}

#[tokio::test]
async fn adopt_names_the_packs_modrinth_files() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path(), "inst");
    std::fs::create_dir_all(t.game_dir.join("mods")).unwrap();
    let known = b"known mod".to_vec();
    std::fs::write(t.game_dir.join("mods/known.jar"), &known).unwrap();
    std::fs::write(t.game_dir.join("mods/local.jar"), b"local").unwrap();
    Mock::given(method("POST"))
        .and(path("/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            sha512(&known): version_json(&server, "PK", "VK", "known.jar", &known)
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/projects"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "id": "PK", "slug": "known", "title": "Known", "project_type": "mod",
            "icon_url": null, "downloads": 1
        }])))
        .mount(&server)
        .await;
    assert_eq!(mrpack::adopt(&api(&server), &t).await.unwrap(), 1);
    let scan = content::scan(&t).unwrap();
    let named: Vec<_> = (scan.entries.iter())
        .filter_map(|e| e.item.as_ref().map(|i| i.title.clone()))
        .collect();
    assert_eq!(named, ["Known"]);
    assert_eq!(scan.entries.iter().filter(|e| e.is_local()).count(), 1);
}

#[tokio::test]
async fn modpack_search_and_project_read_recorded_answers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(include_str!("fixtures/mrpack_search.json")),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/project/fps"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(include_str!("fixtures/mrpack_project.json")),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/project/nJ2Rn3SV/version"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(include_str!("fixtures/mrpack_versions.json")),
        )
        .mount(&server)
        .await;
    let api = api(&server);
    let page = api
        .search_modpacks("", Some("26.3"), false, 0, 20)
        .await
        .unwrap();
    assert_eq!(page.hits.len(), 3);
    assert!(page.hits[0].categories.contains(&"fabric".to_string()));
    assert!(!page.hits[2].categories.contains(&"fabric".to_string()));
    let p = api.project("fps").await.unwrap().unwrap();
    assert_eq!(p.title, "FPS Modpack");
    assert!(p.picture().is_some());
    let v = api.all_versions("nJ2Rn3SV").await.unwrap().unwrap();
    assert_eq!(v[0].version_number, "3.4");
    assert!(v[0].files[0].filename.ends_with(".mrpack"));
}

/// An update keeps a file the player changed even when the new version ships it again, and a mod he switched off
/// stays off in its new version (another file name, the same Modrinth project).
#[tokio::test]
async fn an_update_keeps_changed_files_and_switched_off_mods() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path(), "inst");
    let g = &t.game_dir;
    std::fs::create_dir_all(g.join("mods")).unwrap();
    std::fs::create_dir_all(g.join("config")).unwrap();
    std::fs::write(g.join("config/x.json"), b"player").unwrap();
    std::fs::write(g.join("mods/zoom-1.jar.disabled"), b"zoom 1").unwrap();
    let old = Installed {
        format: 1,
        source: Default::default(),
        name: "Test pack".into(),
        project_id: Some("P".into()),
        version_id: Some("V1".into()),
        version_number: "1".into(),
        files: [
            ("config/x.json".to_string(), sha512(b"pack 1")),
            ("mods/zoom-1.jar".to_string(), sha512(b"zoom 1")),
        ]
        .into(),
        projects: [("mods/zoom-1.jar".to_string(), "ZOOM".to_string())].into(),
    };
    let zoom2 = b"zoom 2".to_vec();
    Mock::given(method("GET"))
        .and(path("/data/ZOOM/versions/v2/zoom-2.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(zoom2.clone()))
        .mount(&server)
        .await;
    let mut f = file(&server, "mods/zoom-2.jar", &zoom2, "required");
    f["downloads"] = json!([format!("{}/data/ZOOM/versions/v2/zoom-2.jar", server.uri())]);
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &index(vec![f]),
        &[("overrides/config/x.json", b"pack 2")],
    );
    let pack = mrpack::open(&p).unwrap();
    let got = mrpack::install(&api(&server), &pack, &t, Some(&old), &|_, _| {})
        .await
        .unwrap();
    assert_eq!(std::fs::read(g.join("config/x.json")).unwrap(), b"player");
    assert_eq!(
        got.files.get("config/x.json"),
        Some(&sha512(b"pack 1")),
        "still the player's"
    );
    assert!(
        g.join("mods/zoom-2.jar.disabled").is_file(),
        "the new version stays off"
    );
    assert!(!g.join("mods/zoom-2.jar").exists());
    assert!(
        !g.join("mods/zoom-1.jar.disabled").exists(),
        "the old one goes"
    );
    assert_eq!(
        got.projects.get("mods/zoom-2.jar").map(String::as_str),
        Some("ZOOM")
    );
}

/// A game imported from Prism with a Modrinth pack's ids is recorded with that version's files that are in it
/// unchanged (downloads and overrides), so its update replaces them.
#[test]
fn an_imported_packs_files_are_recorded_by_hash() {
    let dir = tempfile::tempdir().unwrap();
    let server_uri = "https://cdn.modrinth.com";
    let a = b"mod a".to_vec();
    let idx = json!({
        "formatVersion": 1, "game": "minecraft", "versionId": "2", "name": "P",
        "dependencies": {"minecraft": "26.3", "fabric-loader": "0.20.1"},
        "files": [
            {"path": "mods/a.jar", "hashes": {"sha1": sha1(&a), "sha512": sha512(&a)},
             "downloads": [format!("{server_uri}/data/A/versions/1/a.jar")], "fileSize": a.len()},
            {"path": "mods/b.jar", "hashes": {"sha1": "00", "sha512": sha512(b"b")},
             "downloads": [format!("{server_uri}/data/B/versions/1/b.jar")], "fileSize": 1}
        ]
    });
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &idx,
        &[
            ("overrides/config/c.txt", b"c"),
            ("overrides/config/d.txt", b"d"),
        ],
    );
    let g = dir.path().join("game");
    std::fs::create_dir_all(g.join("mods")).unwrap();
    std::fs::create_dir_all(g.join("config")).unwrap();
    std::fs::write(g.join("mods/a.jar"), &a).unwrap();
    std::fs::write(g.join("mods/b.jar"), b"changed").unwrap();
    std::fs::write(g.join("config/c.txt"), b"c").unwrap();
    let pack = mrpack::open(&p).unwrap();
    let rec = mrpack::recorded(&pack, &g).unwrap();
    assert_eq!(
        rec.keys().cloned().collect::<Vec<_>>(),
        ["config/c.txt", "mods/a.jar"]
    );
}

/// The bytes `from` in the file at `at` replaced by `to` (the same length): a stored entry damaged after it was packed.
fn damage(at: &Path, from: &[u8], to: &[u8]) {
    assert_eq!(from.len(), to.len());
    let mut b = std::fs::read(at).unwrap();
    let i = (b.windows(from.len()).position(|w| w == from)).unwrap();
    b[i..i + from.len()].copy_from_slice(to);
    std::fs::write(at, b).unwrap();
}

/// A pack at `at` whose entries are stored, not deflated, so [`damage`] finds their bytes.
fn write_stored(at: &Path, entries: &[(&str, &[u8])]) {
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut z = zip::ZipWriter::new(std::fs::File::create(at).unwrap());
    for (name, bytes) in entries {
        z.start_file(*name, opts).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
}

/// An override whose bytes are not the ones its CRC-32 names (a damaged zip) fails the install; the damaged file is
/// never put into the game nor recorded. The same for one shorter than the size its header names.
#[tokio::test]
async fn a_damaged_override_fails_the_install() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("p.mrpack");
    let idx = serde_json::to_vec(&index(vec![])).unwrap();
    let body = b"the author's settings";
    let entries: [(&str, &[u8]); 2] = [(mrpack::INDEX, &idx), ("overrides/config/a.txt", body)];
    write_stored(&p, &entries);
    damage(&p, body, b"the author's sett!ngs");
    let t = target(dir.path(), "crc");
    let pack = mrpack::open(&p).unwrap();
    let r = mrpack::install(&api(&server), &pack, &t, None, &|_, _| {}).await;
    assert!(r.is_err(), "{r:?}");
    assert!(!t.game_dir.join("config/a.txt").exists());
    // `recorded` (an imported game) leaves a damaged entry out, whatever is on the disk.
    std::fs::create_dir_all(t.game_dir.join("config")).unwrap();
    std::fs::write(t.game_dir.join("config/a.txt"), b"the author's sett!ngs").unwrap();
    assert!(mrpack::recorded(&pack, &t.game_dir).unwrap().is_empty());

    // The central directory says one byte more than the entry holds.
    write_stored(&p, &entries);
    let mut b = std::fs::read(&p).unwrap();
    let central = b.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
    b[central + 24..central + 28].copy_from_slice(&(body.len() as u32 + 1).to_le_bytes());
    std::fs::write(&p, b).unwrap();
    let t = target(dir.path(), "short");
    let r = match mrpack::open(&p) {
        Ok(pack) => mrpack::install(&api(&server), &pack, &t, None, &|_, _| {})
            .await
            .map(|_| ()),
        Err(e) => Err(e),
    };
    assert!(r.is_err());
    assert!(!t.game_dir.join("config/a.txt").exists());
}

/// The record of the pack's version 1 with `files` (path, what version 1 put there).
fn version_1(files: &[(&str, &[u8])]) -> Installed {
    Installed {
        format: 1,
        source: Default::default(),
        name: "Test pack".into(),
        project_id: Some("P".into()),
        version_id: Some("V1".into()),
        version_number: "1".into(),
        files: (files.iter())
            .map(|(p, b)| (p.to_string(), sha512(b)))
            .collect(),
        projects: Default::default(),
    }
}

/// An update that stopped half way (a download that failed, a killed launcher) left files of the new version beside
/// the old record. The next try takes them for the pack's own, not for the player's changes: they are recorded as the
/// new version's, so the version after it replaces them. A file the player really changed stays his.
#[tokio::test]
async fn an_update_tried_again_owns_what_the_first_try_wrote() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path(), "inst");
    let g = &t.game_dir;
    std::fs::create_dir_all(g.join("mods")).unwrap();
    std::fs::create_dir_all(g.join("config")).unwrap();
    // What the first try wrote: an override and a download (the same file name in both versions).
    std::fs::write(g.join("config/a.json"), b"pack 2").unwrap();
    std::fs::write(g.join("mods/m.jar"), b"mod 2").unwrap();
    std::fs::write(g.join("config/mine.json"), b"player").unwrap();
    let old = version_1(&[
        ("config/a.json", b"pack 1"),
        ("config/mine.json", b"pack 1"),
        ("mods/m.jar", b"mod 1"),
    ]);
    serve(&server, "m.jar", b"mod 2").await;
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &index(vec![file(&server, "mods/m.jar", b"mod 2", "required")]),
        &[
            ("overrides/config/a.json", b"pack 2"),
            ("overrides/config/mine.json", b"pack 2"),
        ],
    );
    let two = mrpack::install(
        &api(&server),
        &mrpack::open(&p).unwrap(),
        &t,
        Some(&old),
        &|_, _| {},
    )
    .await
    .unwrap();
    assert_eq!(two.files.get("config/a.json"), Some(&sha512(b"pack 2")));
    assert_eq!(two.files.get("mods/m.jar"), Some(&sha512(b"mod 2")));
    assert_eq!(two.files.get("config/mine.json"), Some(&sha512(b"pack 1")));
    // Version 3 replaces the pack's own and keeps the player's.
    write_pack(
        &p,
        &index(vec![]),
        &[
            ("overrides/config/a.json", b"pack 3"),
            ("overrides/config/mine.json", b"pack 3"),
        ],
    );
    mrpack::install(
        &api(&server),
        &mrpack::open(&p).unwrap(),
        &t,
        Some(&two),
        &|_, _| {},
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(g.join("config/a.json")).unwrap(), b"pack 3");
    assert_eq!(
        std::fs::read(g.join("config/mine.json")).unwrap(),
        b"player"
    );
    assert!(!g.join("mods/m.jar").exists(), "version 3 has no such mod");
}

/// Names an update must keep are kept in any case: on Windows `Options.txt` is the player's `options.txt`.
#[tokio::test]
async fn an_update_keeps_the_players_files_whatever_the_packs_case() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path(), "inst");
    let g = &t.game_dir;
    std::fs::create_dir_all(g).unwrap();
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &index(vec![file(&server, "Servers.dat", b"theirs", "required")]),
        &[
            ("overrides/Options.txt", b"renderDistance:2\n"),
            ("overrides/Saves/w/level.dat", b"pack world"),
        ],
    );
    let old = version_1(&[]);
    let got = mrpack::install(
        &api(&server),
        &mrpack::open(&p).unwrap(),
        &t,
        Some(&old),
        &|_, _| {},
    )
    .await
    .unwrap();
    assert!(got.files.is_empty(), "{:?}", got.files);
    for n in ["Options.txt", "Servers.dat", "Saves"] {
        assert!(!g.join(n).exists(), "{n}");
    }
}

/// On Windows the file the player changed, and the one the new version ships under a name that differs only in case,
/// are one file: the player's stays; a pack that only changed a name's case keeps its file.
#[cfg(windows)]
#[tokio::test]
async fn names_that_differ_in_case_are_one_file_on_windows() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path(), "inst");
    let g = &t.game_dir;
    std::fs::create_dir_all(g.join("config")).unwrap();
    std::fs::write(g.join("config/Mine.json"), b"player").unwrap();
    std::fs::write(g.join("config/Same.json"), b"same").unwrap();
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &index(vec![]),
        &[
            ("overrides/config/mine.json", b"pack 2"),
            ("overrides/config/same.json", b"same"),
        ],
    );
    let old = version_1(&[
        ("config/Mine.json", b"pack 1"),
        ("config/Same.json", b"same"),
    ]);
    mrpack::install(
        &api(&server),
        &mrpack::open(&p).unwrap(),
        &t,
        Some(&old),
        &|_, _| {},
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(g.join("config/Mine.json")).unwrap(),
        b"player"
    );
    assert_eq!(std::fs::read(g.join("config/Same.json")).unwrap(), b"same");
}

/// A shader loader's settings the pack shipped and the player never touched stay where they are when the new version
/// ships them again: never written over, never removed as stale.
#[tokio::test]
async fn an_update_keeps_the_shader_settings_the_pack_shipped() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path(), "inst");
    let g = &t.game_dir;
    std::fs::create_dir_all(g.join("config")).unwrap();
    std::fs::write(g.join("config/iris.properties"), b"shaderPack=One.zip\n").unwrap();
    let p = dir.path().join("p.mrpack");
    write_pack(
        &p,
        &index(vec![]),
        &[("overrides/config/iris.properties", b"shaderPack=Two.zip\n")],
    );
    let old = version_1(&[("config/iris.properties", b"shaderPack=One.zip\n")]);
    mrpack::install(
        &api(&server),
        &mrpack::open(&p).unwrap(),
        &t,
        Some(&old),
        &|_, _| {},
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(g.join("config/iris.properties")).unwrap(),
        b"shaderPack=One.zip\n"
    );
}
