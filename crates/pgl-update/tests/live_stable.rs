//! The stable channel as published on GitHub, read by the updater's own code (network; run by hand after a publish or
//! a change of the release's layout): `cargo test -p pgl-update --test live_stable -- --ignored`.
//! `PGL_LIVE_VERSION` (default: the workspace version) is the version the channel must name; `PGL_LIVE_TARGETS`
//! (comma-separated) limits the targets.
//! For every target: the channel file passes the signature and format checks with the compiled-in key, an install of
//! that version finds itself up to date, an older one is offered exactly that version, and the program and every data
//! file the manifest names download through the updater's own client (origin and redirect rules) with the manifest's
//! size and sha256.

#![allow(clippy::unwrap_used)] // a test file

use pgl_update::http::Source;
use pgl_update::manifest::{self, Expect, Found, PublicKey};
use pgl_update::{Version, channel_file, pubkey_text, update_host};
use sha2::{Digest, Sha256};
use std::sync::atomic::AtomicBool;

const TARGETS: [&str; 4] = [
    "linux-x86_64",
    "linux-aarch64",
    "windows-x86_64",
    "windows-aarch64",
];

async fn fetched(source: &Source, url: &str, size: u64, sha: &[u8; 32], dir: &std::path::Path) {
    let part = dir.join(url.rsplit('/').next().unwrap());
    let pause = AtomicBool::new(false);
    source
        .download(url, &part, size, &pause, &|_, _| {})
        .await
        .unwrap_or_else(|e| panic!("{url}: {e}"));
    let bytes = std::fs::read(&part).unwrap();
    assert_eq!(bytes.len() as u64, size, "{url}: size");
    assert_eq!(Sha256::digest(&bytes).as_slice(), sha, "{url}: sha256");
}

#[tokio::test]
#[ignore = "network: the live stable channel on GitHub"]
async fn live_stable_channel_serves_every_target() {
    let want: Version = std::env::var("PGL_LIVE_VERSION")
        .unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string())
        .parse()
        .unwrap();
    let host = update_host(pgl_update::channel::Channel::Stable).expect("stable host");
    let source =
        Source::open(&host, None, "PlayergencyLauncher/live-check", false).expect("source");
    let key = PublicKey::parse(pubkey_text()).unwrap();
    let older: Version = "0.0.1".parse().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let client = reqwest::Client::new();
    let only = std::env::var("PGL_LIVE_TARGETS").unwrap_or_default();
    for target in TARGETS
        .into_iter()
        .filter(|t| only.is_empty() || only.split(',').any(|o| o == *t))
    {
        let url = format!("{}/{}", host.base, channel_file("stable", target));
        let env = client
            .get(&url)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        let env = env.bytes().await.unwrap();
        let expect = |current| Expect {
            key: &key,
            channel: "stable",
            target,
            current,
            bad: &[],
            origin: source.origin(),
        };
        assert!(
            matches!(manifest::check(&env, &expect(&want)), Ok(Found::UpToDate)),
            "{target}: an install of {want} must find itself up to date"
        );
        let Ok(Found::Available(offer)) = manifest::check(&env, &expect(&older)) else {
            panic!("{target}: an older install is offered nothing")
        };
        assert_eq!(offer.version, want, "{target}");
        fetched(&source, &offer.url, offer.size, &offer.sha256, dir.path()).await;
        for m in &offer.media {
            fetched(&source, &m.url, m.size, &m.sha256, dir.path()).await;
        }
        println!(
            "{target}: {} ok, {} data files ok, {}",
            offer.version,
            offer.media.len(),
            offer.url
        );
    }
}
