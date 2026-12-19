//! CurseForge against wiremock with made-up answers in the API's shape (CurseForge's terms §3.1(e):
//! no recorded API data is kept): a pack "Sample Pack" 1.0.0-beta.1 for 26.3 with four files and their projects – a
//! mod, a mod with a menu, a resource pack, and "Delta Cull", whose author allows no app downloads – and a search of
//! two made-up modpacks. Names, ids, hashes and addresses are invented; only the structure is CurseForge's.

use super::pack::{self, Manifest};
use super::*;
use crate::atlauncher::PackLoader;
use crate::modrinth::Target;
use crate::modrinth::mrpack::{From, Source};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::time::Duration;
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{header, method, path, query_param},
};

const KEY: &str = "test-key-not-real";

fn fixture(name: &str) -> Value {
    let p = format!(
        "{}/src/curseforge/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

fn api(server: &MockServer) -> CurseForge {
    CurseForge::new(
        &Endpoints::all(&server.uri()),
        ClientOpts { allow_http: true },
        Secret::new(KEY),
    )
    .unwrap()
    .with_retry_base(Duration::from_millis(1))
}

fn manifest() -> Manifest {
    serde_json::from_value(fixture("sample.manifest.json")).unwrap()
}

/// The recorded files with their addresses on `server` and hashes of `body(file name)`.
fn files_on(server: &MockServer) -> Value {
    let mut v = fixture("sample.files.json");
    for f in v["data"].as_array_mut().unwrap() {
        let name = f["fileName"].as_str().unwrap().to_string();
        let sha1 = Hash::Sha1(String::new()).digest(name.as_bytes());
        f["hashes"] = json!([{"value": sha1, "algo": 1}, {"value": "00", "algo": 2}]);
        f["fileLength"] = json!(name.len());
        if let Some(u) = f["downloadUrl"].as_str() {
            f["downloadUrl"] = json!(u.replace("https://edge.forgecdn.net", &server.uri()));
        }
    }
    v
}

#[test]
fn the_manifest_names_its_loader_and_refuses_what_is_not_plain() {
    let m = manifest();
    m.check().unwrap();
    assert_eq!(m.loader().unwrap(), PackLoader::Fabric("0.20.1".into()));
    let with = |id: &str| {
        let mut m = manifest();
        m.minecraft.mod_loaders[0].id = id.into();
        m.minecraft.version = "1.20.1".into();
        m.loader()
    };
    assert_eq!(
        with("neoforge-1.20.1-47.1.79").unwrap(),
        PackLoader::NeoForge("47.1.79".into())
    );
    assert_eq!(
        with("forge-47.2.0").unwrap(),
        PackLoader::Forge("47.2.0".into())
    );
    assert_eq!(
        with("quilt-0.26.0").unwrap(),
        PackLoader::Quilt("0.26.0".into())
    );
    assert!(with("liteloader-1").is_err());
    assert!(with("fabric-../../x").is_err());
    let mut m = manifest();
    m.overrides = Some("../up".into());
    assert!(m.check().is_err());
    m.overrides = Some("a/b".into());
    assert!(m.check().is_err());
    let mut m = manifest();
    m.manifest_type = "other".into();
    assert!(m.check().is_err());
}

#[tokio::test]
async fn a_plan_downloads_from_curseforges_host_and_leaves_a_blocked_mod_to_the_player() {
    let server = MockServer::start().await;
    let files: Vec<super::File> =
        serde_json::from_value(fixture("sample.files.json")["data"].clone()).unwrap();
    let mods: Vec<super::Mod> =
        serde_json::from_value(fixture("sample.mods.json")["data"].clone()).unwrap();
    let files: HashMap<u64, super::File> = files.into_iter().map(|f| (f.id, f)).collect();
    let mods: HashMap<u64, super::Mod> = mods.into_iter().map(|m| (m.id, m)).collect();
    // The recorded addresses are on edge.forgecdn.net: the real host list.
    let real = CurseForge::new(
        &Endpoints::default(),
        ClientOpts::default(),
        Secret::new(KEY),
    )
    .unwrap();
    let p = pack::plan_from(&manifest(), &files, &mods, &real).unwrap();
    let paths: Vec<&str> = p.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths.len(), 3, "{paths:?}");
    assert!(paths.contains(&"resourcepacks/GammaLang.zip"), "{paths:?}");
    assert!(paths.contains(&"mods/beta-menu-2.0.0.jar"), "{paths:?}");
    let mm = p
        .files
        .iter()
        .find(|f| f.path == "mods/beta-menu-2.0.0.jar")
        .unwrap();
    assert_eq!(
        mm.from,
        From::Url("https://edge.forgecdn.net/files/200/2/beta-menu-2.0.0.jar".into())
    );
    assert_eq!(
        mm.hash,
        Hash::Sha1("b7525f404366b2f55c86c06588217f9bcab70f45".into())
    );
    assert_eq!(mm.project.as_deref(), Some("cf:300002"));
    // Delta Cull: no address from the API, never one built by hand; its page instead.
    assert_eq!(p.manual.len(), 1);
    let ec = &p.manual[0];
    assert_eq!(ec.path, "mods/delta-cull-fabric-4.0.0-mc26.3.jar");
    assert_eq!(
        ec.page,
        "https://www.curseforge.com/minecraft/mc-mods/delta-cull/download/200004"
    );
    assert_eq!(
        ec.hash,
        Hash::Sha1("9de7c7f03f93ec11ec2d731fa81554ee2bfff635".into())
    );
    assert!(
        p.credits
            .iter()
            .any(|(n, a)| n == "Beta Menu" && !a.is_empty())
    );
    // A file on another host, or without a hash, refuses the pack by name.
    let mut far = files.clone();
    let id = mm_file_id(&files, "beta-menu-2.0.0.jar");
    far.get_mut(&id).unwrap().download_url = Some("https://evil.example/x.jar".into());
    let e = pack::plan_from(&manifest(), &far, &mods, &real).unwrap_err();
    assert!(e.to_string().contains("Beta Menu"), "{e}");
    let mut bare = files.clone();
    bare.get_mut(&id).unwrap().hashes.clear();
    assert!(
        pack::plan_from(&manifest(), &bare, &mods, &real)
            .unwrap_err()
            .to_string()
            .contains("no hash")
    );
    // A class that is not a mod, resource pack or shader pack (a world, a data pack): refused by name.
    let mut odd = mods.clone();
    odd.get_mut(&300002).unwrap().class_id = Some(17);
    let e = pack::plan_from(&manifest(), &files, &odd, &real).unwrap_err();
    assert!(e.to_string().contains("Beta Menu"), "{e}");
    drop(server);
}

fn mm_file_id(files: &HashMap<u64, super::File>, name: &str) -> u64 {
    files.values().find(|f| f.file_name == name).unwrap().id
}

#[test]
fn a_file_is_checked_by_sha1_else_md5() {
    let mut f: super::File =
        serde_json::from_value(fixture("sample.files.json")["data"][0].clone()).unwrap();
    assert!(matches!(f.hash(), Some(Hash::Sha1(_))));
    f.hashes.retain(|h| h.algo == 2);
    assert!(matches!(f.hash(), Some(Hash::Md5(_))));
    f.hashes[0].value = "nothex".into();
    assert_eq!(f.hash(), None);
}

fn pack_zip(at: &std::path::Path, manifest: &Value, entries: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(at).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    z.start_file(pack::MANIFEST, opts).unwrap();
    z.write_all(&serde_json::to_vec(manifest).unwrap()).unwrap();
    for (name, bytes) in entries {
        z.start_file(*name, opts).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
}

#[tokio::test]
async fn a_pack_installs_with_the_key_on_the_api_only_and_the_players_copy_of_a_blocked_mod() {
    let server = MockServer::start().await;
    let files = files_on(&server);
    Mock::given(method("POST"))
        .and(path("/v1/mods/files"))
        .and(header("x-api-key", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(&files))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/mods"))
        .and(header("x-api-key", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("sample.mods.json")))
        .expect(1)
        .mount(&server)
        .await;
    for f in files["data"].as_array().unwrap() {
        if let Some(u) = f["downloadUrl"].as_str() {
            let p = u.strip_prefix(&server.uri()).unwrap().to_string();
            let name = f["fileName"].as_str().unwrap().to_string();
            Mock::given(method("GET"))
                .and(path(p))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(name.into_bytes()))
                .mount(&server)
                .await;
        }
    }
    let d = tempfile::tempdir().unwrap();
    let zip = d.path().join("sample.zip");
    pack_zip(
        &zip,
        &fixture("sample.manifest.json"),
        &[
            ("overrides/config/beta-menu.json", b"{}"),
            ("overrides/options.txt", b"gamma:1.0\n"),
            ("modlist.html", b"<ul></ul>"),
        ],
    );
    let pk = pack::open(&zip).unwrap();
    assert_eq!(pk.override_count(), 2);
    let api = api(&server);
    let plan = pk.plan(&api).await.unwrap();
    assert_eq!(plan.manual.len(), 1);
    let downloads = d.path().join("Downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::write(
        downloads.join("delta-cull (1).jar"),
        plan.manual[0].file_name.as_bytes(),
    )
    .unwrap();
    let found: Vec<_> = crate::manual::find(&plan.manual, std::slice::from_ref(&downloads))
        .into_iter()
        .map(Option::unwrap)
        .collect();
    let t = Target::new(d.path().join("game"), "26.3", true);
    let got = pk
        .install(&api, &plan, &found, &t, None, &|_, _| {})
        .await
        .unwrap();
    assert_eq!(got.source, Source::CurseForge);
    assert_eq!(got.version_number, "1.0.0-beta.1");
    for f in files["data"].as_array().unwrap() {
        let name = f["fileName"].as_str().unwrap();
        let dir = if name.ends_with(".zip") {
            "resourcepacks"
        } else {
            "mods"
        };
        assert_eq!(
            std::fs::read(t.game_dir.join(dir).join(name)).unwrap(),
            name.as_bytes(),
            "{name}"
        );
    }
    assert_eq!(
        std::fs::read(t.game_dir.join("config/beta-menu.json")).unwrap(),
        b"{}"
    );
    assert!(!t.game_dir.join("modlist.html").exists());
    // The key went to the API only: no file request carried it.
    let reqs: Vec<Request> = server.received_requests().await.unwrap();
    for r in &reqs {
        let has = r.headers.contains_key("x-api-key");
        assert_eq!(has, r.url.path().starts_with("/v1/"), "{}", r.url);
    }
    // A switched-off mod's project is kept for its next version.
    assert_eq!(
        got.projects
            .get("mods/beta-menu-2.0.0.jar")
            .map(String::as_str),
        Some("cf:300002")
    );
}

#[tokio::test]
async fn search_sends_the_filters_and_a_403_is_a_status_not_a_hang() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/mods/search"))
        .and(query_param("gameId", "432"))
        .and(query_param("classId", "4471"))
        .and(query_param("searchFilter", "optimized"))
        .and(query_param("gameVersion", "26.3"))
        .and(query_param("modLoaderType", "4"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("search.modpacks.json")))
        .mount(&server)
        .await;
    let api = api(&server);
    let mut s = Search {
        class: CLASS_MODPACKS,
        text: "optimized".into(),
        minecraft: Some("26.3".into()),
        loader: Some(LoaderType::Fabric),
        offset: 0,
        limit: 20,
    };
    let page = api.search(&s).await.unwrap();
    assert_eq!(page.total, 67);
    assert_eq!(page.hits.len(), 2);
    let sp = &page.hits[0];
    assert_eq!(sp.name, "Sample Pack");
    assert_eq!(
        sp.page(),
        Some("https://www.curseforge.com/minecraft/modpacks/sample-pack")
    );
    assert!(sp.loaders().contains(&LoaderType::Fabric));
    // Past the API's window: nothing asked.
    s.offset = SEARCH_WINDOW;
    assert!(api.search(&s).await.unwrap().hits.is_empty());
    s.offset = 0;
    s.text = "other".into();
    let e = api.search(&s).await.unwrap_err();
    assert!(
        matches!(e, Error::Status { status: 404, .. }) || matches!(e, Error::BadData(_)),
        "{e}"
    );
    Mock::given(method("GET"))
        .and(path("/v1/mods/1"))
        .respond_with(ResponseTemplate::new(403).set_body_string("Forbidden"))
        .mount(&server)
        .await;
    assert!(matches!(
        api.project(1).await,
        Err(Error::Status { status: 403, .. })
    ));
}

#[tokio::test]
async fn a_pack_versions_list_reads_its_files_with_their_loaders() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/mods/100001/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("sample.versions.json")))
        .mount(&server)
        .await;
    let files = api(&server)
        .project_files(100001, None, None, 50)
        .await
        .unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(files[1].minecraft(), ["26.3"]);
    assert_eq!(files[1].loaders(), [LoaderType::Fabric]);
    assert_eq!(files[1].date().len(), 10);
}

#[tokio::test]
async fn the_api_client_follows_no_redirect_to_another_host_and_debug_hides_the_key() {
    let server = MockServer::start().await;
    let other = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/mods/5"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", format!("{}/steal", other.uri()).as_str()),
        )
        .mount(&server)
        .await;
    let api = api(&server);
    assert!(api.project(5).await.is_err());
    assert!(other.received_requests().await.unwrap().is_empty());
    assert!(!format!("{api:?}").contains(KEY));
}

/// A CurseForge zip with one override whose name Windows cannot hold (or that climbs out) is refused whole, the
/// refusal naming that entry inside the game folder, made safe to show.
#[test]
fn an_unsafe_override_name_is_named() {
    let d = tempfile::tempdir().unwrap();
    let zip = d.path().join("evil.zip");
    for (entry, shown) in [
        ("overrides/config/nul.txt", "config/nul.txt"),
        ("overrides/mods/a.jar:hidden", "mods/a.jar:hidden"),
        ("overrides/config/a\u{1b}b?.txt", "config/ab?.txt"),
        ("overrides/config/../../x", "config/../../x"),
    ] {
        pack_zip(
            &zip,
            &fixture("sample.manifest.json"),
            &[("overrides/options.txt", b"x"), (entry, b"x")],
        );
        let got = pack::open(&zip);
        assert!(
            matches!(&got, Err(Error::UnsafeName { name, .. }) if name == shown),
            "{entry}: {:?}",
            got.err()
        );
    }
}
