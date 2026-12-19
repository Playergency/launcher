//! Mock servers and fixtures for tests, shared with the front ends' tests through the
//! `test-support` feature (never part of a shipped build): the tiny install world, the version
//! lists and the login chain.

use crate::{Layout, Secret, StoredAccount, TokenStore};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use wiremock::{
    Mock, MockServer, Respond, ResponseTemplate,
    matchers::{body_string_contains, method, path},
};

const FIXTURE: &str = "test fixture";

/// Whether a folder without write permission really refuses writes here. Root does not (CI's job
/// container runs as root), so a test that makes something fail through file permissions checks
/// this first and is skipped, with a line saying so, where the failure cannot be produced.
#[cfg(windows)]
pub fn permissions_enforced() -> bool {
    eprintln!("skipped: Windows has no unix folder modes (Windows track W1)");
    false
}

/// Whether a folder without write permission really refuses writes here (see the Windows twin).
#[cfg(unix)]
pub fn permissions_enforced() -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let locked = std::env::temp_dir().join(format!(
        "pgl-perm-probe-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir(&locked).expect("folder");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).expect("chmod");
    let writable = std::fs::write(locked.join("probe"), b"").is_ok();
    let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755));
    let _ = std::fs::remove_dir_all(&locked);
    if writable {
        eprintln!("skipped: a read-only folder is still writable here (running as root)");
    }
    !writable
}

/// A file's unix mode bits (`& 0o777`) are `want`. Windows has no unix modes (its files take the folder's
/// inherited ACL), so there the check is skipped and the rest of the test still runs.
#[track_caller]
pub fn assert_mode(path: &std::path::Path, want: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let got = std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(got, want, "mode of {}", path.display());
    }
    #[cfg(not(unix))]
    let _ = (path, want);
}

/// What tells a file kept from a file written again: its inode on unix; on Windows (whose `ino` stand-in never
/// repeats) its last write time, which any rewrite moves.
pub fn file_id(path: &std::path::Path) -> u128 {
    let m = std::fs::metadata(path).expect("metadata");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        u128::from(m.ino())
    }
    #[cfg(not(unix))]
    m.modified()
        .expect("mtime")
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos()
}

// ---- the fake game ----

/// The fake game program (`examples/fake_game.rs`) as `cargo test` builds it: `target/<profile>/examples/`, beside
/// the test binary's `deps/` folder. `scripts/check-windows.ps1` builds it before the tests.
pub fn fake_game_exe() -> std::path::PathBuf {
    // `target/<profile>/deps/<test>` or, with cargo's newer build folder, `target/<profile>/build/<crate>/<hash>/
    // deps/<test>`: the nearest ancestor with `examples/fake_game` is the profile's folder.
    let exe = std::env::current_exe().expect("test binary");
    let name = format!("fake_game{}", std::env::consts::EXE_SUFFIX);
    let found = (exe.ancestors().skip(1))
        .map(|d| d.join("examples").join(&name))
        .find(|p| p.is_file());
    found.unwrap_or_else(|| {
        panic!(
            "no examples/{name} above {}: cargo build -p pgl-core --example fake_game",
            exe.display()
        )
    })
}

/// A program a test writes or serves: on unix the shell script `sh` as it is; elsewhere the fake game's own bytes,
/// with `win` (its commands, `examples/fake_game.rs`) written into `script_dir/fake-game.txt`, which the program
/// finds when it lies in that folder or under it. Leaked, so it fits [`Faults::java`].
pub fn fake_program(script_dir: &std::path::Path, sh: &'static [u8], win: &str) -> &'static [u8] {
    if cfg!(unix) {
        return sh;
    }
    std::fs::write(script_dir.join("fake-game.txt"), win).expect("fake-game.txt");
    Box::leak(
        std::fs::read(fake_game_exe())
            .expect("fake game")
            .into_boxed_slice(),
    )
}

/// A small program for a test, as `(program, arguments)`: `/bin/sh -c sh` on unix; elsewhere the fake game copied
/// into `dir` (a folder of its own: its script is `dir/fake-game.txt`) with the commands `win`.
pub fn shell_or_fake(
    dir: &std::path::Path,
    sh: &str,
    win: &str,
) -> (std::path::PathBuf, Vec<String>) {
    if cfg!(unix) {
        return ("/bin/sh".into(), vec!["-c".into(), sh.into()]);
    }
    let exe = dir.join(format!("fake{}", std::env::consts::EXE_SUFFIX));
    write_fake_program(&exe, b"", win);
    (exe, Vec::new())
}

/// [`fake_program`] written at `path` (made executable on unix); its script beside it.
pub fn write_fake_program(path: &std::path::Path, sh: &'static [u8], win: &str) {
    let dir = path.parent().expect("a folder");
    std::fs::create_dir_all(dir).expect("folder");
    std::fs::write(path, fake_program(dir, sh, win)).expect("program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
}

// ---- install ----

const BASE: &[u8] = include_bytes!("../tests/fixtures/26.3.json");
const FABRIC: &[u8] = include_bytes!("../tests/fixtures/fabric-26.3-0.20.1.json");
const MANIFEST: &[u8] = include_bytes!("../tests/fixtures/version_manifest_v2.json");
pub const CLIENT: &[u8] = b"fake client jar";
pub const VANILLA_LIB: &str = "com/example/lib/1.0/lib-1.0.jar";
pub const MAC_LIB: &str = "com/example/mac/1.0/mac-1.0.jar";
pub const JAVA: &[u8] = b"#!/bin/sh\necho java\n";
pub const ASSETS: [&[u8]; 2] = [b"sound bytes", b"icon bytes"];

pub fn sha1_hex(b: &[u8]) -> String {
    hex::encode(Sha1::digest(b))
}
fn sha256_hex(b: &[u8]) -> String {
    hex::encode(sha2::Sha256::digest(b))
}
pub fn sha512_hex(b: &[u8]) -> String {
    hex::encode(sha2::Sha512::digest(b))
}

/// The body served for a library.
pub fn lib_body(rel: &str) -> Vec<u8> {
    format!("jar of {rel}").into_bytes()
}

#[derive(Clone, Copy, Default)]
pub struct Faults {
    /// Serve a wrong body for the vanilla library.
    pub bad_lib: bool,
    /// Serve no checksum file for the hash-less Fabric loader.
    pub no_sidecar: bool,
    /// The 26.3 manifest entry serves a version JSON with another id.
    pub wrong_base_id: bool,
    /// One server-supplied URL points at a host off the list: "version", "index",
    /// "library" or "fabric".
    pub foreign: Option<&'static str>,
    /// The body served as the runtime's `bin/java` instead of [`JAVA`] (a shell script that
    /// plays the game).
    pub java: Option<&'static [u8]>,
}

/// A host that is not the mock server (same address, another port).
const FOREIGN: &str = "http://127.0.0.1:1";

/// Serves `body` for a GET of `p`.
pub async fn get(server: &MockServer, p: &str, body: Vec<u8>) {
    Mock::given(method("GET"))
        .and(path(p.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
        .mount(server)
        .await;
}

/// Quilt's 26.3 profile (meta.quiltmc.org).
const QUILT: &str = include_str!("../tests/fixtures/quilt-26.3-0.30.2.json");

/// Serves Quilt Loader 0.30.2 for 26.3 beside [`serve`]'s world: the real profile with every library under
/// `<server>/qmaven/` (each with its published `.sha1`, as Quilt's and Fabric's mavens publish them, but the loader jar,
/// which carries the sha512 Quilt's meta lists). `wrong_meta_hash`: the meta lists another sha512 for the loader jar.
pub async fn serve_quilt(server: &MockServer, wrong_meta_hash: bool) {
    let uri = server.uri();
    let mut profile: Value = serde_json::from_str(QUILT).expect(FIXTURE);
    let mut loader_sha512 = String::new();
    for l in profile["libraries"].as_array_mut().expect(FIXTURE) {
        let name = l["name"].as_str().expect(FIXTURE).to_string();
        let rel = crate::mojang::resolve::maven_path(&name).expect(FIXTURE);
        let body = lib_body(&rel);
        l["url"] = json!(format!("{uri}/qmaven/"));
        if name == "org.quiltmc:quilt-loader:0.30.2" {
            loader_sha512 = sha512_hex(&body);
        } else {
            let sidecar = format!("{}  {}\n", sha1_hex(&body), rel);
            get(server, &format!("/qmaven/{rel}.sha1"), sidecar.into_bytes()).await;
        }
        get(server, &format!("/qmaven/{rel}"), body).await;
    }
    if wrong_meta_hash {
        loader_sha512 = sha512_hex(b"another jar");
    }
    get(
        server,
        "/v3/versions/loader/26.3/0.30.2/profile/json",
        serde_json::to_vec(&profile).expect(FIXTURE),
    )
    .await;
    let entry = json!({"loader": {"version": "0.30.2", "hashes": {"sha512": loader_sha512}}});
    get(
        server,
        "/v3/versions/loader/26.3/0.30.2",
        serde_json::to_vec(&entry).expect(FIXTURE),
    )
    .await;
    get(
        server,
        "/v3/versions/loader/26.3",
        br#"[{"loader":{"version":"0.31.0-beta.6"}},{"loader":{"version":"0.30.2"}}]"#.to_vec(),
    )
    .await;
}

/// Serves a tiny world built from the fixtures: every URL points at `server` and every
/// hash matches the fake body served for it. Returns the Java runtime component.
pub async fn serve(server: &MockServer, f: Faults) -> String {
    let uri = server.uri();
    let java = f.java.unwrap_or(JAVA);

    // Base version: the real 26.3 JSON with downloads, assets and libraries swapped.
    let mut base: Value = serde_json::from_slice(BASE).expect(FIXTURE);
    base["downloads"] = json!({"client": {
        "url": format!("{uri}/client.jar"), "sha1": sha1_hex(CLIENT), "size": CLIENT.len()
    }});
    let lib_host = if f.foreign == Some("library") {
        FOREIGN.to_string()
    } else {
        uri.clone()
    };
    let lib = |rel: &str| {
        json!({"path": rel, "url": format!("{lib_host}/libs/{rel}"),
               "sha1": sha1_hex(&lib_body(rel)), "size": lib_body(rel).len()})
    };
    base["libraries"] = json!([
        {"name": "com.example:lib:1.0", "downloads": {"artifact": lib(VANILLA_LIB)}},
        {"name": "com.example:mac:1.0", "downloads": {"artifact": lib(MAC_LIB)},
         "rules": [{"action": "allow", "os": {"name": "osx"}}]},
    ]);
    let index = json!({"objects": {
        "minecraft/sounds/a.ogg": {"hash": sha1_hex(ASSETS[0]), "size": ASSETS[0].len()},
        "icons/icon.png": {"hash": sha1_hex(ASSETS[1]), "size": ASSETS[1].len()},
    }})
    .to_string();
    let index_host = if f.foreign == Some("index") {
        FOREIGN
    } else {
        uri.as_str()
    };
    base["assetIndex"] = json!({"id": "30", "url": format!("{index_host}/index.json"),
        "sha1": sha1_hex(index.as_bytes()), "size": index.len()});
    if f.wrong_base_id {
        base["id"] = json!("26.2");
    }
    let component = base["javaVersion"]["component"]
        .as_str()
        .expect(FIXTURE)
        .to_string();
    let base = serde_json::to_vec(&base).expect(FIXTURE);

    // Manifest: the real one with the 26.3 entry pointing here.
    let mut manifest: Value = serde_json::from_slice(MANIFEST).expect(FIXTURE);
    for v in manifest["versions"].as_array_mut().expect(FIXTURE) {
        if v["id"] == "26.3" {
            let host = if f.foreign == Some("version") {
                FOREIGN
            } else {
                uri.as_str()
            };
            v["url"] = json!(format!("{host}/v/26.3.json"));
            v["sha1"] = json!(sha1_hex(&base));
        }
    }

    // Fabric: the real profile; every library keeps its name and the hash kinds it
    // publishes (the loader publishes none), with hashes of our fake bodies.
    let mut fabric: Value = serde_json::from_slice(FABRIC).expect(FIXTURE);
    for l in fabric["libraries"].as_array_mut().expect(FIXTURE) {
        let rel =
            crate::mojang::resolve::maven_path(l["name"].as_str().expect(FIXTURE)).expect(FIXTURE);
        let body = lib_body(&rel);
        l["url"] = if f.foreign == Some("fabric") {
            json!(format!("{FOREIGN}/maven/"))
        } else {
            json!(format!("{uri}/maven/"))
        };
        if l.get("sha1").is_some() {
            l["sha1"] = json!(sha1_hex(&body));
            l["sha256"] = json!(sha256_hex(&body));
            l["sha512"] = json!(sha512_hex(&body));
            l["size"] = json!(body.len());
        } else if !f.no_sidecar {
            let sidecar = format!("{}  {}\n", sha1_hex(&body), rel);
            get(server, &format!("/maven/{rel}.sha1"), sidecar.into_bytes()).await;
        }
        get(server, &format!("/maven/{rel}"), body).await;
    }

    // Runtime index and manifest.
    // This host's platform key and program (Windows: `windows-x64`, `bin/javaw.exe`).
    let mut files = serde_json::Map::new();
    files.insert("bin".into(), json!({"type": "directory"}));
    files.insert(
        crate::java::JAVA_BIN.into(),
        json!({"type": "file", "executable": true, "downloads": {"raw": {
            "url": format!("{uri}/java"), "sha1": sha1_hex(java), "size": java.len()}}}),
    );
    let rt = json!({ "files": files }).to_string();
    let mut all = serde_json::Map::new();
    all.insert(
        (if cfg!(windows) {
            "windows-x64"
        } else {
            "linux"
        })
        .into(),
        json!({component.clone(): [{"manifest": {
            "url": format!("{uri}/runtime.json"), "sha1": sha1_hex(rt.as_bytes()), "size": rt.len()
        }}]}),
    );
    let all = Value::Object(all).to_string();

    get(
        server,
        "/mc/game/version_manifest_v2.json",
        manifest.to_string().into_bytes(),
    )
    .await;
    get(server, "/v/26.3.json", base).await;
    get(
        server,
        "/v2/versions/loader/26.3/0.20.1/profile/json",
        serde_json::to_vec(&fabric).expect(FIXTURE),
    )
    .await;
    get(server, "/client.jar", CLIENT.to_vec()).await;
    let mut vanilla = lib_body(VANILLA_LIB);
    if f.bad_lib {
        // Same length, different content: only the hash check can catch it.
        vanilla[0] ^= 0x20;
    }
    get(server, &format!("/libs/{VANILLA_LIB}"), vanilla).await;
    get(server, &format!("/libs/{MAC_LIB}"), lib_body(MAC_LIB)).await;
    get(server, "/index.json", index.into_bytes()).await;
    for a in ASSETS {
        let h = sha1_hex(a);
        get(server, &format!("/{}/{h}", &h[..2]), a.to_vec()).await;
    }
    get(
        server,
        &format!("/{}", crate::java::ALL_JSON),
        all.into_bytes(),
    )
    .await;
    get(server, "/runtime.json", rt.into_bytes()).await;
    get(server, "/java", java.to_vec()).await;
    component
}

/// The real manifest (latest release 26.3) and a loader list whose first entry is not
/// stable.
pub async fn serve_versions(server: &MockServer) {
    get(
        server,
        "/mc/game/version_manifest_v2.json",
        MANIFEST.to_vec(),
    )
    .await;
    serve_loaders(server).await;
}

/// The loader list alone (the manifest comes from [`serve`]): latest stable is 0.20.1.
pub async fn serve_loaders(server: &MockServer) {
    let loaders = json!([
        {"loader": {"version": "0.21.0-beta.1", "stable": false}},
        {"loader": {"version": "0.20.1", "stable": true}},
        {"loader": {"version": "0.20.0", "stable": true}}
    ]);
    get(
        server,
        "/v2/versions/loader/26.3",
        serde_json::to_vec(&loaders).expect(FIXTURE),
    )
    .await;
}

// ---- login ----

/// The secrets the login mocks hand out; no event, log or `Debug` text may contain one.
pub const DEVICE_CODE: &str = "device-code-SECRET-1";
pub const MS_ACCESS: &str = "ms-access-SECRET-2";
pub const MS_REFRESH: &str = "ms-refresh-SECRET-3";
pub const MS_ACCESS_ROTATED: &str = "ms-access-rotated-SECRET-4";
pub const MS_REFRESH_ROTATED: &str = "ms-refresh-rotated-SECRET-5";
pub const XBL_TOKEN: &str = "xbl-token-SECRET-6";
pub const XSTS_TOKEN: &str = "xsts-token-SECRET-7";
pub const MC_TOKEN: &str = "mc-token-SECRET-8";
/// Every secret above.
pub const SECRETS: [&str; 8] = [
    DEVICE_CODE,
    MS_ACCESS,
    MS_REFRESH,
    MS_ACCESS_ROTATED,
    MS_REFRESH_ROTATED,
    XBL_TOKEN,
    XSTS_TOKEN,
    MC_TOKEN,
];

/// What the device-code mock shows the user.
pub const USER_CODE: &str = "ABCD-EFGH";
pub const VERIFICATION_URI: &str = "https://www.microsoft.com/link";
/// The profile id every login mock answers with.
pub const PROFILE_UUID: &str = "uuid-1";

pub const DEVICE_PATH: &str = "/consumers/oauth2/v2.0/devicecode";
pub const TOKEN_PATH: &str = "/consumers/oauth2/v2.0/token";
pub const LOGIN_WITH_XBOX_PATH: &str = "/authentication/login_with_xbox";

fn ok(v: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(v)
}

/// Microsoft's token answer.
pub fn ms_tokens(access: &str, refresh: &str) -> ResponseTemplate {
    ok(json!({
        "token_type": "Bearer", "access_token": access, "refresh_token": refresh,
        "expires_in": 3600
    }))
}

/// "The user has not finished yet", the answer to a device-code poll.
pub fn authorization_pending() -> ResponseTemplate {
    ResponseTemplate::new(400)
        .set_body_json(json!({"error": "authorization_pending", "error_description": "x"}))
}

/// "This refresh token is no longer valid", the answer to a refresh.
pub fn invalid_grant() -> ResponseTemplate {
    ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"}))
}

/// The device-code request: [`USER_CODE`], [`VERIFICATION_URI`], [`DEVICE_CODE`].
pub async fn mount_device_code(server: &MockServer, expires_in: u64) {
    mount_device_code_as(server, DEVICE_CODE, USER_CODE, expires_in, None).await;
}

/// A device-code request that hands out `device_code` and `user_code`, for the first `times`
/// requests when given (mount the next answer after it).
pub async fn mount_device_code_as(
    server: &MockServer,
    device_code: &str,
    user_code: &str,
    expires_in: u64,
    times: Option<u64>,
) {
    let mock = Mock::given(method("POST"))
        .and(path(DEVICE_PATH))
        .respond_with(ok(json!({
            "device_code": device_code, "user_code": user_code,
            "verification_uri": VERIFICATION_URI, "expires_in": expires_in, "interval": 1,
            "message": "x"
        })));
    match times {
        Some(n) => mock.up_to_n_times(n).mount(server).await,
        None => mock.mount(server).await,
    }
}

/// The answer to every device-code poll (the token request that carries [`DEVICE_CODE`]).
pub async fn mount_device_poll(server: &MockServer, resp: ResponseTemplate) {
    mount_device_poll_for(server, DEVICE_CODE, resp).await;
}

/// The answer to every poll that carries `device_code`.
pub async fn mount_device_poll_for(server: &MockServer, device_code: &str, resp: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .and(body_string_contains(format!("device_code={device_code}")))
        .respond_with(resp)
        .mount(server)
        .await;
}

/// Polls the mock has seen that carry `device_code`.
pub async fn device_polls(server: &MockServer, device_code: &str) -> usize {
    let needle = format!("device_code={device_code}");
    let all = server.received_requests().await.unwrap_or_default();
    all.iter()
        .filter(|r| r.url.path() == TOKEN_PATH)
        .filter(|r| String::from_utf8_lossy(&r.body).contains(&needle))
        .count()
}

/// The answer to a refresh with the token `old`.
pub async fn mount_refresh(server: &MockServer, old: &str, resp: impl Respond + 'static) {
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .and(body_string_contains(format!("refresh_token={old}")))
        .respond_with(resp)
        .mount(server)
        .await;
}

/// Answers with `resp` and tells the receiver each time a request has arrived, before the
/// answer (and its delay, if it has one) goes out: a test can act while a request is open.
pub fn announcing(
    resp: ResponseTemplate,
) -> (
    impl Respond + 'static,
    tokio::sync::mpsc::UnboundedReceiver<()>,
) {
    struct Announcing(ResponseTemplate, tokio::sync::mpsc::UnboundedSender<()>);
    impl Respond for Announcing {
        fn respond(&self, _: &wiremock::Request) -> ResponseTemplate {
            let _ = self.1.send(());
            self.0.clone()
        }
    }
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (Announcing(resp, tx), rx)
}

/// Xbox Live and XSTS, both accepting.
pub async fn mount_xbox(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/user/authenticate"))
        .respond_with(ok(
            json!({"Token": XBL_TOKEN, "DisplayClaims": {"xui": [{"uhs": "u"}]}}),
        ))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/xsts/authorize"))
        .respond_with(ok(
            json!({"Token": XSTS_TOKEN, "DisplayClaims": {"xui": [{"uhs": "u", "xid": "1"}]}}),
        ))
        .mount(server)
        .await;
}

/// The answer of Minecraft services' `login_with_xbox`.
pub async fn mount_login_with_xbox(server: &MockServer, resp: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(LOGIN_WITH_XBOX_PATH))
        .respond_with(resp)
        .mount(server)
        .await;
}

/// A Minecraft token ([`MC_TOKEN`]) that is valid for `expires_in` seconds.
pub fn mc_login(expires_in: u64) -> ResponseTemplate {
    ok(json!({"access_token": MC_TOKEN, "expires_in": expires_in}))
}

/// Ownership and the profile of `name` ([`PROFILE_UUID`]).
pub async fn mount_owned_profile(server: &MockServer, name: &str) {
    Mock::given(method("GET"))
        .and(path("/entitlements/mcstore"))
        .respond_with(ok(json!({"items": [{"name": "game_minecraft"}]})))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/minecraft/profile"))
        .respond_with(ok(json!({"id": PROFILE_UUID, "name": name})))
        .mount(server)
        .await;
}

/// Everything after the Microsoft tokens, all accepting: Xbox Live, XSTS, `login_with_xbox`,
/// ownership and the profile of `name`.
pub async fn mount_chain(server: &MockServer, name: &str) {
    mount_xbox(server).await;
    mount_login_with_xbox(server, mc_login(86_400)).await;
    mount_owned_profile(server, name).await;
}

/// Saves an account the way a finished login does. Front ends never write the store
/// themselves, so their tests seed it through this.
pub fn save_account(layout: &Layout, name: &str, uuid: &str, refresh: &str) {
    crate::Accounts::new(layout)
        .new_account()
        .save(&StoredAccount {
            name: name.into(),
            uuid: uuid.into(),
            refresh: Secret::new(refresh),
        })
        .expect("saving the test account");
}
