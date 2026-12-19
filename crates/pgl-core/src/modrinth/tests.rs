//! wiremock only: no real Modrinth call. The fixtures in `fixtures/` are trimmed real answers;
//! the scenarios build answers of the same shape.

use super::*;
use crate::{ClientOpts, Endpoints, ErrorKind};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use std::{collections::HashMap, path::Path, time::Duration};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

const MC: &str = "26.3";

fn sha512(b: &[u8]) -> String {
    hex::encode(Sha512::digest(b))
}

fn api(server: &MockServer) -> Modrinth {
    Modrinth::new(
        &Endpoints::all(&server.uri()),
        ClientOpts { allow_http: true },
    )
    .unwrap()
    .with_rate_max_wait(Duration::from_secs(2))
    .with_retry_base(Duration::from_millis(1))
}

fn target(dir: &Path) -> Target {
    Target::new(dir.join("inst"), MC, true)
}

/// A project of the scenario: its versions, each with one file.
struct P {
    id: &'static str,
    ptype: &'static str,
    versions: Vec<Value>,
}

#[allow(clippy::too_many_arguments)]
/// A version in Modrinth's v2 shape; `body` is the file's content (served at `/files/<file>`).
fn version(
    server: &MockServer,
    project: &str,
    id: &str,
    vtype: &str,
    date: &str,
    loaders: &[&str],
    file: &str,
    body: &[u8],
    deps: Value,
) -> Value {
    json!({
        "id": id,
        "project_id": project,
        "name": format!("{project} {id}"),
        "version_number": id,
        "version_type": vtype,
        "date_published": date,
        "game_versions": [MC],
        "loaders": loaders,
        "environment": "client_only",
        "status": "listed",
        "files": [{
            "hashes": {"sha512": sha512(body), "sha1": "00"},
            "url": format!("{}/files/{file}", server.uri()),
            "filename": file,
            "primary": true,
            "size": body.len(),
            "file_type": null
        }],
        "dependencies": deps
    })
}

/// `{k: v}`.
fn one(k: String, v: Value) -> Value {
    let mut m = serde_json::Map::new();
    m.insert(k, v);
    Value::Object(m)
}

fn dep(project: &str, kind: &str) -> Value {
    json!({"version_id": null, "project_id": project, "file_name": null, "dependency_type": kind})
}

async fn mount(server: &MockServer, p: &P) {
    let mut loaders: Vec<&str> = (p.versions.iter())
        .flat_map(|v| v["loaders"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    loaders.sort_unstable();
    loaders.dedup();
    let proj = json!({
        "id": p.id, "slug": format!("{}-slug", p.id), "title": format!("Title {}", p.id),
        "description": "d", "icon_url": null, "project_type": p.ptype, "downloads": 5,
        "loaders": loaders
    });
    for key in [p.id.to_string(), format!("{}-slug", p.id)] {
        Mock::given(method("GET"))
            .and(path(format!("/project/{key}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(&proj))
            .mount(server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path(format!("/project/{}/version", p.id)))
        .respond_with(ResponseTemplate::new(200).set_body_json(&p.versions))
        .mount(server)
        .await;
    for v in &p.versions {
        Mock::given(method("GET"))
            .and(path(format!("/version/{}", v["id"].as_str().unwrap())))
            .respond_with(ResponseTemplate::new(200).set_body_json(v))
            .mount(server)
            .await;
    }
}

async fn serve_file(server: &MockServer, name: &str, body: &[u8]) {
    Mock::given(method("GET"))
        .and(path(format!("/files/{name}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body.to_vec()))
        .mount(server)
        .await;
}

/// A simple mod: one release, its file served.
async fn simple_mod(server: &MockServer, id: &'static str, deps: Value) {
    let file = format!("{id}.jar");
    let body = format!("jar of {id}").into_bytes();
    let v = version(
        server,
        id,
        &format!("{id}1"),
        "release",
        "2026-10-01T00:00:00Z",
        &["fabric"],
        &file,
        &body,
        deps,
    );
    mount(
        server,
        &P {
            id,
            ptype: "mod",
            versions: vec![v],
        },
    )
    .await;
    serve_file(server, &file, &body).await;
}

async fn install(api: &Modrinth, t: &Target, project: &str) -> Vec<Item> {
    let plan = plan_install(api, t, project).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.problems);
    apply_install(api, t, &plan, |_, _| {}).await.unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

// ---- the real answers parse ----

#[test]
fn real_fixtures_parse() {
    let page: SearchPage = serde_json::from_str(include_str!("fixtures/search.json")).unwrap();
    let h = &page.hits[0];
    assert_eq!(
        (h.project_id.as_str(), h.slug.as_str(), h.title.as_str()),
        ("AANobbMI", "sodium", "Sodium")
    );
    assert_eq!(h.author, "jellysquid3");
    assert!(h.downloads > 0 && h.icon_url.is_some() && !h.description.is_empty());
    assert_eq!(page.total_hits, 91);

    let p: Project = serde_json::from_str(include_str!("fixtures/project.json")).unwrap();
    assert_eq!(
        (p.slug.as_str(), p.project_type.as_str()),
        ("fabric-api", "mod")
    );

    let vs: Vec<Version> =
        serde_json::from_str(include_str!("fixtures/project_versions.json")).unwrap();
    let iris = &vs[0];
    assert_eq!(iris.project_id, IRIS_PROJECT);
    assert_eq!(iris.version_type, VersionType::Release);
    let f = iris.primary_file().unwrap();
    assert_eq!(f.hashes.sha512.len(), 128);
    assert_eq!(f.hashes.sha1.len(), 40);
    assert!(f.url.starts_with("https://cdn.modrinth.com/"));
    assert_eq!(iris.required_projects().collect::<Vec<_>>(), ["AANobbMI"]);
    assert_eq!(iris.dependencies[0].version_id.as_deref(), Some("bAZQdGpg"));

    let by_hash: Version =
        serde_json::from_str(include_str!("fixtures/version_file.json")).unwrap();
    assert_eq!(by_hash.id, iris.id);
    let upd: HashMap<String, Version> =
        serde_json::from_str(include_str!("fixtures/version_files_update.json")).unwrap();
    assert_eq!(upd[&f.hashes.sha512].id, iris.id);

    let shaders: Vec<Version> =
        serde_json::from_str(include_str!("fixtures/shader_versions.json")).unwrap();
    assert!(shaders[0].loaders.contains(&"iris".to_string()));
}

// ---- version choice ----

#[test]
fn compatible_version_choice() {
    let vs: Vec<Version> =
        serde_json::from_str(include_str!("fixtures/project_versions.json")).unwrap();
    let t = |mc: &str, fabric| Target::new("/x", mc, fabric);
    assert_eq!(
        pick_version(&vs, Kind::Mod, &t("26.3", true)).unwrap().id,
        "vTN4NRGW"
    );
    assert_eq!(
        pick_version(&vs, Kind::Mod, &t("1.21.11", true))
            .unwrap()
            .id,
        "ka9PDlsN"
    );
    assert!(pick_version(&vs, Kind::Mod, &t("1.20.1", true)).is_none());
    // A Fabric mod never fits a vanilla instance, nor a shader pack's loader.
    assert!(pick_version(&vs, Kind::Mod, &t("26.3", false)).is_none());
    assert!(pick_version(&vs, Kind::Shader, &t("26.3", true)).is_none());

    // A newer beta loses to an older release; without a release the newest beta wins, then alpha.
    let mk = |id: &str, ty: &str, date: &str, loaders: Vec<&str>| -> Version {
        serde_json::from_value(json!({
            "id": id, "project_id": "p", "name": id, "version_number": id, "version_type": ty,
            "date_published": date, "game_versions": ["26.3"], "loaders": loaders,
            "files": [{"hashes": {"sha512": "a", "sha1": "b"}, "url": "u", "filename": "f.jar",
                       "primary": false, "size": 1}],
            "dependencies": []
        }))
        .unwrap()
    };
    let fab = || vec!["fabric"];
    let vs = vec![
        mk("alpha-new", "alpha", "2026-11-03T00:00:00Z", fab()),
        mk("beta-new", "beta", "2026-11-02T00:00:00Z", fab()),
        mk("rel-old", "release", "2026-10-01T00:00:00Z", fab()),
        mk(
            "rel-quilt",
            "release",
            "2026-11-05T00:00:00Z",
            vec!["quilt"],
        ),
        mk("rel-mid", "release", "2026-10-15T00:00:00Z", fab()),
    ];
    let t = t("26.3", true);
    assert_eq!(pick_version(&vs, Kind::Mod, &t).unwrap().id, "rel-mid");
    assert_eq!(
        pick_version(&vs[..2], Kind::Mod, &t).unwrap().id,
        "beta-new"
    );
    assert_eq!(
        pick_version(&vs[..1], Kind::Mod, &t).unwrap().id,
        "alpha-new"
    );
    // No primary file: the first one is used.
    assert_eq!(vs[0].primary_file().unwrap().filename, "f.jar");
    // Shader packs on Fabric want Iris; resource packs `minecraft`, on any instance.
    let sh: Vec<Version> =
        serde_json::from_str(include_str!("fixtures/shader_versions.json")).unwrap();
    assert!(pick_version(&sh, Kind::Shader, &t).is_some());
    assert_eq!(
        Target::new("/x", "26.3", false)
            .loader_for(Kind::ResourcePack)
            .unwrap(),
        "minecraft"
    );
    assert_eq!(
        Target::new("/x", "26.3", false)
            .loader_for(Kind::Shader)
            .unwrap_err()
            .kind(),
        ErrorKind::Unsupported
    );
}

// ---- search ----

#[tokio::test]
async fn search_sends_facets_and_maps_rows() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .and(query_param("query", "sodium"))
        .and(query_param(
            "facets",
            r#"[["project_type:mod"],["versions:26.3"],["categories:fabric"]]"#,
        ))
        .and(query_param("offset", "20"))
        .and(query_param("limit", "100"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(include_str!("fixtures/search.json")),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .and(query_param(
            "facets",
            r#"[["project_type:shader"],["versions:26.3"],["categories:iris"]]"#,
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"hits": [], "offset": 0, "limit": 20, "total_hits": 0})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .and(query_param(
            "facets",
            r#"[["project_type:resourcepack"],["versions:26.3"]]"#,
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"hits": [], "offset": 0, "limit": 20, "total_hits": 0})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let mut q = SearchQuery::new("sodium", Kind::Mod);
    q.offset = 20;
    q.limit = 500;
    let page = api.search(&t, &q).await.unwrap();
    assert_eq!(page.hits[0].slug, "sodium");
    for kind in [Kind::Shader, Kind::ResourcePack] {
        let page = api.search(&t, &SearchQuery::new("x", kind)).await.unwrap();
        assert!(page.hits.is_empty());
    }
    // Mods on a vanilla instance: refused without a request.
    let vanilla = Target::new(dir.path().join("v"), MC, false);
    let e = api
        .search(&vanilla, &SearchQuery::new("sodium", Kind::Mod))
        .await
        .unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unsupported);
}

#[tokio::test]
async fn rate_limit_waits_for_retry_after() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/project/slow"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/project/slow"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "slow", "slug": "slow", "title": "Slow", "project_type": "mod", "icon_url": null
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/project/later"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "120"))
        .mount(&server)
        .await;
    let api = api(&server);
    let start = std::time::Instant::now();
    let p = api.project("slow").await.unwrap().unwrap();
    assert_eq!(p.title, "Slow");
    assert!(
        start.elapsed() >= Duration::from_secs(1),
        "waited the Retry-After"
    );
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(
        reqs.iter()
            .filter(|r| r.url.path() == "/project/slow")
            .count(),
        2
    );
    // Every request carries our User-Agent.
    assert!(reqs.iter().all(|r| {
        r.headers
            .get("user-agent")
            .is_some_and(|ua| ua.to_str().unwrap().starts_with("PlayergencyLauncher/"))
    }));
    // A wait longer than the cap is not waited for: "try again later" (a network kind), one request.
    let e = api.project("later").await.unwrap_err();
    assert!(matches!(e, Error::Status { status: 429, .. }), "{e:?}");
    assert_eq!(e.kind(), ErrorKind::Network);
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(
        reqs.iter()
            .filter(|r| r.url.path() == "/project/later")
            .count(),
        1
    );
}

#[tokio::test]
async fn network_off_is_an_error_not_a_panic() {
    let ep = Endpoints::all("http://127.0.0.1:1");
    let api = Modrinth::new(&ep, ClientOpts { allow_http: true }).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let e = api
        .search(&t, &SearchQuery::new("x", Kind::Mod))
        .await
        .unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Network, "{e:?}");
    let e = plan_install(&api, &t, "sodium").await.unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Network, "{e:?}");
}

// ---- install ----

#[tokio::test]
async fn install_resolves_dependencies_with_a_cycle() {
    let server = MockServer::start().await;
    // a needs b; b needs a (a cycle) and c, pinned to c's older version, which still fits; c needs nothing.
    simple_mod(
        &server,
        "a",
        json!([dep("b", "required"), dep("z", "optional")]),
    )
    .await;
    simple_mod(&server, "b", json!([dep("a", "required"), {
        "version_id": "c-old", "project_id": "c", "file_name": null, "dependency_type": "required"
    }]))
    .await;
    let old = b"c old".to_vec();
    let new = b"c new".to_vec();
    mount(
        &server,
        &P {
            id: "c",
            ptype: "mod",
            versions: vec![
                version(
                    &server,
                    "c",
                    "c-new",
                    "release",
                    "2026-11-01T00:00:00Z",
                    &["fabric"],
                    "c-new.jar",
                    &new,
                    json!([]),
                ),
                version(
                    &server,
                    "c",
                    "c-old",
                    "release",
                    "2026-10-01T00:00:00Z",
                    &["fabric"],
                    "c-old.jar",
                    &old,
                    json!([]),
                ),
            ],
        },
    )
    .await;
    serve_file(&server, "c-old.jar", &old).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let plan = plan_install(&api, &t, "a-slug").await.unwrap();
    let ids: Vec<&str> = plan.items.iter().map(|p| p.project.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c"]);
    assert_eq!(
        plan.items[2].version.id, "c-old",
        "the pinned version fits: used"
    );
    assert!(plan.problems.is_empty() && plan.offers.is_empty());
    let steps = std::sync::Mutex::new(Vec::new());
    let items = apply_install(&api, &t, &plan, |d, n| steps.lock().unwrap().push((d, n)))
        .await
        .unwrap();
    assert_eq!(*steps.lock().unwrap(), [(0, 3), (1, 3), (2, 3), (3, 3)]);
    assert_eq!(names(&t.folder(Kind::Mod)), ["a.jar", "b.jar", "c-old.jar"]);
    let rec = Record::load(&t).unwrap();
    assert_eq!(rec.format, RECORD_FORMAT);
    assert_eq!(rec.items, items);
    let a = rec.find("a").unwrap();
    assert!(!a.dependency && a.enabled);
    assert_eq!(a.requires, ["b"]);
    assert_eq!(a.side.as_deref(), Some("client_only"));
    assert_eq!(a.sha512, sha512(b"jar of a"));
    assert!(rec.find("b").unwrap().dependency && rec.find("c").unwrap().dependency);
    // The record is plain JSON with the format first.
    let text = std::fs::read_to_string(t.record_path()).unwrap();
    assert!(text.starts_with("{\n  \"format\": 1,"), "{text}");
    // Installed already: nothing planned again.
    let again = plan_install(&api, &t, "b").await.unwrap();
    assert!(again.items.is_empty());
    assert_eq!(again.already, ["Title b"]);
}

/// A version for Fabric and NeoForge names the NeoForge side's library as required too (Zoomify 2.17 and
/// KotlinLangForge): on Fabric it is not needed, the Fabric side's one is installed. A library that
/// is for Fabric but not for this game still blocks (the test below).
#[tokio::test]
async fn another_loaders_dependency_of_a_multi_loader_version_is_not_needed() {
    let server = MockServer::start().await;
    let forge_lib = version(
        &server,
        "klf",
        "klf1",
        "release",
        "2026-10-01T00:00:00Z",
        &["neoforge"],
        "klf.jar",
        b"klf",
        json!([]),
    );
    mount(
        &server,
        &P {
            id: "klf",
            ptype: "mod",
            versions: vec![forge_lib],
        },
    )
    .await;
    simple_mod(&server, "flk", json!([])).await;
    let body = b"jar of z".to_vec();
    let z = version(
        &server,
        "z",
        "z1",
        "release",
        "2026-10-01T00:00:00Z",
        &["fabric", "neoforge"],
        "z.jar",
        &body,
        json!([dep("flk", "required"), dep("klf", "required")]),
    );
    mount(
        &server,
        &P {
            id: "z",
            ptype: "mod",
            versions: vec![z],
        },
    )
    .await;
    serve_file(&server, "z.jar", &body).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let plan = plan_install(&api, &t, "z").await.unwrap();
    assert_eq!(plan.problems, []);
    let ids: Vec<&str> = plan.items.iter().map(|p| p.project.id.as_str()).collect();
    assert_eq!(ids, ["z", "flk"]);
}

/// B2 review: the other-loader skip never drops a required dependency that is also a data pack (Modrinth loader
/// `datapack` beside `neoforge`: the old rule skipped it, it has no `fabric`), a resource pack, or a library that
/// is for Fabric too but has no version for this game: each blocks.
#[tokio::test]
async fn a_required_datapack_or_a_fabric_library_without_this_game_still_blocks() {
    for (ptype, loaders, games) in [
        ("mod", &["datapack", "neoforge"][..], json!(["26.3"])),
        ("resourcepack", &["minecraft"][..], json!(["1.21.11"])),
        ("mod", &["fabric", "neoforge"][..], json!(["1.21.11"])),
    ] {
        let server = MockServer::start().await;
        let mut lib = version(
            &server,
            "lib",
            "lib1",
            "release",
            "2026-10-01T00:00:00Z",
            loaders,
            "lib.zip",
            b"lib",
            json!([]),
        );
        lib["game_versions"] = games;
        mount(
            &server,
            &P {
                id: "lib",
                ptype,
                versions: vec![lib],
            },
        )
        .await;
        let body = b"jar of z".to_vec();
        let z = version(
            &server,
            "z",
            "z1",
            "release",
            "2026-10-01T00:00:00Z",
            &["fabric", "neoforge"],
            "z.jar",
            &body,
            json!([dep("lib", "required")]),
        );
        mount(
            &server,
            &P {
                id: "z",
                ptype: "mod",
                versions: vec![z],
            },
        )
        .await;
        let api = api(&server);
        let dir = tempfile::tempdir().unwrap();
        let t = target(dir.path());
        let plan = plan_install(&api, &t, "z").await.unwrap();
        assert_eq!(plan.problems.len(), 1, "{ptype}: {:?}", plan.problems);
        assert!(plan.is_blocked(), "{ptype}");
    }
}

#[tokio::test]
async fn missing_and_incompatible_dependencies_block() {
    let server = MockServer::start().await;
    // d has only a version for another game version.
    let body = b"d".to_vec();
    let mut v = version(
        &server,
        "d",
        "d1",
        "release",
        "2026-10-01T00:00:00Z",
        &["fabric"],
        "d.jar",
        &body,
        json!([]),
    );
    v["game_versions"] = json!(["1.21.11"]);
    mount(
        &server,
        &P {
            id: "d",
            ptype: "mod",
            versions: vec![v],
        },
    )
    .await;
    simple_mod(&server, "a", json!([dep("d", "required")])).await;
    simple_mod(&server, "x", json!([])).await;
    simple_mod(&server, "y", json!([dep("x", "incompatible")])).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());

    let plan = plan_install(&api, &t, "a").await.unwrap();
    assert_eq!(
        plan.problems,
        [Problem::NoCompatibleVersion {
            project: "Title d".into(),
            required_by: "Title a".into()
        }]
    );
    let e = apply_install(&api, &t, &plan, |_, _| {}).await.unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unsupported);
    assert!(e.to_string().contains("Title a needs Title d"), "{e}");
    assert!(names(&t.folder(Kind::Mod)).is_empty());

    install(&api, &t, "x").await;
    let plan = plan_install(&api, &t, "y").await.unwrap();
    assert_eq!(
        plan.problems,
        [Problem::Incompatible {
            project: "x".into(),
            declared_by: "Title y".into()
        }]
    );
    // A project with no version for the instance at all: a clear error.
    let e = plan_install(&api, &t, "d").await.unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unsupported);
    // An unknown project.
    let e = plan_install(&api, &t, "nope").await.unwrap_err();
    assert!(e.to_string().contains("no Modrinth project"), "{e}");
}

#[tokio::test]
async fn hash_mismatch_leaves_nothing_behind() {
    let server = MockServer::start().await;
    simple_mod(&server, "a", json!([dep("b", "required")])).await;
    // b's file is not what its sha512 says.
    let v = version(
        &server,
        "b",
        "b1",
        "release",
        "2026-10-01T00:00:00Z",
        &["fabric"],
        "b.jar",
        b"the real b",
        json!([]),
    );
    mount(
        &server,
        &P {
            id: "b",
            ptype: "mod",
            versions: vec![v],
        },
    )
    .await;
    serve_file(&server, "b.jar", b"tampered b").await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let plan = plan_install(&api, &t, "a").await.unwrap();
    let e = apply_install(&api, &t, &plan, |_, _| {}).await.unwrap_err();
    assert!(matches!(e, Error::HashMismatch { .. }), "{e:?}");
    assert_eq!(e.kind(), ErrorKind::BadServerData);
    // a was downloaded first: its staged file is gone too, and no record was written.
    assert!(
        names(&t.folder(Kind::Mod)).is_empty(),
        "{:?}",
        names(&t.folder(Kind::Mod))
    );
    assert!(!t.record_path().exists());
}

#[tokio::test]
async fn file_from_another_host_is_refused() {
    let server = MockServer::start().await;
    let mut v = version(
        &server,
        "a",
        "a1",
        "release",
        "2026-10-01T00:00:00Z",
        &["fabric"],
        "a.jar",
        b"a",
        json!([]),
    );
    v["files"][0]["url"] = json!("https://piston-data.mojang.com/a.jar");
    mount(
        &server,
        &P {
            id: "a",
            ptype: "mod",
            versions: vec![v],
        },
    )
    .await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let plan = plan_install(&api, &t, "a").await.unwrap();
    let e = apply_install(&api, &t, &plan, |_, _| {}).await.unwrap_err();
    assert_eq!(e.kind(), ErrorKind::BadServerData, "{e:?}");
    assert!(names(&t.folder(Kind::Mod)).is_empty());
}

#[tokio::test]
async fn shader_on_fabric_offers_iris() {
    let server = MockServer::start().await;
    let body = b"shader zip".to_vec();
    let v = version(
        &server,
        "s",
        "s1",
        "release",
        "2026-10-01T00:00:00Z",
        &["iris", "optifine"],
        "s.zip",
        &body,
        json!([]),
    );
    mount(
        &server,
        &P {
            id: "s",
            ptype: "shader",
            versions: vec![v],
        },
    )
    .await;
    serve_file(&server, "s.zip", &body).await;
    simple_mod(&server, IRIS_PROJECT, json!([])).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let plan = plan_install(&api, &t, "s").await.unwrap();
    assert_eq!(
        plan.offers,
        [Offer {
            kind: Kind::Mod,
            project: IRIS_PROJECT.into(),
            reason: OfferReason::ShaderLoader
        }]
    );
    apply_install(&api, &t, &plan, |_, _| {}).await.unwrap();
    assert_eq!(names(&t.folder(Kind::Shader)), ["s.zip"]);
    // Accepting the offer is the caller's own plan; with Iris in, no offer.
    install(&api, &t, IRIS_PROJECT).await;
    let rec = Record::load(&t).unwrap();
    assert_eq!(rec.find(IRIS_PROJECT).unwrap().kind, Kind::Mod);
    std::fs::remove_file(t.folder(Kind::Shader).join("s.zip")).unwrap();
    let plan = plan_install(&api, &t, "s").await.unwrap();
    assert!(plan.offers.is_empty());
}

#[tokio::test]
async fn the_minimap_brings_the_world_map_and_not_the_other_way_round() {
    let server = MockServer::start().await;
    simple_mod(&server, XAERO_MINIMAP, json!([])).await;
    simple_mod(&server, XAERO_WORLD_MAP, json!([])).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let plan = plan_install(&api, &t, XAERO_WORLD_MAP).await.unwrap();
    let ids: Vec<&str> = plan.items.iter().map(|p| p.project.id.as_str()).collect();
    assert_eq!(ids, [XAERO_WORLD_MAP], "the world map stands on its own");
    let plan = plan_install(&api, &t, XAERO_MINIMAP).await.unwrap();
    let got: Vec<(&str, bool)> = (plan.items.iter())
        .map(|p| (p.project.id.as_str(), p.dependency))
        .collect();
    assert_eq!(got, [(XAERO_MINIMAP, false), (XAERO_WORLD_MAP, true)]);
    apply_install(&api, &t, &plan, |_, _| {}).await.unwrap();
    let mut files = names(&t.folder(Kind::Mod));
    files.sort();
    assert_eq!(
        files,
        [
            format!("{XAERO_MINIMAP}.jar"),
            format!("{XAERO_WORLD_MAP}.jar")
        ]
    );
    // With the world map in already, the minimap plans only itself.
    std::fs::remove_file(t.folder(Kind::Mod).join(format!("{XAERO_MINIMAP}.jar"))).unwrap();
    let plan = plan_install(&api, &t, XAERO_MINIMAP).await.unwrap();
    assert_eq!(plan.items.len(), 1);
}

// ---- local files, enable and disable ----

#[tokio::test]
async fn local_files_are_listed_and_kept() {
    let server = MockServer::start().await;
    // a's file name is taken by a hand-placed file.
    simple_mod(&server, "a", json!([])).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let mods = t.folder(Kind::Mod);
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::write(mods.join("a.jar"), b"my own a").unwrap();
    std::fs::write(mods.join("handmade.jar.disabled"), b"hand").unwrap();
    std::fs::write(
        mods.join(format!("{}0.1.0.jar", crate::pad::PREFIX)),
        b"pad",
    )
    .unwrap();
    std::fs::create_dir_all(t.folder(Kind::ResourcePack).join("unpacked")).unwrap();

    let s = content::scan(&t).unwrap();
    let listed: Vec<(&str, bool, bool)> = s
        .entries
        .iter()
        .map(|e| (e.file_name.as_str(), e.enabled, e.is_local()))
        .collect();
    assert_eq!(
        listed,
        [("a.jar", true, true), ("handmade.jar", false, true)]
    );
    assert_eq!(s.entries[1].sha512, sha512(b"hand"));

    let plan = plan_install(&api, &t, "a").await.unwrap();
    let e = apply_install(&api, &t, &plan, |_, _| {}).await.unwrap_err();
    assert!(e.to_string().contains("different file"), "{e}");
    assert_eq!(std::fs::read(mods.join("a.jar")).unwrap(), b"my own a");

    // Local files can be disabled and enabled by name, and are not checked for updates.
    let en = set_enabled(&t, "handmade.jar", true).unwrap();
    assert!(en.enabled && en.is_local());
    assert!(mods.join("handmade.jar").is_file());
    assert!(check_updates(&api, &t).await.unwrap().is_empty());
    // A record item whose file the player replaced is local now; the record keeps it as missing.
    std::fs::remove_file(mods.join("a.jar")).unwrap();
    install(&api, &t, "a").await;
    std::fs::write(mods.join("a.jar"), b"edited").unwrap();
    let s = content::scan(&t).unwrap();
    assert!(s.find("a.jar")[0].is_local());
    assert_eq!(s.missing.len(), 1);
}

#[tokio::test]
async fn disable_and_enable() {
    let server = MockServer::start().await;
    simple_mod(&server, "a", json!([])).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    install(&api, &t, "a").await;
    let mods = t.folder(Kind::Mod);
    let e = set_enabled(&t, "a-slug", false).unwrap();
    assert!(!e.enabled);
    assert_eq!(names(&mods), ["a.jar.disabled"]);
    assert!(!Record::load(&t).unwrap().find("a").unwrap().enabled);
    let s = content::scan(&t).unwrap();
    assert!(!s.entries[0].enabled && !s.entries[0].is_local());
    // Disabling again changes nothing; a name taken both ways is refused.
    set_enabled(&t, "a", false).unwrap();
    std::fs::write(mods.join("a.jar"), b"other").unwrap();
    assert!(set_enabled(&t, "a", true).is_err());
    std::fs::remove_file(mods.join("a.jar")).unwrap();
    set_enabled(&t, "a.jar.disabled", true).unwrap();
    assert_eq!(names(&mods), ["a.jar"]);
    assert!(Record::load(&t).unwrap().find("a").unwrap().enabled);
    // Pad sync's rename at launch is picked up from the disk.
    std::fs::rename(mods.join("a.jar"), mods.join("a.jar.disabled")).unwrap();
    assert!(!content::scan(&t).unwrap().entries[0].enabled);
}

// ---- update ----

#[tokio::test]
async fn update_by_hash() {
    let server = MockServer::start().await;
    let (b1, b2, b3) = (b"a v1".to_vec(), b"a v2".to_vec(), b"a v3 beta".to_vec());
    let v1 = version(
        &server,
        "a",
        "a-v1",
        "release",
        "2026-10-01T00:00:00Z",
        &["fabric"],
        "a-1.jar",
        &b1,
        json!([]),
    );
    let v2 = version(
        &server,
        "a",
        "a-v2",
        "release",
        "2026-11-01T00:00:00Z",
        &["fabric"],
        "a-2.jar",
        &b2,
        json!([dep("n", "required")]),
    );
    let v3 = version(
        &server,
        "a",
        "a-v3",
        "beta",
        "2026-11-20T00:00:00Z",
        &["fabric"],
        "a-3.jar",
        &b3,
        json!([]),
    );
    mount(
        &server,
        &P {
            id: "a",
            ptype: "mod",
            versions: vec![v1.clone()],
        },
    )
    .await;
    serve_file(&server, "a-1.jar", &b1).await;
    serve_file(&server, "a-2.jar", &b2).await;
    simple_mod(&server, "n", json!([])).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    install(&api, &t, "a").await;
    set_enabled(&t, "a", false).unwrap();

    // Modrinth says the newest is a beta: our own choice over the project's versions keeps the release v2.
    server.reset().await;
    mount(
        &server,
        &P {
            id: "a",
            ptype: "mod",
            versions: vec![v3.clone(), v2.clone(), v1.clone()],
        },
    )
    .await;
    serve_file(&server, "a-2.jar", &b2).await;
    simple_mod(&server, "n", json!([])).await;
    Mock::given(method("POST"))
        .and(path("/version_files/update"))
        .and(wiremock::matchers::body_partial_json(json!({
            "hashes": [sha512(&b1)], "algorithm": "sha512", "loaders": ["fabric"], "game_versions": [MC]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(one(sha512(&b1), v3)))
        .mount(&server)
        .await;
    let ups = check_updates(&api, &t).await.unwrap();
    assert_eq!(ups.len(), 1);
    assert_eq!(ups[0].version.id, "a-v2");
    let items = apply_update(&api, &t, &ups).await.unwrap();
    assert_eq!(items.len(), 2, "the update and the dependency it brings");
    let mods = t.folder(Kind::Mod);
    assert_eq!(
        names(&mods),
        ["a-2.jar.disabled", "n.jar"],
        "still disabled; old file gone"
    );
    let rec = Record::load(&t).unwrap();
    let a = rec.find("a").unwrap();
    assert_eq!((a.version_id.as_str(), a.enabled), ("a-v2", false));
    assert!(rec.find("n").unwrap().dependency);

    // Up to date: Modrinth names the installed version.
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/version_files/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json({
            let mut m = one(sha512(&b2), v2.clone());
            m[sha512(b"jar of n")] = Value::Null;
            m
        }))
        .mount(&server)
        .await;
    // `null` is not a version: a parse error, never a panic.
    assert!(check_updates(&api, &t).await.is_err());
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/version_files/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(one(sha512(&b2), v2)))
        .mount(&server)
        .await;
    assert!(check_updates(&api, &t).await.unwrap().is_empty());
}

// ---- remove ----

#[tokio::test]
async fn remove_offers_orphaned_dependencies() {
    let server = MockServer::start().await;
    // a → b → c, and x → c.
    simple_mod(&server, "a", json!([dep("b", "required")])).await;
    simple_mod(&server, "b", json!([dep("c", "required")])).await;
    simple_mod(&server, "c", json!([])).await;
    simple_mod(&server, "x", json!([dep("c", "required")])).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    install(&api, &t, "a").await;
    install(&api, &t, "x").await;
    let mods = t.folder(Kind::Mod);
    std::fs::write(mods.join("local.jar"), b"mine").unwrap();
    assert_eq!(
        names(&mods),
        ["a.jar", "b.jar", "c.jar", "local.jar", "x.jar"]
    );

    let c = plan_remove(&t, "c").unwrap();
    assert_eq!(c.needed_by, ["Title b", "Title x"]);
    assert!(c.orphans.is_empty());

    let plan = plan_remove(&t, "a").unwrap();
    let orphans: Vec<&str> = plan.orphans.iter().map(|o| o.project_id.as_str()).collect();
    assert_eq!(orphans, ["b"], "c is still needed by x");
    let removed = apply_remove(&t, &plan, true).unwrap();
    assert_eq!(removed, ["a.jar", "b.jar"]);
    assert_eq!(names(&mods), ["c.jar", "local.jar", "x.jar"]);

    let plan = plan_remove(&t, "x").unwrap();
    assert_eq!(plan.orphans.len(), 1);
    // Without the orphans: c stays.
    apply_remove(&t, &plan, false).unwrap();
    assert_eq!(names(&mods), ["c.jar", "local.jar"]);
    let rec = Record::load(&t).unwrap();
    assert_eq!(rec.items.len(), 1);
    // A local file goes only when asked for by name.
    let plan = plan_remove(&t, "local.jar").unwrap();
    assert!(plan.entry.is_local());
    apply_remove(&t, &plan, true).unwrap();
    assert_eq!(names(&mods), ["c.jar"]);
    assert!(plan_remove(&t, "nothing").is_err());
}

#[test]
fn unknown_record_format_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    std::fs::create_dir_all(&t.dir).unwrap();
    std::fs::write(t.record_path(), r#"{"format": 2, "items": []}"#).unwrap();
    let e = Record::load(&t).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unsupported);
    assert!(content::scan(&t).is_err());
    assert!(set_enabled(&t, "x", true).is_err());
    assert_eq!(
        std::fs::read_to_string(t.record_path()).unwrap(),
        r#"{"format": 2, "items": []}"#
    );
}

/// A record from before the icon and the game versions loads (format 1, the fields optional), and is filled once
/// from Modrinth; an item then says whether it is made for the instance's game version.
#[tokio::test]
async fn an_old_record_loads_and_is_filled_once() {
    let server = MockServer::start().await;
    let api = api(&server);
    simple_mod(&server, "a", json!([])).await;
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let items = install(&api, &t, "a").await;
    assert_eq!(items[0].game_versions, [MC]);
    assert_eq!(items[0].made_for(&t), Some(true));
    // The same record as an older launcher wrote it: without the three fields.
    let mut old: Value = serde_json::from_slice(&std::fs::read(t.record_path()).unwrap()).unwrap();
    for item in old["items"].as_array_mut().unwrap() {
        let item = item.as_object_mut().unwrap();
        for k in ["icon_url", "game_versions", "loaders"] {
            item.remove(k);
        }
    }
    std::fs::write(t.record_path(), serde_json::to_vec(&old).unwrap()).unwrap();
    let loaded = Record::load(&t).unwrap();
    assert_eq!(loaded.format, 1);
    assert!(loaded.items[0].game_versions.is_empty() && loaded.items[0].icon_url.is_none());
    assert_eq!(loaded.items[0].made_for(&t), None);

    let v = version(
        &server,
        "a",
        "a1",
        "release",
        "2026-10-01T00:00:00Z",
        &["fabric"],
        "a.jar",
        b"jar of a",
        json!([]),
    );
    Mock::given(method("GET"))
        .and(path("/versions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([v])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/projects"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "id": "a", "slug": "a-slug", "title": "Title a", "description": "d",
            "icon_url": "https://cdn.modrinth.com/data/a/icon.png", "project_type": "mod", "downloads": 5
        }])))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(fill_record(&api, &t).await.unwrap(), 1);
    // Filled: a second call asks nothing (the mocks expect one call each).
    assert_eq!(fill_record(&api, &t).await.unwrap(), 0);
    let filled = Record::load(&t).unwrap();
    let item = &filled.items[0];
    assert_eq!(item.game_versions, [MC]);
    assert_eq!(item.loaders, ["fabric"]);
    assert_eq!(
        item.icon_url.as_deref(),
        Some("https://cdn.modrinth.com/data/a/icon.png")
    );
    // After a version change the same item is made for another game version.
    let other = Target::new(t.dir.clone(), "26.4", true);
    assert_eq!(item.made_for(&other), Some(false));
}

// ---- the compatibility solver, on the Deck's real case (fabric.mod.json fixtures) ----

mod solver {
    use super::*;
    use crate::modcheck::{self, testjar};

    /// A fixture's value with its version (and optionally its `breaks` on one id) changed: versions of which no
    /// real file was read are made from the nearest real one, and say so.
    fn made(set: &str, name: &str, version: &str, breaks: Option<(&str, &str)>) -> Vec<u8> {
        let path = testjar::fixtures().join(set).join(format!("{name}.json"));
        let mut v: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        v["fabric.mod.json"]["version"] = json!(version);
        if let Some((id, pred)) = breaks {
            v["fabric.mod.json"]["breaks"][id] = json!(pred);
        }
        testjar::jar_of(&v)
    }

    struct V {
        id: &'static str,
        number: &'static str,
        vtype: &'static str,
        date: &'static str,
        file: &'static str,
        body: Vec<u8>,
        deps: Value,
    }

    async fn project(server: &MockServer, id: &'static str, title: &str, vs: Vec<V>) {
        let mut versions = Vec::new();
        for x in &vs {
            let mut v = version(
                server,
                id,
                x.id,
                x.vtype,
                x.date,
                &["fabric"],
                x.file,
                &x.body,
                x.deps.clone(),
            );
            v["version_number"] = json!(x.number);
            versions.push(v);
            serve_file(server, x.file, &x.body).await;
        }
        let proj = json!({
            "id": id, "slug": title.to_lowercase().replace(' ', "-"), "title": title,
            "description": "d", "icon_url": null, "project_type": "mod", "downloads": 5
        });
        Mock::given(method("GET"))
            .and(path(format!("/project/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(&proj))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/project/{id}/version")))
            .respond_with(ResponseTemplate::new(200).set_body_json(&versions))
            .mount(server)
            .await;
        for v in &versions {
            Mock::given(method("GET"))
                .and(path(format!("/version/{}", v["id"].as_str().unwrap())))
                .respond_with(ResponseTemplate::new(200).set_body_json(v))
                .mount(server)
                .await;
        }
    }

    /// Sodium (0.9.2, 0.9.3, a 0.9.4 beta), Iris 1.11.7 (pinning Sodium 0.9.2, as on Modrinth) and More Culling
    /// (1.9.2 real; 1.9.1 as strict, 1.9.0 made fine with Sodium 0.9.2 when `culling_fix`).
    async fn deck_projects(server: &MockServer, culling_fix: bool, old_sodium: bool) {
        let mut sodium = vec![
            V {
                id: "B2hHu7Uv",
                number: "mc26.3-0.9.4-beta.2-fabric",
                vtype: "beta",
                date: "2026-11-24T00:00:00Z",
                file: "sodium-fabric-0.9.4-beta.2+mc26.3.jar",
                body: made(
                    "deck",
                    "sodium-fabric-0.9.3+mc26.3",
                    "0.9.4-beta.2+mc26.3",
                    None,
                ),
                deps: json!([]),
            },
            V {
                id: "tFcTKXDx",
                number: "mc26.3-0.9.3-fabric",
                vtype: "release",
                date: "2026-11-21T00:00:00Z",
                file: "sodium-fabric-0.9.3+mc26.3.jar",
                body: testjar::fixture_jar("deck", "sodium-fabric-0.9.3+mc26.3"),
                deps: json!([]),
            },
        ];
        if old_sodium {
            sodium.push(V {
                id: "bAZQdGpg",
                number: "mc26.3-0.9.2-fabric",
                vtype: "release",
                date: "2026-09-15T00:00:00Z",
                file: "sodium-fabric-0.9.2+mc26.3.jar",
                body: testjar::fixture_jar("prism", "sodium-fabric-0.9.2+mc26.3"),
                deps: json!([]),
            });
        }
        project(server, "AANobbMI", "Sodium", sodium).await;
        project(
            server,
            "YL57xq9U",
            "Iris",
            vec![V {
                id: "vTN4NRGW",
                number: "1.11.7+26.3-fabric",
                vtype: "release",
                date: "2026-09-30T00:00:00Z",
                file: "iris-fabric-1.11.7+mc26.3.jar",
                body: testjar::fixture_jar("deck", "iris-fabric-1.11.7+mc26.3"),
                deps: json!([{"version_id": "bAZQdGpg", "project_id": "AANobbMI", "file_name": null,
                              "dependency_type": "required"}]),
            }],
        )
        .await;
        let old_breaks = if culling_fix {
            "<0.9.0"
        } else {
            "<=0.9.3-beta.1"
        };
        project(
            server,
            "51shyZVL",
            "More Culling",
            vec![
                V {
                    id: "loquqFkT",
                    number: "1.9.2",
                    vtype: "release",
                    date: "2026-11-08T00:00:00Z",
                    file: "moreculling-fabric-26.3-1.9.2.jar",
                    body: testjar::fixture_jar("deck", "moreculling-fabric-26.3-1.9.2"),
                    deps: json!([]),
                },
                V {
                    id: "5jIORlSK",
                    number: "1.9.1",
                    vtype: "release",
                    date: "2026-11-01T00:00:00Z",
                    file: "moreculling-fabric-26.3-1.9.1.jar",
                    body: made("deck", "moreculling-fabric-26.3-1.9.2", "1.9.1", None),
                    deps: json!([]),
                },
                V {
                    id: "t7vAlfgO",
                    number: "1.9.0",
                    vtype: "release",
                    date: "2026-10-03T00:00:00Z",
                    file: "moreculling-fabric-26.3-1.9.0.jar",
                    body: made(
                        "deck",
                        "moreculling-fabric-26.3-1.9.2",
                        "1.9.0",
                        Some(("sodium", old_breaks)),
                    ),
                    deps: json!([]),
                },
            ],
        )
        .await;
    }

    /// The Deck's folder: its other mods as local jars (Fabric API and the rest of the pack), then Sodium and
    /// More Culling from Modrinth (newest releases, as the pack put them there).
    async fn deck(
        server: &MockServer,
        culling_fix: bool,
        old_sodium: bool,
    ) -> (tempfile::TempDir, Modrinth, Target) {
        let dir = tempfile::tempdir().unwrap();
        let mut t = target(dir.path());
        t.loader_version = Some("0.20.1".into());
        t.java = Some(25);
        let mods = t.folder(Kind::Mod);
        let all = testjar::write_set("deck", &mods);
        for f in all {
            if f.starts_with("sodium") || f.starts_with("iris") || f.starts_with("moreculling") {
                std::fs::remove_file(mods.join(f)).unwrap();
            }
        }
        deck_projects(server, culling_fix, old_sodium).await;
        let api = api(server);
        install(&api, &t, "AANobbMI").await;
        install(&api, &t, "51shyZVL").await;
        (dir, api, t)
    }

    fn on_disk(t: &Target) -> Vec<String> {
        let mut v: Vec<String> = names(&t.folder(Kind::Mod))
            .into_iter()
            .filter(|n| {
                n.starts_with("sodium") || n.starts_with("iris") || n.starts_with("moreculling")
            })
            .collect();
        v.sort();
        v
    }

    fn clean(t: &Target) -> Vec<modcheck::Finding> {
        modcheck::check(&modcheck::scan_dir(&t.folder(Kind::Mod)), &t.env())
    }

    #[tokio::test]
    async fn adding_iris_beside_the_decks_sodium_steps_sodium_and_more_culling_back() {
        let server = MockServer::start().await;
        let (_d, api, t) = deck(&server, true, true).await;
        assert_eq!(clean(&t), vec![]);
        let plan = plan_install(&api, &t, "YL57xq9U").await.unwrap();
        let done = apply_install_solved(&api, &t, &plan, &|_, _| {})
            .await
            .unwrap();
        assert_eq!(
            on_disk(&t),
            [
                "iris-fabric-1.11.7+mc26.3.jar",
                "moreculling-fabric-26.3-1.9.0.jar",
                "sodium-fabric-0.9.2+mc26.3.jar"
            ]
        );
        assert_eq!(clean(&t), vec![]);
        let steps: Vec<(&str, &str, &str)> = (done.steps.iter())
            .map(|s| (s.title.as_str(), s.from.as_str(), s.to.as_str()))
            .collect();
        assert!(
            steps.contains(&("Sodium", "mc26.3-0.9.3-fabric", "mc26.3-0.9.2-fabric")),
            "{steps:?}"
        );
        assert!(
            steps.contains(&("More Culling", "1.9.2", "1.9.0")),
            "{steps:?}"
        );
        // The record names what is on disk; the replaced files are kept as previous, outside mods/.
        let rec = Record::load(&t).unwrap();
        let sodium = rec.find("AANobbMI").unwrap();
        assert_eq!(sodium.file_name, "sodium-fabric-0.9.2+mc26.3.jar");
        assert_eq!(
            sodium.previous.as_ref().unwrap().file_name,
            "sodium-fabric-0.9.3+mc26.3.jar"
        );
        assert!(
            t.dir
                .join(".pgl-previous/mods/sodium-fabric-0.9.3+mc26.3.jar")
                .is_file()
        );
        assert!(
            !names(&t.folder(Kind::Mod))
                .iter()
                .any(|n| n.starts_with(".pgl-staging"))
        );
        // „Przywróć poprzednią” brings 0.9.3 back (and keeps 0.9.2 in turn).
        let back = restore_previous(&t, "AANobbMI").unwrap();
        assert_eq!(back.file_name, "sodium-fabric-0.9.3+mc26.3.jar");
        assert!(on_disk(&t).contains(&"sodium-fabric-0.9.3+mc26.3.jar".to_string()));
        assert_eq!(
            Record::load(&t)
                .unwrap()
                .find("AANobbMI")
                .unwrap()
                .previous
                .as_ref()
                .unwrap()
                .file_name,
            "sodium-fabric-0.9.2+mc26.3.jar"
        );
        assert!(!clean(&t).is_empty());
    }

    /// The Deck's conflict with the mod that has to go named as the pad jar: the solver never offers disabling
    /// the launcher's own mod (it is put back on every start; a fix would loop).
    #[tokio::test]
    async fn a_fix_never_disables_the_pad_jar() {
        let server = MockServer::start().await;
        let (_d, api, t) = deck(&server, false, true).await;
        let mods = t.folder(Kind::Mod);
        std::fs::write(
            mods.join("iris-fabric-1.11.7+mc26.3.jar"),
            testjar::fixture_jar("deck", "iris-fabric-1.11.7+mc26.3"),
        )
        .unwrap();
        let pad = format!("{}0.1.0.jar", crate::pad::PREFIX);
        std::fs::rename(
            mods.join("moreculling-fabric-26.3-1.9.2.jar"),
            mods.join(&pad),
        )
        .unwrap();
        if let Ok(Some(fix)) = solve::propose(&api, &t).await {
            assert!(fix.disables.iter().all(|(f, _)| f != &pad), "{fix:?}");
        }
        assert!(mods.join(&pad).is_file());
    }

    /// A solver past its download budget refuses with its own error and leaves nothing behind: no staged file,
    /// the folder as it was.
    #[tokio::test]
    async fn the_solver_stops_at_its_download_budget() {
        let server = MockServer::start().await;
        let (_d, api, t) = deck(&server, true, true).await;
        let before = names(&t.folder(Kind::Mod));
        let plan = plan_install(&api, &t, "YL57xq9U").await.unwrap();
        solve::TEST_BUDGET.with(|b| b.set(Some((1, Duration::from_secs(60)))));
        let done = apply_install_solved(&api, &t, &plan, &|_, _| {}).await;
        solve::TEST_BUDGET.with(|b| b.set(None));
        assert!(
            matches!(done, Err(crate::Error::SolverBudget { .. })),
            "{:?}",
            done.map(|a| a.steps)
        );
        assert_eq!(names(&t.folder(Kind::Mod)), before);
    }

    #[tokio::test]
    async fn the_decks_folder_gets_a_fix_and_the_fix_makes_it_load() {
        let server = MockServer::start().await;
        // The Deck as it is: More Culling has no version that works with Sodium 0.9.2.
        let (_d, api, t) = deck(&server, false, true).await;
        // Iris put there by hand beside the newest releases (how the Deck got it does not matter).
        std::fs::write(
            t.folder(Kind::Mod).join("iris-fabric-1.11.7+mc26.3.jar"),
            testjar::fixture_jar("deck", "iris-fabric-1.11.7+mc26.3"),
        )
        .unwrap();
        let found = clean(&t);
        assert_eq!(found.len(), 1, "{found:?}");
        let fix = solve::propose(&api, &t).await.unwrap().unwrap();
        assert_eq!(
            (fix.steps.iter())
                .map(|s| (s.title.as_str(), s.to.as_str()))
                .collect::<Vec<_>>(),
            [("Sodium", "mc26.3-0.9.2-fabric")]
        );
        assert_eq!(
            fix.disables,
            [(
                "moreculling-fabric-26.3-1.9.2.jar".to_string(),
                "More Culling".to_string()
            )]
        );
        // Nothing changed by the proposal: no staging file, the same folder.
        assert!(
            !names(&t.folder(Kind::Mod))
                .iter()
                .any(|n| n.starts_with('.'))
        );
        assert_eq!(clean(&t).len(), 1);
        let done = solve::apply_fix(&api, &t, &fix).await.unwrap();
        assert_eq!(done.disabled, ["More Culling"]);
        assert_eq!(clean(&t), vec![]);
        assert!(
            names(&t.folder(Kind::Mod))
                .contains(&"moreculling-fabric-26.3-1.9.2.jar.disabled".to_string())
        );
        // An update offered afterwards (Sodium 0.9.3, newer) is not made: it breaks Iris again.
        // (Modrinth's lookup by hash would name it; the update itself is what is checked here.)
        let item = Record::load(&t).unwrap().find("AANobbMI").unwrap().clone();
        let newer = api.version("tFcTKXDx").await.unwrap().unwrap();
        let sodium = vec![Update {
            item,
            file: newer.primary_file().unwrap().clone(),
            version: newer,
        }];
        // The preview says so before anything changes: held back, with the mod it does not work with.
        let pre = preview_updates(&api, &t, &sodium).await.unwrap();
        assert_eq!(pre.kept.len(), 1, "{pre:?}");
        assert!(pre.kept[0].because.starts_with("Iris"), "{pre:?}");
        assert!(pre.items.is_empty(), "{pre:?}");
        assert!(
            !names(&t.folder(Kind::Mod))
                .iter()
                .any(|n| n.starts_with('.'))
        );
        let done = apply_update_solved(&api, &t, &sodium).await.unwrap();
        assert_eq!(done.kept.len(), 1, "{done:?}");
        assert!(on_disk(&t).contains(&"sodium-fabric-0.9.2+mc26.3.jar".to_string()));
        assert_eq!(clean(&t), vec![]);
    }

    #[tokio::test]
    async fn no_version_that_works_refuses_and_leaves_nothing() {
        let server = MockServer::start().await;
        let (_d, api, t) = deck(&server, false, false).await;
        let before = (names(&t.folder(Kind::Mod)), Record::load(&t).unwrap());
        let plan = plan_install(&api, &t, "YL57xq9U").await.unwrap();
        let e = apply_install_solved(&api, &t, &plan, &|_, _| {})
            .await
            .unwrap_err();
        match &e {
            crate::Error::Incompatible { by, other } => {
                assert!(
                    by.starts_with("Sodium 0.9.3") && other.starts_with("Iris 1.11.7"),
                    "{e}"
                )
            }
            other => panic!("{other}"),
        }
        assert_eq!(e.kind(), ErrorKind::Unsupported);
        assert_eq!(
            (names(&t.folder(Kind::Mod)), Record::load(&t).unwrap()),
            before
        );
    }
}

/// A commit that fails half way (the second of two disables finds its file gone) undoes the renames it made:
/// the folder and the record stay as they were, never half changed.
#[test]
fn a_failed_commit_leaves_the_folder_and_the_record_as_they_were() {
    let tmp = tempfile::tempdir().unwrap();
    let t = target(tmp.path());
    let mods = t.folder(Kind::Mod);
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::write(mods.join("a.jar"), b"a").unwrap();
    std::fs::write(mods.join("b.jar"), b"b").unwrap();
    let scan = content::scan(&t).unwrap();
    let pick = |n: &str| {
        scan.entries
            .iter()
            .find(|e| e.file_name == n)
            .cloned()
            .unwrap()
    };
    let disables = vec![pick("a.jar"), pick("b.jar")];
    std::fs::remove_file(mods.join("b.jar")).unwrap();
    let solution = solve::Solution {
        changes: Vec::new(),
        disables,
        steps: Vec::new(),
        kept: Vec::new(),
        rejected: ops::Staged(Vec::new()),
    };
    assert!(ops::commit(&t, &scan, Vec::new(), solution, Vec::new()).is_err());
    let mut names: Vec<String> = std::fs::read_dir(&mods)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["a.jar"]);
    assert!(!t.record_path().exists());
}

/// Resource packs from 1.6.1 and 13w24a on; texture packs before (and Beta, Alpha, Classic, pre-Classic): a
/// Modrinth resource pack is refused there with the reason.
#[test]
fn resource_packs_start_at_1_6_1() {
    for yes in [
        "1.6.1",
        "1.6.4",
        "1.12.2",
        "26.3",
        "13w24a",
        "14w02a",
        "26.4-snapshot-1",
        "1.14-pre1",
    ] {
        assert!(super::resource_packs_supported(yes), "{yes}");
    }
    for no in [
        "1.5.2",
        "1.0",
        "b1.7.3",
        "a1.2.6",
        "c0.30_01c",
        "rd-132211",
        "inf-20100618",
        "13w23b",
        "12w50a",
    ] {
        assert!(!super::resource_packs_supported(no), "{no}");
    }
    let t = super::Target::new("/x", "b1.7.3", false);
    assert!(matches!(
        t.loader_for(super::Kind::ResourcePack),
        Err(crate::Error::Unsupported(m)) if m.contains("texture packs")
    ));
    assert_eq!(
        super::Target::new("/x", "1.12.2", false)
            .loader_for(super::Kind::ResourcePack)
            .unwrap(),
        "minecraft"
    );
}

/// A game made from a Modrinth modpack wears the pack's own icon: the project's `icon_url` is read
/// from Modrinth's file host; no icon, no project and an icon on another host give nothing to wear (the last as an
/// error: the host rule holds for icons too).
#[tokio::test]
async fn a_projects_icon_comes_from_its_icon_url_on_modrinths_file_host_only() {
    let server = MockServer::start().await;
    let api = api(&server);
    let png = b"\x89PNG fake icon".to_vec();
    let proj = |id: &str, icon: Value| json!({"id": id, "slug": id, "title": id, "project_type": "modpack", "icon_url": icon});
    let cases = [
        (
            "withicon",
            json!(format!("{}/files/icon.png", server.uri())),
        ),
        ("noicon", Value::Null),
        ("emptyicon", json!("")),
        ("elsewhere", json!("https://example.com/icon.png")),
    ];
    for (id, icon) in cases {
        Mock::given(method("GET"))
            .and(path(format!("/project/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(proj(id, icon)))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/project/gone"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    serve_file(&server, "icon.png", &png).await;
    assert_eq!(api.project_icon("withicon").await.unwrap(), Some(png));
    assert_eq!(api.project_icon("noicon").await.unwrap(), None);
    assert_eq!(api.project_icon("emptyicon").await.unwrap(), None);
    assert_eq!(api.project_icon("gone").await.unwrap(), None);
    assert!(api.project_icon("elsewhere").await.is_err());
    // Too big an icon is refused, not cut.
    Mock::given(method("GET"))
        .and(path("/project/huge"))
        .respond_with(ResponseTemplate::new(200).set_body_json(proj(
            "huge",
            json!(format!("{}/files/huge.png", server.uri())),
        )))
        .mount(&server)
        .await;
    serve_file(
        &server,
        "huge.png",
        &vec![0u8; (api::ICON_MAX + 1) as usize],
    )
    .await;
    assert!(api.project_icon("huge").await.is_err());
}

// ---- Quilt ----

/// A Quilt game takes a mod's Quilt or Fabric build (Quilt runs both): search asks for either loader in one facet
/// group (an OR), the version list and the update check name both, and a Quilt-only build fits a Quilt game but never
/// a Fabric one. Shader packs stay Iris's.
#[tokio::test]
async fn a_quilt_game_takes_quilt_and_fabric_builds() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .and(query_param(
            "facets",
            r#"[["project_type:mod"],["versions:26.3"],["categories:quilt","categories:fabric"]]"#,
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"hits": [], "offset": 0, "limit": 20, "total_hits": 0})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/project/abc/version"))
        .and(query_param("loaders", r#"["quilt","fabric"]"#))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let mut quilt = target(dir.path());
    quilt.quilt = true;
    let fabric = target(dir.path());
    let m = api(&server);
    m.search(&quilt, &SearchQuery::new("", Kind::Mod))
        .await
        .unwrap();
    m.project_versions("abc", Kind::Mod, &quilt).await.unwrap();
    assert_eq!(quilt.loaders_for(Kind::Mod).unwrap(), ["quilt", "fabric"]);
    assert_eq!(quilt.loaders_for(Kind::Shader).unwrap(), ["iris"]);
    assert_eq!(fabric.loaders_for(Kind::Mod).unwrap(), ["fabric"]);
    let only_quilt: Version = serde_json::from_value(version(
        &server,
        "abc",
        "q1",
        "release",
        "2026-12-01T00:00:00Z",
        &["quilt"],
        "q.jar",
        b"q",
        json!([]),
    ))
    .unwrap();
    let only_fabric: Version = serde_json::from_value(version(
        &server,
        "abc",
        "f1",
        "release",
        "2026-12-01T00:00:00Z",
        &["fabric"],
        "f.jar",
        b"f",
        json!([]),
    ))
    .unwrap();
    assert!(pick::fits(&only_quilt, Kind::Mod, &quilt));
    assert!(pick::fits(&only_fabric, Kind::Mod, &quilt));
    assert!(!pick::fits(&only_quilt, Kind::Mod, &fabric));
    assert!(pick::fits(&only_fabric, Kind::Mod, &fabric));
}

// ---- NeoForge games (NeoForge's mod browser in 1.0) ----

mod neoforge {
    use super::*;
    use crate::modcheck::testjar;

    fn neo(dir: &Path) -> Target {
        let mut t = Target::new(dir.join("inst"), MC, false);
        t.neoforge = true;
        t
    }

    /// A jar with a `fabric.mod.json` (as a universal jar for both loaders carries one).
    fn fabric_jar(id: &str, breaks: Option<&str>) -> Vec<u8> {
        let mut m = json!({"schemaVersion": 1, "id": id, "version": "1.0.0", "depends": {"fabric-api": "*"}});
        if let Some(b) = breaks {
            m["breaks"] = json!({ b: "*" });
        }
        testjar::jar_of(&json!({ "fabric.mod.json": m }))
    }

    /// One version per project, `loaders` and `deps` as given; its file served.
    async fn one_version(
        server: &MockServer,
        id: &'static str,
        loaders: &[&str],
        body: &[u8],
        deps: Value,
    ) {
        let file = format!("{id}.jar");
        let v = version(
            server,
            id,
            &format!("{id}1"),
            "release",
            "2026-10-01T00:00:00Z",
            loaders,
            &file,
            body,
            deps,
        );
        mount(
            server,
            &P {
                id,
                ptype: "mod",
                versions: vec![v],
            },
        )
        .await;
        serve_file(server, &file, body).await;
    }

    #[test]
    fn a_forge_instance_lists_forge_mods_and_no_shaders() {
        let dir = tempfile::tempdir().unwrap();
        let layout = crate::Layout::new(dir.path());
        let cfg = crate::InstanceConfig {
            forge: Some("1.20.1-47.4.28".into()),
            ..crate::InstanceConfig::new("f", "1.20.1")
        };
        let mut t = Target::new(dir.path(), "1.20.1", false);
        t.set_loader(&layout, &cfg);
        assert!(t.forge && !t.fabric && !t.neoforge && t.modded());
        assert_eq!(t.loader_version, None);
        assert_eq!(t.loaders_for(Kind::Mod).unwrap(), ["forge"]);
        // Iris, the shader loader, has no Forge build: shader packs are refused, not installed without a loader.
        assert!(matches!(
            t.loaders_for(Kind::Shader),
            Err(crate::Error::Unsupported(_))
        ));
        assert_eq!(t.loaders_for(Kind::ResourcePack).unwrap(), ["minecraft"]);
        // A Forge game with a shader loader of its own (a modpack's) takes the packs that loader runs.
        t.shader_loader = Some(crate::packopts::ShaderLoader::Oculus);
        assert_eq!(t.loaders_for(Kind::Shader).unwrap(), ["iris"]);
        t.shader_loader = Some(crate::packopts::ShaderLoader::OptiFine);
        assert_eq!(t.loaders_for(Kind::Shader).unwrap(), ["optifine"]);
    }

    #[test]
    fn a_neoforge_instance_lists_neoforge_mods_and_iris_shaders() {
        let dir = tempfile::tempdir().unwrap();
        let t = neo(dir.path());
        assert_eq!(t.loaders_for(Kind::Mod).unwrap(), ["neoforge"]);
        assert_eq!(t.loaders_for(Kind::Shader).unwrap(), ["iris"]);
        assert_eq!(t.loaders_for(Kind::ResourcePack).unwrap(), ["minecraft"]);
        assert!(t.modded());
        // From the instance's config: NeoForge wins over a stale Fabric loader, and no Fabric level is read.
        let layout = crate::Layout::new(dir.path());
        let cfg = crate::InstanceConfig {
            neoforge: Some("26.3.0.119".into()),
            fabric_loader: Some("0.18.1".into()),
            ..crate::InstanceConfig::new("nf", MC)
        };
        let mut from = Target::new(dir.path(), MC, true);
        from.set_loader(&layout, &cfg);
        assert!(from.neoforge && !from.fabric && !from.quilt);
        assert_eq!(from.loader_version, None);
        let vanilla = crate::InstanceConfig::new("v", MC);
        from.set_loader(&layout, &vanilla);
        assert!(!from.modded());
    }

    /// Search on a NeoForge game asks Modrinth for NeoForge builds; shader packs for Iris, as on Fabric.
    #[tokio::test]
    async fn search_asks_for_neoforge_builds() {
        let server = MockServer::start().await;
        for facets in [
            r#"[["project_type:mod"],["versions:26.3"],["categories:neoforge"]]"#,
            r#"[["project_type:shader"],["versions:26.3"],["categories:iris"]]"#,
        ] {
            Mock::given(method("GET"))
                .and(path("/search"))
                .and(query_param("facets", facets))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(
                        json!({"hits": [], "offset": 0, "limit": 20, "total_hits": 0}),
                    ),
                )
                .expect(1)
                .mount(&server)
                .await;
        }
        let api = api(&server);
        let dir = tempfile::tempdir().unwrap();
        let t = neo(dir.path());
        for kind in [Kind::Mod, Kind::Shader] {
            api.search(&t, &SearchQuery::new("x", kind)).await.unwrap();
        }
    }

    /// Controlify's case on NeoForge: its newest version is Fabric-only (skipped), the universal one names Fabric API
    /// (a Fabric-only project: not needed on NeoForge) and YACL (for both: planned). Its jar's `fabric.mod.json`
    /// requires Fabric API and breaks YACL; NeoForge never reads it, so the solver does not judge it there (on Fabric
    /// the same install is refused).
    #[tokio::test]
    async fn a_universal_jar_installs_with_only_its_neoforge_dependencies() {
        let server = MockServer::start().await;
        one_version(&server, "fapi", &["fabric"], b"fabric api", json!([])).await;
        let yacl = fabric_jar("yacl", None);
        one_version(&server, "yacl", &["fabric", "neoforge"], &yacl, json!([])).await;
        let ctl = fabric_jar("ctl", Some("yacl"));
        let fabric_only = version(
            &server,
            "ctl",
            "ctl-f",
            "release",
            "2026-11-01T00:00:00Z",
            &["fabric"],
            "ctl-fabric.jar",
            b"fabric only",
            json!([]),
        );
        let universal = version(
            &server,
            "ctl",
            "ctl-u",
            "release",
            "2026-10-01T00:00:00Z",
            &["fabric", "neoforge"],
            "ctl.jar",
            &ctl,
            json!([dep("fapi", "required"), dep("yacl", "required")]),
        );
        mount(
            &server,
            &P {
                id: "ctl",
                ptype: "mod",
                versions: vec![fabric_only, universal],
            },
        )
        .await;
        serve_file(&server, "ctl.jar", &ctl).await;
        let api = api(&server);
        let dir = tempfile::tempdir().unwrap();
        let t = neo(dir.path());
        let plan = plan_install(&api, &t, "ctl").await.unwrap();
        assert_eq!(plan.problems, []);
        let got: Vec<(&str, &str)> = (plan.items.iter())
            .map(|p| (p.project.id.as_str(), p.version.id.as_str()))
            .collect();
        assert_eq!(got, [("ctl", "ctl-u"), ("yacl", "yacl1")]);
        let done = apply_install_solved(&api, &t, &plan, &|_, _| {})
            .await
            .unwrap();
        assert!(done.steps.is_empty() && done.kept.is_empty(), "{done:?}");
        assert_eq!(names(&t.folder(Kind::Mod)), ["ctl.jar", "yacl.jar"]);
        // The same plan on a Fabric game: the jar's `breaks` stops it (the Fabric check still runs there).
        let fdir = tempfile::tempdir().unwrap();
        let f = Target::new(fdir.path().join("inst"), MC, true);
        let e = apply_install_solved(&api, &f, &plan, &|_, _| {})
            .await
            .unwrap_err();
        assert!(matches!(e, crate::Error::Incompatible { .. }), "{e}");
    }

    /// Shader packs on NeoForge: Iris's NeoForge build is offered beside the pack where Modrinth has one; where it
    /// has none (26.4) the pack is refused before anything is planned, in words that say why.
    #[tokio::test]
    async fn a_shader_pack_on_neoforge_needs_iris_for_neoforge() {
        let server = MockServer::start().await;
        let body = b"shader zip".to_vec();
        let mut sv = version(
            &server,
            "shp",
            "shp1",
            "release",
            "2026-10-01T00:00:00Z",
            &["iris", "optifine"],
            "shp.zip",
            &body,
            json!([]),
        );
        sv["loaders"] = json!(["iris", "optifine"]);
        mount(
            &server,
            &P {
                id: "shp",
                ptype: "shader",
                versions: vec![sv],
            },
        )
        .await;
        serve_file(&server, "shp.zip", &body).await;
        // Iris for Fabric only first.
        one_version(
            &server,
            IRIS_PROJECT,
            &["fabric"],
            b"iris fabric",
            json!([]),
        )
        .await;
        let api = api(&server);
        let dir = tempfile::tempdir().unwrap();
        let t = neo(dir.path());
        assert!(!shader_loader_ready(&api, &t).await.unwrap());
        let e = plan_install(&api, &t, "shp").await.unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Unsupported);
        assert!(e.to_string().contains("NeoForge"), "{e}");
        // The Fabric game gets the offer as before.
        let f = target(dir.path());
        let plan = plan_install(&api, &f, "shp").await.unwrap();
        assert_eq!(plan.offers.len(), 1);
        // Iris gets a NeoForge build: offered on NeoForge too, and that is the build it plans.
        server.reset().await;
        mount(
            &server,
            &P {
                id: "shp",
                ptype: "shader",
                versions: vec![{
                    let mut v = version(
                        &server,
                        "shp",
                        "shp1",
                        "release",
                        "2026-10-01T00:00:00Z",
                        &["iris"],
                        "shp.zip",
                        &body,
                        json!([]),
                    );
                    v["loaders"] = json!(["iris", "optifine"]);
                    v
                }],
            },
        )
        .await;
        let iris_f = version(
            &server,
            IRIS_PROJECT,
            "iris-f",
            "release",
            "2026-11-01T00:00:00Z",
            &["fabric"],
            "iris-fabric.jar",
            b"f",
            json!([]),
        );
        let iris_n = version(
            &server,
            IRIS_PROJECT,
            "iris-n",
            "release",
            "2026-10-01T00:00:00Z",
            &["neoforge"],
            "iris-neoforge.jar",
            b"n",
            json!([]),
        );
        mount(
            &server,
            &P {
                id: IRIS_PROJECT,
                ptype: "mod",
                versions: vec![iris_f, iris_n],
            },
        )
        .await;
        assert!(shader_loader_ready(&api, &t).await.unwrap());
        let plan = plan_install(&api, &t, "shp").await.unwrap();
        assert_eq!(plan.offers.len(), 1, "{:?}", plan.offers);
        assert_eq!(plan.offers[0].project, IRIS_PROJECT);
        let iris = plan_install(&api, &t, IRIS_PROJECT).await.unwrap();
        assert_eq!(iris.items[0].version.id, "iris-n");
        // A hand-placed Iris jar (NeoForge metadata only) counts as Iris: no offer, no question to Modrinth.
        std::fs::create_dir_all(t.folder(Kind::Mod)).unwrap();
        std::fs::write(
            t.folder(Kind::Mod).join("iris-hand.jar"),
            testjar::zip_stored(&[(
                crate::pad::NEOFORGE_MODS_TOML.into(),
                b"[[mods]]\nmodId = \"iris\"\n".to_vec(),
            )]),
        )
        .unwrap();
        let plan = plan_install(&api, &t, "shp").await.unwrap();
        assert!(plan.offers.is_empty(), "{:?}", plan.offers);
    }
}

/// A resource pack's update has a new file name: the game's list keeps it on in its place; removing it takes it off
/// the list (the player's other packs and every other line stay).
#[tokio::test]
async fn an_updated_resource_pack_stays_on_in_its_place_and_a_removed_one_leaves_the_list() {
    let server = MockServer::start().await;
    let (b1, b2) = (b"fresh v1".to_vec(), b"fresh v2".to_vec());
    let v = |id: &str, date: &str, file: &str, body: &[u8]| {
        version(
            &server,
            "fresh",
            id,
            "release",
            date,
            &["minecraft"],
            file,
            body,
            json!([]),
        )
    };
    let (v1, v2) = (
        v("f1", "2026-10-01T00:00:00Z", "Fresh-1.zip", &b1),
        v("f2", "2026-11-01T00:00:00Z", "Fresh-2.zip", &b2),
    );
    let p = |versions| P {
        id: "fresh",
        ptype: "resourcepack",
        versions,
    };
    mount(&server, &p(vec![v1.clone()])).await;
    serve_file(&server, "Fresh-1.zip", &b1).await;
    let api = api(&server);
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    install(&api, &t, "fresh").await;
    let opts = t.game_dir.join("options.txt");
    std::fs::write(
        &opts,
        "lang:pl_pl\r\nresourcePacks:[\"vanilla\",\"file/Fresh-1.zip\",\"file/Mine.zip\"]\r\n",
    )
    .unwrap();

    server.reset().await;
    mount(&server, &p(vec![v2.clone(), v1.clone()])).await;
    serve_file(&server, "Fresh-2.zip", &b2).await;
    Mock::given(method("POST"))
        .and(path("/version_files/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(one(sha512(&b1), v2)))
        .mount(&server)
        .await;
    let ups = check_updates(&api, &t).await.unwrap();
    assert_eq!(ups.len(), 1);
    apply_update(&api, &t, &ups).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(&opts).unwrap(),
        "lang:pl_pl\r\nresourcePacks:[\"vanilla\",\"file/Fresh-2.zip\",\"file/Mine.zip\"]\r\n"
    );
    let plan = plan_remove(&t, "Fresh-2.zip").unwrap();
    apply_remove(&t, &plan, false).unwrap();
    assert_eq!(
        std::fs::read_to_string(&opts).unwrap(),
        "lang:pl_pl\r\nresourcePacks:[\"vanilla\",\"file/Mine.zip\"]\r\n"
    );
}

/// A crash between a mod's download and its rename leaves `.pgl-staging.<pid>.<n>.<name>`; the next stage in that
/// folder clears another process's old ones and nothing else.
#[test]
fn a_crashs_staged_files_are_cleared_by_the_next_stage() {
    let dir = tempfile::tempdir().unwrap();
    let other = std::process::id().wrapping_add(1);
    let old = dir
        .path()
        .join(format!(".pgl-staging.{other}.3.sodium.jar"));
    let recent = dir.path().join(format!(".pgl-staging.{other}.4.iris.jar"));
    let own = dir
        .path()
        .join(format!(".pgl-staging.{}.5.lithium.jar", std::process::id()));
    let mod_file = dir.path().join("sodium.jar");
    for f in [&old, &recent, &own, &mod_file] {
        std::fs::write(f, b"jar").unwrap();
    }
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    for f in [&old, &own, &mod_file] {
        std::fs::OpenOptions::new()
            .write(true)
            .open(f)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
    }
    assert_eq!(super::ops::remove_orphan_stages(dir.path()), 1);
    assert!(!old.exists());
    assert!(recent.exists() && own.exists() && mod_file.exists());
}
