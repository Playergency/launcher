//! End-to-end tests of the `pgl` binary against a wiremock server (debug builds honour
//! `PGL_ENDPOINTS_BASE`). Environment is set on the child `Command` only.

use assert_cmd::Command;
use pgl_core::{FileStore, Secret, StoredAccount, TokenStore};
use predicates::prelude::*;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

fn pgl(home: &std::path::Path, base: Option<&str>) -> Command {
    let mut c = Command::cargo_bin("pgl").expect("pgl binary");
    c.env("PGL_HOME", home)
        .env_remove("PGL_CLIENT_ID")
        .env_remove("PGL_ENDPOINTS_BASE");
    if let Some(b) = base {
        c.env("PGL_ENDPOINTS_BASE", b);
    }
    c
}

async fn mock_manifest(server: &MockServer) {
    let body = serde_json::json!({
        "latest": {"release": "1.21.4", "snapshot": "25w01a"},
        "versions": [
            {"id": "25w01a", "type": "snapshot", "url": "http://x/a", "sha1": "00"},
            {"id": "1.21.4", "type": "release", "url": "http://x/b", "sha1": "00"},
            {"id": "1.21.3", "type": "release", "url": "http://x/c", "sha1": "00"}
        ]
    });
    Mock::given(method("GET"))
        .and(path("/mc/game/version_manifest_v2.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

async fn mock_loaders(server: &MockServer, game: &str) {
    let body = serde_json::json!([
        {"loader": {"version": "0.17.0-beta.1", "stable": false}},
        {"loader": {"version": "0.16.9", "stable": true}}
    ]);
    Mock::given(method("GET"))
        .and(path(format!("/v2/versions/loader/{game}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn instance_new_and_list() {
    let server = MockServer::start().await;
    mock_manifest(&server).await;
    mock_loaders(&server, "1.21.3").await;
    let home = tempfile::tempdir().unwrap();
    pgl(home.path(), Some(&server.uri()))
        .args([
            "instance", "new", "main", "--mc", "1.21.3", "--heap", "4096",
        ])
        .assert()
        .success();
    pgl(home.path(), Some(&server.uri()))
        .args(["instance", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("main"))
        .stdout(predicate::str::contains("1.21.3"));
}

#[tokio::test(flavor = "multi_thread")]
async fn instance_new_resolves_latest() {
    let server = MockServer::start().await;
    mock_manifest(&server).await;
    mock_loaders(&server, "1.21.4").await;
    let home = tempfile::tempdir().unwrap();
    pgl(home.path(), Some(&server.uri()))
        .args([
            "instance",
            "new",
            "w",
            "--mc",
            "latest",
            "--gamescope",
            "1920x1080@144",
        ])
        .assert()
        .success();
    let toml = std::fs::read_to_string(home.path().join("instances/w/instance.toml")).unwrap();
    assert!(toml.contains("minecraft = \"1.21.4\""), "{toml}");
    assert!(toml.contains("fabric_loader = \"0.16.9\""), "{toml}");
    assert!(toml.contains("width = 1920"), "{toml}");
    assert!(toml.contains("refresh = 144"), "{toml}");
}

#[tokio::test(flavor = "multi_thread")]
async fn instance_new_unknown_version_keeps_the_cli_text() {
    let server = MockServer::start().await;
    mock_manifest(&server).await;
    let home = tempfile::tempdir().unwrap();
    pgl(home.path(), Some(&server.uri()))
        .args(["instance", "new", "w", "--mc", "9.9.9"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains(
            "error: Minecraft version 9.9.9 is not in Mojang's version list",
        ));
}

#[test]
fn install_and_launch_refuse_a_busy_data_folder() {
    let home = tempfile::tempdir().unwrap();
    let _held = pgl_core::Layout::new(home.path()).lock().unwrap();
    for cmd in [["install", "main"], ["launch", "main"]] {
        pgl(home.path(), None)
            .args(cmd)
            .assert()
            .failure()
            .code(1)
            .stderr(predicate::str::contains("in use by another"));
    }
}

#[test]
fn instance_new_rejects_bad_gamescope() {
    let home = tempfile::tempdir().unwrap();
    pgl(home.path(), None)
        .args([
            "instance",
            "new",
            "w",
            "--mc",
            "1.21.4",
            "--gamescope",
            "wide",
        ])
        .assert()
        .failure()
        .code(2);
}

#[tokio::test(flavor = "multi_thread")]
async fn versions_lists_from_mock() {
    let server = MockServer::start().await;
    mock_manifest(&server).await;
    let home = tempfile::tempdir().unwrap();
    pgl(home.path(), Some(&server.uri()))
        .arg("versions")
        .assert()
        .success()
        .stdout(predicate::str::contains("1.21.4"))
        .stdout(predicate::str::contains("1.21.3"))
        .stdout(predicate::str::contains("25w01a").not());
    pgl(home.path(), Some(&server.uri()))
        .args(["versions", "--snapshots"])
        .assert()
        .success()
        .stdout(predicate::str::contains("25w01a"));
}

#[test]
fn launch_without_login_says_login_first() {
    let home = tempfile::tempdir().unwrap();
    pgl(home.path(), None)
        .args(["launch", "main"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("pgl login"));
}

#[tokio::test(flavor = "multi_thread")]
async fn launch_with_rejected_refresh_asks_for_login() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/consumers/oauth2/v2.0/token"))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(serde_json::json!({"error": "invalid_grant"})),
        )
        .mount(&server)
        .await;
    let home = tempfile::tempdir().unwrap();
    let store = FileStore::new(home.path().join("account.json"));
    store
        .save(&StoredAccount {
            name: "Steve".into(),
            uuid: "u".into(),
            refresh: Secret::new("old-refresh-token"),
        })
        .unwrap();
    pgl(home.path(), Some(&server.uri()))
        .env("PGL_CLIENT_ID", "client")
        .args(["launch", "main"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("pgl login"))
        .stderr(predicate::str::contains("old-refresh-token").not());
    assert!(store.load().unwrap().is_none(), "account must be cleared");
}

/// Without `PGL_CLIENT_ID` or `config.toml` the compiled-in client ID asks for the code (against the
/// mock: the code is declined, so the login ends at once).
#[tokio::test(flavor = "multi_thread")]
async fn login_without_override_uses_the_compiled_in_client_id() {
    use serde_json::json;
    let server = MockServer::start().await;
    let ok = |v: serde_json::Value| ResponseTemplate::new(200).set_body_json(v);
    Mock::given(method("POST"))
        .and(path("/consumers/oauth2/v2.0/devicecode"))
        .and(wiremock::matchers::body_string_contains(format!(
            "client_id={}",
            pgl_core::session::DEFAULT_CLIENT_ID
        )))
        .respond_with(ok(
            json!({"device_code": "dev-secret", "user_code": "ABCD-EFGH",
                   "verification_uri": "https://www.microsoft.com/link",
                   "expires_in": 900, "interval": 0}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/consumers/oauth2/v2.0/token"))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(json!({"error": "authorization_declined"})),
        )
        .mount(&server)
        .await;
    let home = tempfile::tempdir().unwrap();
    pgl(home.path(), Some(&server.uri()))
        .arg("login")
        .assert()
        .failure()
        .code(1)
        .stdout(predicate::str::contains("ABCD-EFGH"))
        .stderr(predicate::str::contains("declined"));
}

#[tokio::test(flavor = "multi_thread")]
async fn login_happy_path_saves_the_account() {
    use serde_json::json;
    let server = MockServer::start().await;
    let ok = |v: serde_json::Value| ResponseTemplate::new(200).set_body_json(v);
    let mounts = [
        (
            "POST",
            "/consumers/oauth2/v2.0/devicecode",
            json!({"device_code": "dev-secret", "user_code": "ABCD-EFGH",
                   "verification_uri": "https://www.microsoft.com/link",
                   "expires_in": 900, "interval": 0}),
        ),
        (
            "POST",
            "/consumers/oauth2/v2.0/token",
            json!({"access_token": "ms-access-secret", "refresh_token": "ms-refresh-secret",
                   "expires_in": 3600}),
        ),
        (
            "POST",
            "/user/authenticate",
            json!({"Token": "xbl-secret", "DisplayClaims": {"xui": [{"uhs": "uhs1"}]}}),
        ),
        (
            "POST",
            "/xsts/authorize",
            json!({"Token": "xsts-secret",
                   "DisplayClaims": {"xui": [{"uhs": "uhs1", "xid": "2535400000000000"}]}}),
        ),
        (
            "POST",
            "/authentication/login_with_xbox",
            json!({"access_token": "mc-secret", "expires_in": 86400}),
        ),
        (
            "GET",
            "/entitlements/mcstore",
            json!({"items": [{"name": "product_minecraft"}, {"name": "game_minecraft"}]}),
        ),
        (
            "GET",
            "/minecraft/profile",
            json!({"id": "069a79f444e94726a5befca90e38aaf5", "name": "Notch"}),
        ),
    ];
    for (m, p, body) in mounts {
        Mock::given(method(m))
            .and(path(p))
            .respond_with(ok(body))
            // The sign-in asks XSTS twice: for Minecraft, and for the account's gamertag.
            .expect(if p == "/xsts/authorize" { 2 } else { 1 })
            .mount(&server)
            .await;
    }
    let home = tempfile::tempdir().unwrap();
    let out = pgl(home.path(), Some(&server.uri()))
        .env("PGL_CLIENT_ID", "client")
        .arg("login")
        .assert()
        .success()
        .stdout(predicate::str::contains("ABCD-EFGH"))
        .stdout(predicate::str::contains("Logged in as Notch"))
        .get_output()
        .clone();
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!all.contains("secret"), "{all}");
    let saved = FileStore::new(
        home.path()
            .join("accounts/069a79f444e94726a5befca90e38aaf5.json"),
    )
    .load()
    .unwrap()
    .unwrap();
    assert_eq!(saved.name, "Notch");
    assert_eq!(saved.uuid, "069a79f444e94726a5befca90e38aaf5");
    assert_eq!(saved.refresh.expose(), "ms-refresh-secret");
    pgl(home.path(), None)
        .arg("whoami")
        .assert()
        .success()
        .stdout(predicate::str::contains("Notch"));
}

/// `pgl mods`: search, install (with a dependency), list, disable, remove with the orphan, against a mock
/// Modrinth.
#[tokio::test(flavor = "multi_thread")]
async fn mods_search_install_list_remove() {
    use sha2::{Digest, Sha512};
    let server = MockServer::start().await;
    let home = tempfile::tempdir().unwrap();
    let inst = home.path().join("instances/t");
    std::fs::create_dir_all(&inst).unwrap();
    std::fs::write(
        inst.join("instance.toml"),
        "name = \"t\"\nminecraft = \"26.3\"\nfabric_loader = \"0.17.3\"\n",
    )
    .unwrap();
    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "hits": [{"project_id": "AANobbMI", "slug": "sodium", "title": "Sodium", "author": "jellysquid3",
                      "description": "Fast.", "downloads": 7, "icon_url": null, "project_type": "mod"}],
            "offset": 0, "limit": 20, "total_hits": 1
        })))
        .mount(&server)
        .await;
    for (id, deps) in [
        (
            "a",
            serde_json::json!([{"project_id": "b", "version_id": null,
        "file_name": null, "dependency_type": "required"}]),
        ),
        ("b", serde_json::json!([])),
    ] {
        let body = format!("jar {id}");
        let project = serde_json::json!({"id": id, "slug": id, "title": format!("Mod {id}"),
            "icon_url": null, "project_type": "mod"});
        let version = serde_json::json!([{
            "id": format!("{id}1"), "project_id": id, "name": "1", "version_number": "1.0",
            "version_type": "release", "date_published": "2026-10-01T00:00:00Z",
            "game_versions": ["26.3"], "loaders": ["fabric"], "dependencies": deps,
            "files": [{"hashes": {"sha512": Sha512::digest(&body).iter().map(|b| format!("{b:02x}")).collect::<String>(), "sha1": "0"},
                "url": format!("{}/files/{id}.jar", server.uri()), "filename": format!("{id}.jar"),
                "primary": true, "size": body.len()}]
        }]);
        Mock::given(method("GET"))
            .and(path(format!("/project/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(project))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/project/{id}/version")))
            .respond_with(ResponseTemplate::new(200).set_body_json(version))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/files/{id}.jar")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.into_bytes()))
            .mount(&server)
            .await;
    }
    let run = |args: &[&str]| {
        let mut all = vec!["mods"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--instance", "t"]);
        pgl(home.path(), Some(&server.uri())).args(all).assert()
    };
    run(&["search", "sodium"])
        .success()
        .stdout(predicate::str::contains("sodium  Sodium  by jellysquid3"));
    run(&["install", "a"])
        .success()
        .stdout(predicate::str::contains(
            "Installed Mod a 1.0 into mods/a.jar",
        ))
        .stdout(predicate::str::contains(
            "Installed Mod b 1.0 into mods/b.jar",
        ));
    std::fs::write(inst.join(".minecraft/mods/mine.jar"), b"mine").unwrap();
    run(&["disable", "a"]).success();
    run(&["list"])
        .success()
        .stdout(predicate::str::contains(
            "off  mod          Mod a  1.0  a.jar.disabled",
        ))
        .stdout(predicate::str::contains("Mod b  1.0  b.jar  [dependency]"))
        .stdout(predicate::str::contains("mine.jar  [local"));
    run(&["remove", "a", "--with-orphans"])
        .success()
        .stdout(predicate::str::contains("Removed a.jar.disabled"))
        .stdout(predicate::str::contains("Removed b.jar"));
    run(&["list"])
        .success()
        .stdout(predicate::str::contains("mine.jar"))
        .stdout(predicate::str::contains("Mod").not());
    run(&["search", "x", "--kind", "plugin"])
        .failure()
        .stderr(predicate::str::contains("unknown kind"));
}

/// `pgl support-table` prints the table generated from the released-modules list (release 1.0: 26.3 and 26.4), in
/// Markdown and as an HTML fragment, offline.
#[test]
fn support_table_prints_markdown_and_html() {
    let home = tempfile::tempdir().unwrap();
    pgl(home.path(), None)
        .args(["support-table"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with(
            "| Minecraft | Gamepad | Split screen | LAN |",
        ))
        .stdout(predicate::str::contains("| 26.4 | Yes | Yes | Yes |"))
        .stdout(predicate::str::contains("(considered)"));
    pgl(home.path(), None)
        .args(["support-table", "--format", "html", "--lang", "pl"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("<table class=\"pgl-support\">"))
        .stdout(predicate::str::contains("<td class=\"later\">Później</td>"));
    pgl(home.path(), None)
        .args(["support-table", "--format", "pdf"])
        .assert()
        .failure()
        .code(2);
}
