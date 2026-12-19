//! ATLauncher: the plan's rules (what is fetched, what the player fetches, what is refused) and an install against
//! wiremock. The `Configs.json` shapes are ATLauncher's (All The Fabric 5 v5.11.0 and Pixelmon's),
//! cut to the fields read here.

use super::*;
use crate::modrinth::Target;
use serde_json::{Value, json};
use std::io::Write;
use std::time::Duration;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

fn md5(b: &[u8]) -> String {
    Hash::Md5(String::new()).digest(b)
}

fn sha1(b: &[u8]) -> String {
    Hash::Sha1(String::new()).digest(b)
}

fn m(name: &str, body: &[u8], download: &str, kind: &str) -> Value {
    json!({
        "name": name, "version": "1", "url": format!("packs/Tiny/files/{name}.jar"), "file": format!("{name}.jar"),
        "download": download, "md5": md5(body), "filesize": body.len(), "type": kind,
        "client": true, "optional": false, "recommended": true, "selected": false,
        "website": format!("https://www.curseforge.com/minecraft/mc-mods/{name}"), "authors": ["Someone"]
    })
}

fn configs(mods: Vec<Value>, zip: Option<&[u8]>) -> Configs {
    serde_json::from_value(json!({
        "version": "1.0.0", "minecraft": "1.20.1", "noConfigs": zip.is_none(), "caseAllFiles": "lower",
        "loader": {"type": "fabric", "choose": false,
                   "metadata": {"minecraft": "1.20.1", "loader": "0.16.7", "yarn": "1.20.1+build.10"}},
        "mods": mods,
        "configs": zip.map(|z| json!({"filesize": z.len(), "sha1": sha1(z)}))
    }))
    .unwrap()
}

fn api(server: &MockServer) -> AtLauncher {
    AtLauncher::new(
        &Endpoints::all(&server.uri()),
        ClientOpts { allow_http: true },
    )
    .unwrap()
    .with_retry_base(Duration::from_millis(1))
}

#[test]
fn a_plan_fetches_server_mods_from_atlaunchers_host_and_leaves_browser_ones_to_the_player() {
    let mut opt = m("Extra", b"x", "server", "mods");
    opt["optional"] = json!(true);
    opt["recommended"] = json!(false);
    let mut server_only = m("ServerThing", b"s", "server", "mods");
    server_only["client"] = json!(false);
    let mut upper = m("Shiny", b"sh", "server", "shaderpack");
    upper["file"] = json!("Shiny-PACK.zip");
    let c = configs(
        vec![
            m("Sodium", b"sodium", "server", "mods"),
            m("Faithful", b"rp", "server", "resourcepack"),
            upper,
            m("Hand", b"hand", "browser", "mods"),
            opt,
            server_only,
        ],
        None,
    );
    let p = plan("https://download.nodecdn.net/containers/atl", &c).unwrap();
    assert_eq!(p.loader, PackLoader::Fabric("0.16.7".into()));
    let paths: Vec<&str> = p.files.iter().map(|f| f.path.as_str()).collect();
    // caseAllFiles: lower.
    assert_eq!(
        paths,
        [
            "mods/sodium.jar",
            "resourcepacks/faithful.jar",
            "shaderpacks/shiny-pack.zip"
        ]
    );
    assert_eq!(
        p.files[0].from,
        From::Url("https://download.nodecdn.net/containers/atl/packs/Tiny/files/Sodium.jar".into())
    );
    assert_eq!(p.files[0].hash, Hash::Md5(md5(b"sodium")));
    assert_eq!(p.manual.len(), 1);
    assert_eq!(p.manual[0].path, "mods/hand.jar");
    assert_eq!(
        p.manual[0].page,
        "https://www.curseforge.com/minecraft/mc-mods/Hand"
    );
}

#[test]
fn a_plan_refuses_what_it_cannot_install_by_name() {
    let refuse = |c: Configs| plan("https://h/atl", &c).unwrap_err().to_string();
    // A jar mod and a coremod: named.
    let e = refuse(configs(
        vec![
            m("Jarry", b"j", "server", "jar"),
            m("Core", b"c", "server", "coremods"),
        ],
        None,
    ));
    assert!(
        e.contains("Jarry (jar)") && e.contains("Core (coremods)"),
        "{e}"
    );
    // An old pack: Forge as a mod entry, no loader.
    let mut c = configs(vec![m("Forge", b"f", "server", "forge")], None);
    c.loader = None;
    assert!(refuse(c).contains("Forge as a mod"));
    // No MD5: never installed unchecked.
    let mut no = m("NoHash", b"n", "server", "mods");
    no["md5"] = json!("");
    assert!(refuse(configs(vec![no], None)).contains("no MD5"));
    // A server download that names another host, or a file name with a path.
    let mut far = m("Far", b"f", "server", "mods");
    far["url"] = json!("https://evil.example/x.jar");
    assert!(refuse(configs(vec![far], None)).contains("not on ATLauncher's file host"));
    let mut up = m("Up", b"u", "server", "mods");
    up["file"] = json!("../../up.jar");
    assert!(refuse(configs(vec![up], None)).contains("path"));
}

#[test]
fn neoforge_and_forge_packs_name_their_version() {
    let mut c = configs(vec![], None);
    c.loader = Some(LoaderSpec {
        kind: "neoforge".into(),
        metadata: LoaderMeta {
            loader: Some(String::new()),
            version: Some("21.1.83".into()),
        },
    });
    assert_eq!(
        plan("https://h/atl", &c).unwrap().loader,
        PackLoader::NeoForge("21.1.83".into())
    );
    c.loader.as_mut().unwrap().kind = "forge".into();
    assert_eq!(
        plan("https://h/atl", &c).unwrap().loader,
        PackLoader::Forge("21.1.83".into())
    );
}

#[test]
fn search_matches_every_word_of_the_name() {
    let p = |n: &str| PackSummary {
        id: 1,
        name: n.into(),
        safe_name: n.replace(' ', ""),
        kind: "public".into(),
    };
    let list = vec![p("All The Fabric 5"), p("SkyFactory"), p("Fabric Lite")];
    let names: Vec<&str> = search(&list, "fabric ALL")
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["All The Fabric 5"]);
    assert_eq!(search(&list, "").len(), 3);
}

fn configs_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        z.start_file(*name, opts).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

async fn serve(server: &MockServer, at: &str, body: Vec<u8>) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_pack_installs_from_atlaunchers_host_with_the_players_own_copy_and_its_configs() {
    let server = MockServer::start().await;
    let zip = configs_zip(&[
        ("config/sodium.json", b"{}"),
        ("options.txt", b"gamma:1.0\n"),
    ]);
    let c = configs(
        vec![
            m("Sodium", b"sodium jar", "server", "mods"),
            m("Hand", b"hand jar", "browser", "mods"),
        ],
        Some(&zip),
    );
    serve(
        &server,
        "/packs/Tiny/files/Sodium.jar",
        b"sodium jar".to_vec(),
    )
    .await;
    serve(
        &server,
        "/packs/Tiny/versions/1.0.0/Configs.zip",
        zip.clone(),
    )
    .await;
    let api = api(&server);
    let p = api.plan(&c).unwrap();
    let d = tempfile::tempdir().unwrap();
    let t = Target::new(d.path().join("game1"), "1.20.1", true);
    std::fs::create_dir_all(&t.game_dir).unwrap();
    std::fs::write(t.game_dir.join("options.txt"), "fov:0.5\ngamma:0.2\n").unwrap();
    let downloads = d.path().join("Downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::write(downloads.join("Hand (1).jar"), b"hand jar").unwrap();
    let found: Vec<_> = crate::manual::find(&p.manual, std::slice::from_ref(&downloads))
        .into_iter()
        .map(Option::unwrap)
        .collect();
    let got = api
        .install("Tiny", &c, &p, &found, &t, None, &t.dir, &|_, _| {})
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(t.game_dir.join("mods/sodium.jar")).unwrap(),
        b"sodium jar"
    );
    assert_eq!(
        std::fs::read(t.game_dir.join("mods/hand.jar")).unwrap(),
        b"hand jar"
    );
    assert_eq!(
        std::fs::read(t.game_dir.join("config/sodium.json")).unwrap(),
        b"{}"
    );
    // The pack's options merged into the player's (the pack's keys win).
    assert_eq!(
        std::fs::read_to_string(t.game_dir.join("options.txt")).unwrap(),
        "fov:0.5\ngamma:1.0\n"
    );
    assert_eq!(got.source, Source::AtLauncher);
    assert_eq!(got.project_id.as_deref(), Some("Tiny"));
    assert_eq!(got.version_id.as_deref(), Some("1.0.0"));
    // Every file recorded by its sha512, as a Modrinth pack's are.
    assert_eq!(
        got.files.get("mods/sodium.jar"),
        Some(&crate::modrinth::content::sha512_file(&t.game_dir.join("mods/sodium.jar")).unwrap())
    );
    assert!(got.files.contains_key("mods/hand.jar"));
    // No configs zip left behind.
    assert!(
        !std::fs::read_dir(&t.dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains("atl-configs"))
    );
}

#[tokio::test]
async fn a_wrong_md5_fails_the_install_and_a_player_file_that_changed_is_refused() {
    let server = MockServer::start().await;
    let c = configs(vec![m("Sodium", b"sodium jar", "server", "mods")], None);
    serve(
        &server,
        "/packs/Tiny/files/Sodium.jar",
        b"tampered".to_vec(),
    )
    .await;
    let api = api(&server);
    let p = api.plan(&c).unwrap();
    let d = tempfile::tempdir().unwrap();
    let t = Target::new(d.path().join("g"), "1.20.1", true);
    let e = api
        .install("Tiny", &c, &p, &[], &t, None, &t.dir, &|_, _| {})
        .await
        .unwrap_err();
    assert!(!t.game_dir.join("mods/sodium.jar").exists(), "{e}");

    // A manual file swapped after it was found: checked again at the copy.
    let c = configs(vec![m("Hand", b"hand jar", "browser", "mods")], None);
    let p = api.plan(&c).unwrap();
    let mine = d.path().join("hand.jar");
    std::fs::write(&mine, b"other bytes").unwrap();
    let e = api
        .install("Tiny", &c, &p, &[mine], &t, None, &t.dir, &|_, _| {})
        .await
        .unwrap_err();
    assert!(e.to_string().contains("hash differs"), "{e}");
}

#[tokio::test]
async fn the_list_and_a_pack_come_from_the_api_and_a_429_is_an_error_not_a_hang() {
    let server = MockServer::start().await;
    let body = json!({"error": false, "code": 200, "message": null, "data": [
        {"id": 1, "name": "MoonQuest", "safeName": "MoonQuest", "type": "public", "__LINK": "x"},
        {"id": 2, "name": "Hidden", "safeName": "Hidden", "type": "semipublic", "__LINK": "x"}
    ]});
    serve(&server, "/packs/simple", serde_json::to_vec(&body).unwrap()).await;
    let pack = json!({"error": false, "code": 200, "message": null, "data": {
        "id": 598, "name": "All The Fabric 5", "safeName": "AllTheFabric5", "type": "public",
        "description": "d", "websiteURL": "https://www.ampznetwork.com", "supportURL": "https://github.com/x",
        "versions": [{"version": "v5.11.0", "minecraft": "1.20.1", "published": 1730036692, "__LINK": "x"}]}});
    serve(
        &server,
        "/pack/AllTheFabric5",
        serde_json::to_vec(&pack).unwrap(),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/pack/Busy"))
        .respond_with(ResponseTemplate::new(429).set_body_string(
            r#"{"error":true,"code":429,"message":"Too Many Requests","data":null}"#,
        ))
        .mount(&server)
        .await;
    let api = api(&server);
    let list = api.packs().await.unwrap();
    assert_eq!(list.len(), 1);
    let p = api.pack("AllTheFabric5").await.unwrap().unwrap();
    assert_eq!(p.versions[0].minecraft, "1.20.1");
    assert_eq!(
        p.website_url.as_deref(),
        Some("https://www.ampznetwork.com")
    );
    assert!(api.pack("Nope").await.unwrap().is_none());
    assert!(api.pack("Busy").await.is_err());
    // A name never adds a path segment.
    assert!(api.pack("..").await.is_err());
}

/// A pack's picture is the file host's `launcher/images/<safe name>.png` that `files.json` lists, checked against
/// its published sha1 and size; a picture that differs is never returned, an unlisted pack has none.
#[tokio::test]
async fn a_pack_picture_comes_from_the_file_list_and_is_checked_against_its_sha1() {
    let server = MockServer::start().await;
    let good = b"png bytes of skyfactoryone".to_vec();
    let files = json!([
        {"name": "launcher", "folder": "launcher", "size": 0, "md5": "3.4.43.0", "sha1": "3.4.43.0"},
        {"name": "files.json", "folder": "json", "size": 10, "sha1": "ffb4dbc4396a030d89515aea734559db272a4a82"},
        {"name": "skyfactoryone.png", "folder": "images", "size": good.len(), "sha1": sha1(&good)},
        {"name": "tampered.png", "folder": "images", "size": 5, "sha1": sha1(b"other")},
        {"name": "nohash.png", "folder": "images", "size": 5, "sha1": ""}
    ]);
    serve(
        &server,
        "/launcher/json/files.json",
        serde_json::to_vec(&files).unwrap(),
    )
    .await;
    serve(&server, "/launcher/images/skyfactoryone.png", good.clone()).await;
    serve(&server, "/launcher/images/tampered.png", b"wrong".to_vec()).await;
    let api = api(&server);
    let pics = api.pictures().await.unwrap();
    assert_eq!(pics.len(), 2, "{pics:?}");
    let p = &pics["skyfactoryone"];
    assert!(
        p.url.ends_with("/launcher/images/skyfactoryone.png"),
        "{p:?}"
    );
    assert_eq!(api.picture(p).await.unwrap(), good);
    let e = api.picture(&pics["tampered"]).await.unwrap_err();
    assert!(e.to_string().contains("sha1"), "{e}");
    assert!(!pics.contains_key("nohash") && !pics.contains_key("files"));
}

/// The file host's real `files.json` (saved as served): every picture it lists is read under its pack's safe name in
/// lower case, at `launcher/images/<name>`, with its own sha1 and size; the launcher's own entry (a version where a
/// hash should be) and the json files are not pictures. The top packs of the real list each have theirs.
#[tokio::test]
async fn the_real_file_list_names_the_picture_of_each_top_pack() {
    let server = MockServer::start().await;
    let real = include_bytes!("fixtures/files.json");
    serve(&server, "/launcher/json/files.json", real.to_vec()).await;
    let pics = api(&server).pictures().await.unwrap();
    let listed: Vec<Value> = serde_json::from_slice(real).unwrap();
    let images = (listed.iter())
        .filter(|f| f["folder"] == "images" && f["name"].as_str().unwrap().ends_with(".png"))
        .count();
    assert!(images > 100, "{images}");
    assert_eq!(pics.len(), images);
    for (safe_name, sha) in [
        ("MoonQuest", "0717638d2e872c42d96fbce4e681109175249661"),
        (
            "MagicalityTheNextDimension",
            "7c1579cb0c94329636b7328581399e6673c7c691",
        ),
        ("YeOldeTimes", "cbfe998fab83313b928e8d16b21acb4db91563cb"),
        ("ResonantRise", "5004d5b503c8d8579bab10cc200f5592c9b93486"),
        ("SolitaryCraft", "4327b82f0bd78a21c67b132f84d05eb8a4dc8d9b"),
    ] {
        let lower = safe_name.to_ascii_lowercase();
        let p = pics.get(&lower).unwrap_or_else(|| panic!("{safe_name}"));
        assert_eq!(p.sha1, sha, "{safe_name}");
        assert!(p.size > 0 && p.size <= PICTURE_MAX, "{p:?}");
        assert!(
            p.url.ends_with(&format!("/launcher/images/{lower}.png")),
            "{p:?}"
        );
    }
    assert!(!pics.contains_key("launcher") && !pics.contains_key("files"));
}

#[tokio::test]
async fn a_hostile_configs_zip_is_refused_and_never_left_behind() {
    let server = MockServer::start().await;
    let d = tempfile::tempdir().unwrap();
    let t = Target::new(d.path().join("game1"), "1.20.1", true);
    std::fs::create_dir_all(&t.game_dir).unwrap();
    // A link another process placed at the name the launcher used to take (`.atl-configs-<pid>.zip`): the name is
    // random now, so the link is neither read nor written through.
    let outside = d.path().join("outside.zip");
    std::fs::write(&outside, b"keep").unwrap();
    let guessed = t
        .dir
        .join(format!(".atl-configs-{}.zip", std::process::id()));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &guessed).unwrap();
    let leftovers = || {
        (std::fs::read_dir(&t.dir).unwrap().flatten())
            .filter(|e| {
                e.path() != guessed && e.file_name().to_string_lossy().contains("atl-configs")
            })
            .count()
    };
    // Each of these refuses the install: a zip other than the one the list's sha1 names, an entry climbing out, a
    // Windows device name, our own marker.
    for (i, (zip, served)) in [
        (
            configs_zip(&[("config/a.json", b"{}")]),
            configs_zip(&[("config/a.json", b"[]")]),
        ),
        (configs_zip(&[("../evil.txt", b"x")]), Vec::new()),
        (configs_zip(&[("config/NUL.json", b"x")]), Vec::new()),
        (configs_zip(&[(".pgl-lang", b"en_us")]), Vec::new()),
    ]
    .into_iter()
    .enumerate()
    {
        let server_zip = if served.is_empty() {
            zip.clone()
        } else {
            served
        };
        let at = format!("/packs/Bad{i}/versions/1.0.0/Configs.zip");
        serve(&server, &at, server_zip).await;
        let c = configs(vec![], Some(&zip));
        let api = api(&server);
        let p = api.plan(&c).unwrap();
        let r = api
            .install(
                &format!("Bad{i}"),
                &c,
                &p,
                &[],
                &t,
                None,
                &t.dir,
                &|_, _| {},
            )
            .await;
        assert!(r.is_err(), "case {i} installed");
        assert_eq!(leftovers(), 0, "case {i} left its zip");
    }
    assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
    assert!(!t.game_dir.join("config/a.json").exists());
    assert!(!d.path().join("evil.txt").exists());
}
