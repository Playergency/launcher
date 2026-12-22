//! The updater against a local HTTP fake (wiremock): no network. Manifests are signed here the way
//! scripts/release.sh signs them (minisign "ED": ed25519 over the BLAKE2b-512 of the text).

#![allow(clippy::unwrap_used)] // helpers of a test file
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use blake2::{Blake2b512, Digest as _};
use ed25519_compact::{KeyPair, Seed};
use pgl_update::backend::{SelfUpdater, Sources, UpdateBackend};
use pgl_update::http::{Source, Token};
use pgl_update::install::{self, Paths, State};
use pgl_update::manifest::{self, Expect, ManifestError};
use pgl_update::{Channel, Found, PublicKey, TARGET, Version};
use sha2::Sha256;
use std::sync::atomic::AtomicBool;
use wiremock::matchers::{header, header_exists, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

struct Key {
    kp: KeyPair,
    keynum: [u8; 8],
}

impl Key {
    fn new(seed: u8) -> Key {
        Key {
            kp: KeyPair::from_seed(Seed::new([seed; 32])),
            keynum: [seed, 1, 2, 3, 4, 5, 6, 7],
        }
    }

    fn public(&self) -> PublicKey {
        let mut b = b"Ed".to_vec();
        b.extend_from_slice(&self.keynum);
        b.extend_from_slice(self.kp.pk.as_ref());
        PublicKey::parse(&format!("untrusted comment: test key\n{}\n", B64.encode(b))).unwrap()
    }

    fn sign(&self, text: &str) -> String {
        let hash = Blake2b512::digest(text.as_bytes());
        let sig = self.kp.sk.sign(hash, None).to_vec();
        let mut line = b"ED".to_vec();
        line.extend_from_slice(&self.keynum);
        line.extend_from_slice(&sig);
        let trusted = "timestamp:1764500000\tfile:test.json";
        let mut global = sig.to_vec();
        global.extend_from_slice(trusted.as_bytes());
        let gsig = self.kp.sk.sign(&global, None).to_vec();
        format!(
            "untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {trusted}\n{}\n",
            B64.encode(line),
            B64.encode(gsig)
        )
    }

    fn envelope(&self, manifest: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "manifest": manifest,
            "minisig": self.sign(manifest),
        }))
        .unwrap()
    }
}

fn manifest(channel: &str, version: &str, min_from: &str, url: &str, body: &[u8]) -> String {
    let sha = hex::encode(<Sha256 as sha2::Digest>::digest(body));
    serde_json::to_string_pretty(&serde_json::json!({
        "format": 1,
        "channel": channel,
        "version": version,
        "min_from": min_from,
        "target": TARGET,
        "url": url,
        "sha256": sha,
        "size": body.len(),
        "changelog": {"pl": "Nowości", "en": "What's new"},
        "published": "2026-11-30T12:00:00Z",
    }))
    .unwrap()
}

fn v(s: &str) -> Version {
    s.parse().unwrap()
}

const ORIGIN: &str = "https://updates.example";

fn check(
    key: &PublicKey,
    env: &[u8],
    current: &str,
    bad: &[String],
) -> Result<Found, ManifestError> {
    manifest::check(
        env,
        &Expect {
            key,
            channel: "test",
            target: TARGET,
            current: &v(current),
            bad,
            origin: ORIGIN,
        },
    )
}

#[test]
fn signature_good_bad_and_foreign() {
    let key = Key::new(7);
    let m = manifest(
        "test",
        "0.2.0",
        "0.1.0",
        "https://updates.example/b/0.2.0",
        b"bin",
    );
    let found = check(&key.public(), &key.envelope(&m), "0.1.0", &[]).unwrap();
    let Found::Available(offer) = found else {
        panic!("not offered: {found:?}")
    };
    assert_eq!(offer.version, v("0.2.0"));
    assert_eq!(offer.size, 3);
    assert_eq!(offer.changelog.pl, "Nowości");

    // A field this launcher does not know (a later format's `expires`) is ignored, never refused.
    let newer = m.replacen(
        "\"format\": 1,",
        "\"format\": 1,\n  \"expires\": \"2027-01-01T00:00:00Z\",",
        1,
    );
    assert_ne!(newer, m);
    assert!(matches!(
        check(&key.public(), &key.envelope(&newer), "0.1.0", &[]),
        Ok(Found::Available(_))
    ));

    // One byte of the text changed after signing.
    let mut env: serde_json::Value = serde_json::from_slice(&key.envelope(&m)).unwrap();
    env["manifest"] = m.replace("0.2.0\"", "0.2.1\"").into();
    let tampered = serde_json::to_vec(&env).unwrap();
    assert_eq!(
        check(&key.public(), &tampered, "0.1.0", &[]),
        Err(ManifestError::Signature)
    );
    // Signed by another key.
    assert_eq!(
        check(&Key::new(9).public(), &key.envelope(&m), "0.1.0", &[]),
        Err(ManifestError::Signature)
    );
    // Not an envelope at all.
    assert!(matches!(
        check(&key.public(), m.as_bytes(), "0.1.0", &[]),
        Err(ManifestError::Malformed(_))
    ));
}

#[test]
fn anti_rollback_and_the_other_checks() {
    let key = Key::new(7);
    let pk = key.public();
    let url = "https://updates.example/b/x";
    let env = |ch: &str, ver: &str, min: &str, url: &str| {
        key.envelope(&manifest(ch, ver, min, url, b"bin"))
    };
    // Never a downgrade or the same version.
    assert_eq!(
        check(&pk, &env("test", "0.1.0", "0.0.1", url), "0.2.0", &[]),
        Ok(Found::UpToDate)
    );
    assert_eq!(
        check(&pk, &env("test", "0.2.0", "0.0.1", url), "0.2.0", &[]),
        Ok(Found::UpToDate)
    );
    assert_eq!(
        check(
            &pk,
            &env("test", "0.2.0-test.1", "0.0.1", url),
            "0.2.0",
            &[]
        ),
        Ok(Found::UpToDate)
    );
    // A stable manifest on the test channel.
    assert!(matches!(
        check(&pk, &env("stable", "0.3.0", "0.0.1", url), "0.2.0", &[]),
        Err(ManifestError::WrongChannel { .. })
    ));
    // Too old to update directly.
    assert_eq!(
        check(&pk, &env("test", "0.3.0", "0.2.5", url), "0.2.0", &[]),
        Ok(Found::TooOld {
            latest: v("0.3.0"),
            min_from: v("0.2.5")
        })
    );
    // A version that rolled back here.
    assert_eq!(
        check(
            &pk,
            &env("test", "0.3.0", "0.0.1", url),
            "0.2.0",
            &["0.3.0".into()]
        ),
        Ok(Found::KnownBad(v("0.3.0")))
    );
    // The download elsewhere than the manifest's origin.
    assert!(matches!(
        check(
            &pk,
            &env("test", "0.3.0", "0.0.1", "https://evil.example/x"),
            "0.2.0",
            &[]
        ),
        Err(ManifestError::BadUrl(_))
    ));
    assert!(matches!(
        check(
            &pk,
            &env("test", "0.3.0", "0.0.1", "http://updates.example/x"),
            "0.2.0",
            &[]
        ),
        Err(ManifestError::BadUrl(_))
    ));
}

/// Each CPU takes only its own binary: an x86_64 launcher refuses the aarch64 manifest and the other
/// way round, on Linux and Windows alike, and an aarch64 launcher takes its own (the Windows ARM64 one marked
/// `experimental`, a field the check ignores).
#[test]
fn each_architecture_takes_only_its_own_manifest() {
    let key = Key::new(7);
    let pk = key.public();
    let targeted = |target: &str, extra: &str| {
        let m = manifest(
            "test",
            "0.3.0",
            "0.0.1",
            "https://updates.example/b/x",
            b"bin",
        )
        .replace(
            &format!("\"target\": \"{TARGET}\""),
            &format!("\"target\": \"{target}\"{extra}"),
        );
        assert!(m.contains(target));
        key.envelope(&m)
    };
    let as_target = |env: &[u8], target: &str| {
        manifest::check(
            env,
            &Expect {
                key: &pk,
                channel: "test",
                target,
                current: &v("0.2.0"),
                bad: &[],
                origin: ORIGIN,
            },
        )
    };
    let all = [
        "linux-x86_64",
        "linux-aarch64",
        "windows-x86_64",
        "windows-aarch64",
    ];
    for built in all {
        let extra = if built == "windows-aarch64" {
            ", \"experimental\": true"
        } else {
            ""
        };
        let env = targeted(built, extra);
        for running in all {
            let got = as_target(&env, running);
            if built == running {
                assert!(
                    matches!(got, Ok(Found::Available(_))),
                    "{built} on {running}: {got:?}"
                );
            } else {
                assert!(
                    matches!(&got, Err(ManifestError::WrongTarget { expected, found }) if expected == running && found == built),
                    "{built} on {running}: {got:?}"
                );
            }
        }
        // Its channel file is its own, too.
        let file = pgl_update::channel_file("test", built);
        assert_eq!(file == "test.json", built == "linux-x86_64", "{file}");
    }
}

/// A stand-in launcher binary that answers `--version` like the real one.
/// Windows: pgl-core's fake game program with the answer appended (`examples/fake_game.rs`).
fn fake_launcher(version: &str) -> Vec<u8> {
    if cfg!(unix) {
        return format!("#!/bin/sh\necho playergency-launcher {version} '(test)'\n").into_bytes();
    }
    // The nearest ancestor of the test binary with `examples/fake_game` (pgl_core::testing::fake_game_exe).
    let exe = std::env::current_exe().expect("test binary");
    let name = format!("fake_game{}", std::env::consts::EXE_SUFFIX);
    let fake = (exe.ancestors().skip(1))
        .map(|d| d.join("examples").join(&name))
        .find(|p| p.is_file())
        .expect("cargo build -p pgl-core --example fake_game");
    let mut b = std::fs::read(&fake).unwrap_or_else(|e| panic!("{}: {e}", fake.display()));
    b.extend_from_slice(
        format!("\n#fake-game\nout playergency-launcher {version} (test)\n").as_bytes(),
    );
    b
}

fn updater(
    server: &MockServer,
    dir: &std::path::Path,
    key: &Key,
    token: Option<&str>,
) -> SelfUpdater {
    updater_at(&server.uri(), dir, key, token)
}

fn updater_at(base: &str, dir: &std::path::Path, key: &Key, token: Option<&str>) -> SelfUpdater {
    // The shipped client and policy of a private (the update host) channel: token to its origin, same-origin redirects only.
    let host = pgl_update::UpdateHost::private(&format!("{base}/channel"));
    SelfUpdater {
        sources: Sources::all(
            Source::open(&host, token.and_then(Token::new), "pgl-test", true).unwrap(),
        ),
        paths: Paths::new(dir, "playergency-launcher"),
        key: key.public(),
        current: v("0.1.0"),
    }
}

#[tokio::test]
async fn check_download_install_with_cache_and_token() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let body = fake_launcher("0.2.0");
    let url = format!("{}/bin/0.2.0", server.uri());
    let env = key.envelope(&manifest("test", "0.2.0", "0.1.0", &url, &body));
    // Conditional GET: with the validator back, 304.
    Mock::given(method("GET"))
        .and(path(format!(
            "/channel/{}",
            pgl_update::channel_file("test", pgl_update::TARGET)
        )))
        .and(header_exists("If-Modified-Since"))
        .respond_with(ResponseTemplate::new(304))
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/channel/{}",
            pgl_update::channel_file("test", pgl_update::TARGET)
        )))
        .and(header("Authorization", "token read-token"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Last-Modified", "Mon, 30 Nov 2026 13:00:00 GMT")
                .set_body_bytes(env),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/bin/0.2.0"))
        .and(header("Authorization", "token read-token"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, Some("read-token"));
    std::fs::write(up.paths.target(), fake_launcher("0.1.0")).unwrap();
    let first = up.check(Channel::Test).await.unwrap();
    let again = up.check(Channel::Test).await.unwrap();
    assert_eq!(first, again, "the cached envelope after a 304");
    let Found::Available(offer) = first else {
        panic!("{first:?}")
    };
    let pause = AtomicBool::new(false);
    let seen = std::sync::Mutex::new(Vec::new());
    let progress = |done: u64, all: u64| seen.lock().unwrap().push((done, all));
    let staged = up.download(&offer, &pause, &progress).await.unwrap();
    assert_eq!(
        seen.lock().unwrap().last(),
        Some(&(body.len() as u64, body.len() as u64))
    );
    up.install(&staged).unwrap();
    // Readied, not swapped: the running launcher's file stays until the next start.
    assert_eq!(
        std::fs::read(up.paths.target()).unwrap(),
        fake_launcher("0.1.0")
    );
    assert_eq!(
        install::apply_pending(&up.paths, &v("0.1.0")).unwrap(),
        install::Applied::Swapped(up.paths.target())
    );
    assert_eq!(std::fs::read(up.paths.target()).unwrap(), body);
    assert_eq!(
        std::fs::read(up.paths.prev()).unwrap(),
        fake_launcher("0.1.0")
    );
    let state = State::load(&up.paths);
    assert_eq!(state.installed.as_deref(), Some("0.2.0"));
    assert!(!state.healthy);
}

#[tokio::test]
async fn a_tampered_binary_is_refused_and_never_installed() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let body = fake_launcher("0.2.0");
    let url = format!("{}/bin/0.2.0", server.uri());
    let env = key.envelope(&manifest("test", "0.2.0", "0.1.0", &url, &body));
    Mock::given(method("GET"))
        .and(path(format!(
            "/channel/{}",
            pgl_update::channel_file("test", pgl_update::TARGET)
        )))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(env))
        .mount(&server)
        .await;
    let mut evil = body.clone();
    evil[12] ^= 1;
    Mock::given(method("GET"))
        .and(path("/bin/0.2.0"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(evil))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, None);
    std::fs::write(up.paths.target(), fake_launcher("0.1.0")).unwrap();
    let Found::Available(offer) = up.check(Channel::Test).await.unwrap() else {
        panic!()
    };
    let err = up
        .download(&offer, &AtomicBool::new(false), &|_, _| {})
        .await
        .unwrap_err();
    assert!(err.to_string().contains("checksum"), "{err}");
    assert_eq!(
        std::fs::read(up.paths.target()).unwrap(),
        fake_launcher("0.1.0")
    );
    assert!(!up.paths.staged(&offer.version).exists());
}

/// Review 1.0 F2: a version readied already („Automatycznie”'s next scheduled check offers it again until the restart)
/// is not deleted and downloaded again: the staged file is used when its size and sha256 are the manifest's. A staged
/// file with other bytes is downloaded again.
#[tokio::test]
async fn a_readied_version_is_not_downloaded_again() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let body = fake_launcher("0.2.0");
    let url = format!("{}/bin/0.2.0", server.uri());
    let env = key.envelope(&manifest("test", "0.2.0", "0.1.0", &url, &body));
    Mock::given(method("GET"))
        .and(path(format!(
            "/channel/{}",
            pgl_update::channel_file("test", pgl_update::TARGET)
        )))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(env))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/bin/0.2.0"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
        .mount(&server)
        .await;
    let fetched = || async {
        (server.received_requests().await.unwrap().iter())
            .filter(|r| r.url.path() == "/bin/0.2.0")
            .count()
    };
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, None);
    std::fs::write(up.paths.target(), fake_launcher("0.1.0")).unwrap();
    let Found::Available(offer) = up.check(Channel::Test).await.unwrap() else {
        panic!()
    };
    let pause = AtomicBool::new(false);
    let first = up.download(&offer, &pause, &|_, _| {}).await.unwrap();
    up.install(&first).unwrap();
    assert_eq!(fetched().await, 1);
    // The next scheduled check: the same offer, the readied file used as it is.
    let seen = std::sync::Mutex::new(Vec::new());
    let progress = |done: u64, all: u64| seen.lock().unwrap().push((done, all));
    let again = up.download(&offer, &pause, &progress).await.unwrap();
    assert_eq!(fetched().await, 1, "downloaded again");
    assert_eq!(again.path, first.path);
    assert_eq!(std::fs::read(&again.path).unwrap(), body);
    assert_eq!(
        seen.lock().unwrap().last(),
        Some(&(body.len() as u64, body.len() as u64))
    );
    up.install(&again).unwrap();
    // A staged file that is not the manifest's program (same size, one byte changed) is never used: downloaded again.
    let mut changed = body.clone();
    changed[12] ^= 1;
    // A new file under the name, never the old one rewritten in place: the install just ran it (`--version`), and
    // Windows refuses to truncate a program file while its mapping lingers (os error 1224).
    std::fs::rename(&again.path, dir.path().join("ran-before")).unwrap();
    std::fs::write(&again.path, &changed).unwrap();
    let fresh = up.download(&offer, &pause, &|_, _| {}).await.unwrap();
    assert_eq!(fetched().await, 2);
    assert_eq!(std::fs::read(&fresh.path).unwrap(), body);
    up.install(&fresh).unwrap();
    assert_eq!(
        install::apply_pending(&up.paths, &v("0.1.0")).unwrap(),
        install::Applied::Swapped(up.paths.target())
    );
    assert_eq!(std::fs::read(up.paths.target()).unwrap(), body);
}

/// A download goes into place also while the file under its name is still mapped as a program: Windows neither
/// overwrites nor deletes such a file (its mapping outlives the `--version` check by a moment), only renames it.
#[cfg(windows)]
#[test]
fn a_download_replaces_a_staged_program_that_is_still_held() {
    use std::io::BufRead as _;
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("bin"), "playergency-launcher");
    let staged = paths.staged(&v("0.2.0"));
    std::fs::create_dir_all(staged.parent().unwrap()).unwrap();
    let mut held = fake_launcher("0.2.0");
    held.extend_from_slice(b"sleep 60000\n");
    std::fs::write(&staged, &held).unwrap();
    let mut child = std::process::Command::new(&staged)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.contains("0.2.0"), "{line:?}");
    let body = fake_launcher("0.2.0");
    std::fs::write(install::part_path(&staged), &body).unwrap();
    let sha = install::sha256_file(&install::part_path(&staged)).unwrap();
    let done = install::finish_staging(&paths, &v("0.2.0"), body.len() as u64, &sha);
    let now = std::fs::read(&staged);
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(done.unwrap().path, staged);
    assert_eq!(now.unwrap(), body);
}

#[tokio::test]
async fn a_paused_download_resumes_with_a_range_request() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let url = format!("{}/bin/0.2.0", server.uri());
    let env = key.envelope(&manifest("test", "0.2.0", "0.1.0", &url, &body));
    Mock::given(method("GET"))
        .and(path(format!(
            "/channel/{}",
            pgl_update::channel_file("test", pgl_update::TARGET)
        )))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(env))
        .mount(&server)
        .await;
    let tail = body.clone();
    Mock::given(method("GET"))
        .and(path("/bin/0.2.0"))
        .and(header_exists("Range"))
        .respond_with(move |req: &Request| {
            let range = req.headers.get("Range").unwrap().to_str().unwrap();
            let from: usize = range
                .trim_start_matches("bytes=")
                .trim_end_matches('-')
                .parse()
                .unwrap();
            ResponseTemplate::new(206)
                .insert_header(
                    "Content-Range",
                    format!("bytes {from}-{}/{}", tail.len() - 1, tail.len()).as_str(),
                )
                .set_body_bytes(tail[from..].to_vec())
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/bin/0.2.0"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, None);
    let Found::Available(offer) = up.check(Channel::Test).await.unwrap() else {
        panic!()
    };
    // A game starts at once: the first chunk is kept.
    let paused = AtomicBool::new(true);
    let err = up.download(&offer, &paused, &|_, _| {}).await.unwrap_err();
    assert!(err.is_pause(), "{err}");
    let part = install::part_path(&up.paths.staged(&offer.version));
    let kept = std::fs::metadata(&part).unwrap().len();
    assert!(kept > 0 && kept < body.len() as u64, "kept {kept}");
    let staged = up
        .download(&offer, &AtomicBool::new(false), &|_, _| {})
        .await
        .unwrap();
    assert_eq!(std::fs::read(&staged.path).unwrap(), body);
}

#[tokio::test]
async fn the_token_never_goes_to_another_host() {
    let update_host = MockServer::start().await;
    let other = MockServer::start().await;
    let key = Key::new(7);
    // A manifest naming a download elsewhere is refused before any request is made there.
    let env = key.envelope(&manifest(
        "test",
        "0.2.0",
        "0.1.0",
        &format!("{}/b", other.uri()),
        b"x",
    ));
    Mock::given(method("GET"))
        .and(path(format!(
            "/channel/{}",
            pgl_update::channel_file("test", pgl_update::TARGET)
        )))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(env))
        .mount(&update_host)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&update_host, dir.path(), &key, Some("read-token"));
    assert!(up.check(Channel::Test).await.is_err());
    assert!(other.received_requests().await.unwrap().is_empty());
    assert!(!format!("{:?}", Token::new("secret-value").unwrap()).contains("secret"));
}

#[tokio::test]
async fn server_errors_are_errors_not_offers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &Key::new(7), None);
    let err = up.check(Channel::Test).await.unwrap_err();
    assert!(err.to_string().contains("404"), "{err}");
}

/// scripts/sign-manifest.sh (openssl, the real key from Sezam) makes what the launcher accepts: the fixture is
/// a harmless manifest (version 0.0.0-fixture, a download elsewhere) signed by the release key, and the key
/// compiled in is scripts/release.pub's.
#[test]
fn the_release_script_signs_what_the_launcher_accepts() {
    let pubfile = include_str!("../../../scripts/release.pub");
    let line = pubfile.lines().last().unwrap().trim();
    assert_eq!(line, pgl_update::DEFAULT_PUBKEY);
    let key = PublicKey::parse(pubfile).unwrap();
    let env = include_bytes!("fixtures/release-key-envelope.json");
    let expect = |current: &str| {
        manifest::check(
            env,
            &Expect {
                key: &key,
                channel: "test",
                target: "linux-x86_64",
                current: &v(current),
                bad: &[],
                origin: "https://updates.example",
            },
        )
    };
    // Signature good, then the anti-rollback says no.
    assert_eq!(expect("0.1.0"), Ok(Found::UpToDate));
    // (Its min_from is 0.0.0: a pre-release before it is too old, which also needs the signature good.)
    assert!(matches!(expect("0.0.0-a"), Ok(Found::TooOld { .. })));
    // Another key refuses it.
    assert_eq!(
        manifest::check(
            env,
            &Expect {
                key: &Key::new(7).public(),
                channel: "test",
                target: "linux-x86_64",
                current: &v("0.0.0-a"),
                bad: &[],
                origin: "https://updates.example",
            },
        ),
        Err(ManifestError::Signature)
    );
}

/// The real signed Windows program through the updater, run by the Windows check
/// only: PGL_SIGNED_EXE (a release exe signed by the rig's test certificate), PGL_SIGNED_VERSION (its version) and
/// PGL_SIGNED_OUT (a folder: the installed program is left there for verify-signature.ps1). The manifest names the
/// signed bytes' sha256, the updater downloads, checks, runs `--version` and installs them, and the file it installs
/// is the signed file, byte for byte. Without the variables it does nothing (every other run).
#[tokio::test]
async fn a_signed_windows_program_is_downloaded_and_installed_as_it_is() {
    let (Ok(exe), Ok(version), Ok(out)) = (
        std::env::var("PGL_SIGNED_EXE"),
        std::env::var("PGL_SIGNED_VERSION"),
        std::env::var("PGL_SIGNED_OUT"),
    ) else {
        return;
    };
    let body = std::fs::read(&exe).unwrap();
    let server = MockServer::start().await;
    let key = Key::new(9);
    let url = format!("{}/bin/{version}", server.uri());
    // The installed version: a pre-release below the signed one (0.0.1-check.1 < 0.0.1-check.2 < 0.0.1).
    let from = "0.0.0-signcheck";
    let env = key.envelope(&manifest("test", &version, from, &url, &body));
    Mock::given(method("GET"))
        .and(path(format!(
            "/channel/{}",
            pgl_update::channel_file("test", pgl_update::TARGET)
        )))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(env))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/bin/{version}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
        .mount(&server)
        .await;
    let dir = std::path::PathBuf::from(out);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut up = updater(&server, &dir, &key, None);
    up.current = v(from);
    up.paths = Paths::new(&dir, "playergency-launcher.exe");
    std::fs::write(up.paths.target(), fake_launcher(from)).unwrap();
    let found = up.check(Channel::Test).await.unwrap();
    let Found::Available(offer) = found else {
        panic!("no offer of the signed program: {found:?}")
    };
    let staged = up
        .download(&offer, &AtomicBool::new(false), &|_, _| {})
        .await
        .unwrap();
    up.install(&staged).unwrap();
    assert_eq!(
        install::apply_pending(&up.paths, &v(from)).unwrap(),
        install::Applied::Swapped(up.paths.target())
    );
    assert_eq!(
        std::fs::read(up.paths.target()).unwrap(),
        body,
        "the installed program is the signed file"
    );
    println!("signed-update: installed {}", up.paths.target().display());
}

// ---- Update hosts per channel: public channels on GitHub Releases ----

/// The GitHub Releases layout on local stand-ins: `gh` plays github.com (channel files in the fixed release
/// `updates`, each version's files in `v<version>`), every download answering 302 to `assets` (GitHub's asset host).
/// The client is the production one ([`Source::open`]), so the redirect policy under test is the shipped policy.
struct GithubStandIn {
    gh: MockServer,
    assets: MockServer,
}

impl GithubStandIn {
    async fn start() -> GithubStandIn {
        GithubStandIn {
            gh: MockServer::start().await,
            assets: MockServer::start().await,
        }
    }

    fn repo(&self) -> String {
        format!("{}/Playergency/launcher", self.gh.uri())
    }

    fn host(&self) -> pgl_update::UpdateHost {
        pgl_update::UpdateHost {
            base: format!("{}/releases/download/updates", self.repo()),
            redirect_origins: vec![self.assets.uri()],
            private: false,
        }
    }

    /// `releases/download/<tag>/<asset>` on gh: 302 to `redirect_to` (the asset host's signed URL).
    async fn redirect(&self, tag: &str, asset: &str, redirect_to: &str) {
        Mock::given(method("GET"))
            .and(path(format!(
                "/Playergency/launcher/releases/download/{tag}/{asset}"
            )))
            .respond_with(ResponseTemplate::new(302).insert_header("Location", redirect_to))
            .mount(&self.gh)
            .await;
    }

    fn updater(&self, dir: &std::path::Path, key: &Key, current: &str) -> SelfUpdater {
        // A test install's read token is there: a public host must never get it.
        let token = Token::new("read-token");
        let source = Source::open(&self.host(), token, "pgl-test", true).unwrap();
        SelfUpdater {
            sources: Sources::per_channel(vec![(Channel::Stable, source)]),
            paths: Paths::new(dir, "playergency-launcher"),
            key: key.public(),
            current: v(current),
        }
    }

    async fn no_token_anywhere(&self) {
        for s in [&self.gh, &self.assets] {
            for r in s.received_requests().await.unwrap() {
                assert!(
                    !r.headers.contains_key("authorization"),
                    "a token went to {}",
                    r.url
                );
            }
        }
    }
}

#[tokio::test]
async fn a_github_channel_follows_the_asset_redirect_with_media_resume_and_no_token() {
    let s = GithubStandIn::start().await;
    let key = Key::new(7);
    let body = fake_launcher("1.0.0");
    let clip = b"clip-bytes".to_vec();
    let asset = format!("playergency-launcher-{TARGET}");
    let url = format!("{}/releases/download/v1.0.0/{asset}", s.repo());
    let text = manifest("stable", "1.0.0", "0.0.0", &url, &body);
    let mut m: serde_json::Value = serde_json::from_str(&text).unwrap();
    m["media"] = serde_json::json!([{
        "file": "m-0123.webm",
        "url": format!("{}/releases/download/v1.0.0/m-0123.webm", s.repo()),
        "sha256": hex::encode(<Sha256 as sha2::Digest>::digest(&clip)),
        "size": clip.len(),
    }]);
    let env = key.envelope(&serde_json::to_string(&m).unwrap());
    let chan = pgl_update::channel_file("stable", TARGET);
    s.redirect(
        "updates",
        &chan,
        &format!("{}/a/chan?sig=1", s.assets.uri()),
    )
    .await;
    s.redirect("v1.0.0", &asset, &format!("{}/a/bin?sig=2", s.assets.uri()))
        .await;
    s.redirect(
        "v1.0.0",
        "m-0123.webm",
        &format!("{}/a/clip?sig=3", s.assets.uri()),
    )
    .await;
    // The conditional GET survives the hop: the validator comes back to the asset host.
    Mock::given(method("GET"))
        .and(path("/a/chan"))
        .and(header_exists("If-Modified-Since"))
        .respond_with(ResponseTemplate::new(304))
        .with_priority(1)
        .expect(1)
        .mount(&s.assets)
        .await;
    Mock::given(method("GET"))
        .and(path("/a/chan"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Last-Modified", "Sat, 12 Dec 2026 13:00:00 GMT")
                .set_body_bytes(env),
        )
        .mount(&s.assets)
        .await;
    // Range resume survives the hop too: the first 4 bytes are already in the part file.
    Mock::given(method("GET"))
        .and(path("/a/bin"))
        .and(header("Range", "bytes=4-"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header(
                    "Content-Range",
                    format!("bytes 4-{}/{}", body.len() - 1, body.len()).as_str(),
                )
                .set_body_bytes(body[4..].to_vec()),
        )
        .expect(1)
        .mount(&s.assets)
        .await;
    Mock::given(method("GET"))
        .and(path("/a/clip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(clip.clone()))
        .expect(1)
        .mount(&s.assets)
        .await;

    let dir = tempfile::tempdir().unwrap();
    // A test install (0.1.1-test.29) switched to Stabilny is offered 1.0.0.
    let up = s.updater(dir.path(), &key, "0.1.1-test.29");
    let Found::Available(offer) = up.check(Channel::Stable).await.unwrap() else {
        panic!("1.0.0 not offered")
    };
    assert_eq!(offer.version, v("1.0.0"));
    let again = up.check(Channel::Stable).await.unwrap();
    assert!(matches!(again, Found::Available(_)), "cached: {again:?}");
    let part = install::part_path(&up.paths.staged(&offer.version));
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, &body[..4]).unwrap();
    let pause = AtomicBool::new(false);
    let staged = up.download(&offer, &pause, &|_, _| {}).await.unwrap();
    assert_eq!(std::fs::read(&staged.path).unwrap(), body);
    assert!(install::media_missing(&up.paths, &offer.media).is_empty());
    assert_eq!(
        std::fs::read(up.paths.media_dir().join("m-0123.webm")).unwrap(),
        clip
    );
    s.no_token_anywhere().await;
}

#[tokio::test]
async fn a_github_channel_refuses_other_hosts() {
    let s = GithubStandIn::start().await;
    let evil = MockServer::start().await;
    let key = Key::new(7);
    let chan = pgl_update::channel_file("stable", TARGET);
    // A redirect off the update hosts: refused, nothing is requested there.
    s.redirect("updates", &chan, &format!("{}/x", evil.uri()))
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&evil)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let up = s.updater(dir.path(), &key, "0.1.0");
    let err = up.check(Channel::Stable).await.unwrap_err();
    assert!(matches!(err, pgl_update::UpdateError::Fetch(_)), "{err}");

    // The asset host is a redirect target only: a manifest naming it as its download is refused.
    let s = GithubStandIn::start().await;
    let body = fake_launcher("1.0.0");
    let env = key.envelope(&manifest(
        "stable",
        "1.0.0",
        "0.0.0",
        &format!("{}/a/bin", s.assets.uri()),
        &body,
    ));
    Mock::given(method("GET"))
        .and(path(format!(
            "/Playergency/launcher/releases/download/updates/{chan}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(env))
        .mount(&s.gh)
        .await;
    let up = s.updater(dir.path(), &key, "0.1.0");
    let err = up.check(Channel::Stable).await.unwrap_err();
    assert!(
        matches!(
            err,
            pgl_update::UpdateError::Manifest(ManifestError::BadUrl(_))
        ),
        "{err}"
    );
    assert!(s.assets.received_requests().await.unwrap().is_empty());
    s.no_token_anywhere().await;
}

#[test]
fn final_one_zero_reaches_the_test_channel_too() {
    // 0.1.1-test.29 < 1.0.0-test.1 < 1.0.0: the test installs move to 1.0.0 on the update host test channel.
    assert!(v("0.1.1-test.29") < v("1.0.0-test.1"));
    assert!(v("1.0.0-test.1") < v("1.0.0"));
    let key = Key::new(7);
    for current in ["0.1.1-test.29", "1.0.0-test.1"] {
        let m = manifest(
            "test",
            "1.0.0",
            "0.0.0",
            "https://updates.example/b/1.0.0",
            b"bin",
        );
        let found = check(&key.public(), &key.envelope(&m), current, &[]).unwrap();
        assert!(
            matches!(&found, Found::Available(o) if o.version == v("1.0.0")),
            "{current}: {found:?}"
        );
    }
}

/// What scripts/release.sh lays out for GitHub (`--publish-target github --dry-run`, signed by the real
/// scripts/sign-manifest.sh with a throwaway key; scripts/release-selftest --github-layout) is what this updater reads:
/// every file served at its GitHub path, each download redirected to the asset host, the clips included.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn the_release_scripts_github_layout_is_what_the_updater_reads() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("scripts/release-selftest").exists() {
        return; // the public tree has no release scripts
    }
    let s = GithubStandIn::start().await;
    let out = tempfile::tempdir().unwrap();
    let run = std::process::Command::new(root.join("scripts/release-selftest"))
        .arg("--github-layout")
        .arg(out.path())
        .arg(s.repo())
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "release-selftest --github-layout: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let dl = out.path().join("releases/download");
    let mut served = 0;
    for tag in std::fs::read_dir(&dl).unwrap().flatten() {
        let tag_name = tag.file_name().to_string_lossy().to_string();
        for f in std::fs::read_dir(tag.path()).unwrap().flatten() {
            let asset = f.file_name().to_string_lossy().to_string();
            let at = format!("/a/{tag_name}/{asset}");
            s.redirect(&tag_name, &asset, &format!("{}{at}?sig=x", s.assets.uri()))
                .await;
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(
                    ResponseTemplate::new(200).set_body_bytes(std::fs::read(f.path()).unwrap()),
                )
                .mount(&s.assets)
                .await;
            served += 1;
        }
    }
    assert_eq!(
        served, 6,
        "channel file, binary, tarball, clip, signed checksums and their signature"
    );
    let pubkey = std::fs::read_to_string(out.path().join("release.pub")).unwrap();
    // The signed checksums verify with minisign's own rules (the minisign-verify crate, not the scripts' openssl).
    // One SHA256SUMS for the release, listing the downloads only (the updater's files are on `updates`).
    let rel = dl.join("v9.9.12");
    let sums = std::fs::read(rel.join("SHA256SUMS")).unwrap();
    let sig = std::fs::read_to_string(rel.join("SHA256SUMS.minisig")).unwrap();
    let key_line = pubkey
        .lines()
        .find(|l| !l.starts_with("untrusted comment:"))
        .unwrap();
    minisign_verify::PublicKey::from_base64(key_line.trim())
        .unwrap()
        .verify(
            &sums,
            &minisign_verify::Signature::decode(&sig).unwrap(),
            false,
        )
        .expect("SHA256SUMS is signed by the release key");
    let listed = String::from_utf8(sums).unwrap();
    assert_eq!(listed.lines().count(), 1, "{listed}");
    let asset = "playergency-launcher-9.9.12-linux-x86_64.tar.gz";
    let line = listed
        .lines()
        .find(|l| l.ends_with(&format!("  {asset}")))
        .unwrap_or_else(|| panic!("{asset} not in SHA256SUMS: {listed}"));
    let sha = hex::encode(<Sha256 as sha2::Digest>::digest(
        std::fs::read(rel.join(asset)).unwrap(),
    ));
    assert!(line.starts_with(&sha), "{asset}: {line}");
    let dir = tempfile::tempdir().unwrap();
    let mut up = s.updater(dir.path(), &Key::new(7), "0.1.0");
    up.key = PublicKey::parse(&pubkey).unwrap();
    let found = up.check(Channel::Stable).await.unwrap();
    let Found::Available(offer) = found else {
        panic!("9.9.12 not offered: {found:?}")
    };
    assert_eq!(offer.version, v("9.9.12"));
    assert_eq!(offer.media.len(), 1);
    let pause = AtomicBool::new(false);
    let staged = up.download(&offer, &pause, &|_, _| {}).await.unwrap();
    assert_eq!(
        std::fs::read(&staged.path).unwrap(),
        std::fs::read(dl.join("updates/playergency-launcher-9.9.12-linux-x86_64")).unwrap()
    );
    assert!(install::media_missing(&up.paths, &offer.media).is_empty());
    s.no_token_anywhere().await;
}

/// Self-completion's channel: a manifest of `version` naming `media` (file, bytes) on the stand-in's origin, each file
/// served at `/media/<file>`.
async fn completion_channel(
    server: &MockServer,
    key: &Key,
    version: &str,
    media: &[(&str, &[u8])],
) -> Vec<pgl_update::complete::MediaReq> {
    let body = fake_launcher(version);
    let url = format!("{}/bin/{version}", server.uri());
    let mut m: serde_json::Value =
        serde_json::from_str(&manifest("test", version, "0.0.0", &url, &body)).unwrap();
    m["media"] = serde_json::Value::Array(
        media
            .iter()
            .map(|(f, b)| {
                serde_json::json!({
                    "file": f,
                    "url": format!("{}/media/{f}", server.uri()),
                    "sha256": hex::encode(<Sha256 as sha2::Digest>::digest(b)),
                    "size": b.len(),
                })
            })
            .collect(),
    );
    let env = key.envelope(&serde_json::to_string(&m).unwrap());
    Mock::given(method("GET"))
        .and(path(format!(
            "/channel/{}",
            pgl_update::channel_file("test", TARGET)
        )))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(env))
        .mount(server)
        .await;
    media.iter().map(|(f, b)| media_req(f, b)).collect()
}

fn media_req(file: &str, body: &[u8]) -> pgl_update::complete::MediaReq {
    pgl_update::complete::MediaReq::new(
        file,
        &hex::encode(<Sha256 as sha2::Digest>::digest(body)),
        body.len() as u64,
    )
    .unwrap()
}

async fn serve_media(server: &MockServer, file: &str, body: &[u8], times: u64) {
    Mock::given(method("GET"))
        .and(path(format!("/media/{file}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body.to_vec()))
        .expect(times)
        .mount(server)
        .await;
}

/// The running version's own files: an install with none (an update by a launcher that did not know them) gets each
/// from the channel's signed manifest, a file with other bytes is replaced, a complete install asks nothing at all.
#[tokio::test]
async fn self_completion_fetches_missing_and_wrong_files_then_asks_nothing() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let (a, b) = (b"still-bytes".as_slice(), b"tile-bytes".as_slice());
    let reqs = completion_channel(&server, &key, "0.1.0", &[("a.png", a), ("b.webm", b)]).await;
    serve_media(&server, "a.png", a, 1).await;
    serve_media(&server, "b.webm", b, 1).await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, Some("tok"));
    // a.png missing; b.webm there with other bytes of the same size
    std::fs::create_dir_all(up.paths.media_dir()).unwrap();
    std::fs::write(up.paths.media_file("b.webm"), b"tile-BYTES").unwrap();
    let pause = AtomicBool::new(false);
    let done = up.complete(Channel::Test, &reqs, &pause).await.unwrap();
    assert!(done.complete(), "{done:?}");
    assert_eq!(done.fetched, ["a.png", "b.webm"]);
    assert_eq!(std::fs::read(up.paths.media_file("a.png")).unwrap(), a);
    assert_eq!(std::fs::read(up.paths.media_file("b.webm")).unwrap(), b);
    // Complete now: no request (the mocks' expect(1) and the envelope's count below hold it).
    let requests = server.received_requests().await.unwrap().len();
    let again = up.complete(Channel::Test, &reqs, &pause).await.unwrap();
    assert_eq!(again, Default::default());
    assert_eq!(server.received_requests().await.unwrap().len(), requests);
    // The private host's token went along (the same Source as the updater's).
    let reqs_seen = server.received_requests().await.unwrap();
    assert!(
        reqs_seen
            .iter()
            .all(|r| r.headers.get("Authorization").is_some()),
        "every request to the private host carries its read token"
    );
}

/// A download cut off earlier (a game started, the launcher quit) resumes with a Range request.
#[tokio::test]
async fn self_completion_resumes_a_partial_download() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let clip = b"0123456789abcdef".as_slice();
    let reqs = completion_channel(&server, &key, "0.1.0", &[("c.webm", clip)]).await;
    Mock::given(method("GET"))
        .and(path("/media/c.webm"))
        .and(header("Range", "bytes=6-"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("Content-Range", "bytes 6-15/16")
                .set_body_bytes(clip[6..].to_vec()),
        )
        .expect(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, None);
    std::fs::create_dir_all(up.paths.media_dir()).unwrap();
    std::fs::write(up.paths.media_part("c.webm"), &clip[..6]).unwrap();
    let done = up
        .complete(Channel::Test, &reqs, &AtomicBool::new(false))
        .await
        .unwrap();
    assert_eq!(done.fetched, ["c.webm"]);
    assert_eq!(std::fs::read(up.paths.media_file("c.webm")).unwrap(), clip);
    assert!(!up.paths.media_part("c.webm").exists());
}

/// The channel already names a newer version: the files it shares with the running one (same bytes) are taken from
/// it; one it no longer names stays missing (tried again later), never replaced by another file of the same name.
#[tokio::test]
async fn self_completion_on_a_channel_that_moved_on() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let shared = b"shared-still".as_slice();
    let ours = b"our-old-tile".as_slice();
    let theirs = b"new-tile-of-0.2.0".as_slice();
    completion_channel(
        &server,
        &key,
        "0.2.0",
        &[("s.png", shared), ("t.webm", theirs)],
    )
    .await;
    serve_media(&server, "s.png", shared, 1).await;
    serve_media(&server, "t.webm", theirs, 0).await;
    let reqs = [media_req("s.png", shared), media_req("t.webm", ours)];
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, None); // runs 0.1.0
    let done = up
        .complete(Channel::Test, &reqs, &AtomicBool::new(false))
        .await
        .unwrap();
    assert_eq!(done.fetched, ["s.png"]);
    assert_eq!(done.missing, ["t.webm"]);
    assert!(!done.complete());
    assert!(!up.paths.media_file("t.webm").exists());
}

/// No connection: an error, nothing written; the same call succeeds once the host answers again. A file whose
/// download is refused or does not match stays missing without stopping the others.
#[tokio::test]
async fn self_completion_offline_and_a_bad_file() {
    let key = Key::new(7);
    let dir = tempfile::tempdir().unwrap();
    let good = b"good".as_slice();
    let reqs = [media_req("g.png", good), media_req("x.webm", b"expected")];
    {
        // A host that is gone: a port nothing listens on. Never a dropped MockServer: wiremock's pool keeps its port
        // open and hands it to the next test that starts one, which then gets this test's requests.
        let up = updater_at("http://127.0.0.1:1", dir.path(), &key, None);
        let err = up
            .complete(Channel::Test, &reqs, &AtomicBool::new(false))
            .await
            .unwrap_err();
        assert!(matches!(err, pgl_update::UpdateError::Fetch(_)), "{err:?}");
        assert!(!up.paths.media_file("g.png").exists());
    }
    let server = MockServer::start().await;
    completion_channel(
        &server,
        &key,
        "0.1.0",
        &[("g.png", good), ("x.webm", b"expected".as_slice())],
    )
    .await;
    serve_media(&server, "g.png", good, 1).await;
    // x.webm served with other bytes: refused and deleted.
    serve_media(&server, "x.webm", b"tampered", 1).await;
    let up = updater(&server, dir.path(), &key, None);
    let done = up
        .complete(Channel::Test, &reqs, &AtomicBool::new(false))
        .await
        .unwrap();
    assert_eq!(done.fetched, ["g.png"]);
    assert_eq!(done.missing, ["x.webm"]);
    assert!(!up.paths.media_file("x.webm").exists());
    assert!(!up.paths.media_part("x.webm").exists());
}

/// A manifest signed by another key gives no file at all.
#[tokio::test]
async fn self_completion_trusts_only_the_release_key() {
    let server = MockServer::start().await;
    let reqs = completion_channel(
        &server,
        &Key::new(9),
        "0.1.0",
        &[("a.png", b"aaa".as_slice())],
    )
    .await;
    serve_media(&server, "a.png", b"aaa", 0).await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &Key::new(7), None);
    let err = up
        .complete(Channel::Test, &reqs, &AtomicBool::new(false))
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            pgl_update::UpdateError::Manifest(ManifestError::Signature)
        ),
        "{err:?}"
    );
    assert!(!up.paths.media_file("a.png").exists());
}

/// A game starting pauses the round at its next chunk; the part stays for the resume.
#[tokio::test]
async fn self_completion_pauses_for_a_game() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let clip = vec![5u8; 64 * 1024];
    let reqs = completion_channel(&server, &key, "0.1.0", &[("p.webm", clip.as_slice())]).await;
    serve_media(&server, "p.webm", &clip, 1).await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, None);
    let err = up
        .complete(Channel::Test, &reqs, &AtomicBool::new(true))
        .await
        .unwrap_err();
    assert!(err.is_pause(), "{err:?}");
    assert!(up.paths.media_part("p.webm").exists());
    assert!(!up.paths.media_file("p.webm").exists());
}

/// A server that answers a Range request with another range is never spliced onto the part: the part goes and the
/// round fails (the next one starts from zero); a cut connection keeps the part for the resume.
#[tokio::test]
async fn self_completion_refuses_a_wrong_range_and_keeps_a_cut_part() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let clip = b"0123456789abcdef".as_slice();
    let reqs = completion_channel(&server, &key, "0.1.0", &[("c.webm", clip)]).await;
    Mock::given(method("GET"))
        .and(path("/media/c.webm"))
        .and(header("Range", "bytes=6-"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("Content-Range", "bytes 0-15/16")
                .set_body_bytes(clip.to_vec()),
        )
        .expect(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, None);
    std::fs::create_dir_all(up.paths.media_dir()).unwrap();
    std::fs::write(up.paths.media_part("c.webm"), &clip[..6]).unwrap();
    let done = up
        .complete(Channel::Test, &reqs, &AtomicBool::new(false))
        .await
        .unwrap();
    assert_eq!(done.missing, ["c.webm"]);
    assert_eq!(done.errors.len(), 1, "{done:?}");
    assert!(!up.paths.media_file("c.webm").exists());
    assert!(
        !up.paths.media_part("c.webm").exists(),
        "never spliced, never resumed"
    );
}

#[tokio::test]
async fn self_completion_keeps_the_part_of_a_server_hiccup() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let clip = b"0123456789abcdef".as_slice();
    let reqs = completion_channel(&server, &key, "0.1.0", &[("c.webm", clip)]).await;
    Mock::given(method("GET"))
        .and(path("/media/c.webm"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, None);
    std::fs::create_dir_all(up.paths.media_dir()).unwrap();
    std::fs::write(up.paths.media_part("c.webm"), &clip[..6]).unwrap();
    let done = up
        .complete(Channel::Test, &reqs, &AtomicBool::new(false))
        .await
        .unwrap();
    assert_eq!(done.missing, ["c.webm"]);
    assert_eq!(
        std::fs::read(up.paths.media_part("c.webm")).unwrap(),
        &clip[..6],
        "a 503 keeps what arrived for the next round's Range request"
    );
}

#[tokio::test]
async fn self_completion_drops_the_part_of_a_refusal() {
    let server = MockServer::start().await;
    let key = Key::new(7);
    let clip = b"0123456789abcdef".as_slice();
    let reqs = completion_channel(&server, &key, "0.1.0", &[("c.webm", clip)]).await;
    Mock::given(method("GET"))
        .and(path("/media/c.webm"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let up = updater(&server, dir.path(), &key, None);
    std::fs::create_dir_all(up.paths.media_dir()).unwrap();
    std::fs::write(up.paths.media_part("c.webm"), &clip[..6]).unwrap();
    let done = up
        .complete(Channel::Test, &reqs, &AtomicBool::new(false))
        .await
        .unwrap();
    assert_eq!(done.missing, ["c.webm"]);
    assert!(!up.paths.media_part("c.webm").exists());
}
