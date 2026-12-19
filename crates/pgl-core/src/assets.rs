//! Asset index and the asset objects it lists.

use crate::download::{Download, Hash};
use crate::error::{Error, Result};
use crate::fsutil::{blocking, write_atomic};
use crate::layout::{Layout, safe_join, safe_segment};
use crate::mojang::version::AssetIndexRef;
use crate::net::{Endpoints, JSON_MAX, get_bytes};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashSet};

#[derive(Deserialize)]
struct IndexFile {
    objects: BTreeMap<String, IndexObject>,
    /// 1.6 to 1.7.2 (`legacy`): the game reads the objects by name from `assets/virtual/<id>/`.
    #[serde(default, rename = "virtual")]
    is_virtual: bool,
    /// Before 1.6 (`pre-1.6`): the game reads them by name from its folder's `resources/`.
    #[serde(default)]
    map_to_resources: bool,
}

/// How a version reads its asset objects (the index's own flags).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetLayout {
    /// By hash from `assets/objects/` (1.7.3 on).
    Objects,
    /// By name from `assets/virtual/<id>/`.
    Virtual,
    /// By name from the game folder's `resources/` (filled from `assets/virtual/<id>/`).
    Resources,
}

/// The index's layout flags.
pub(crate) fn index_layout(body: &[u8]) -> Result<AssetLayout> {
    let parsed: IndexFile = serde_json::from_slice(body).map_err(|source| Error::Parse {
        what: "asset index".into(),
        source,
    })?;
    Ok(if parsed.map_to_resources {
        AssetLayout::Resources
    } else if parsed.is_virtual {
        AssetLayout::Virtual
    } else {
        AssetLayout::Objects
    })
}

/// `assets/virtual/<id>`: the objects of a virtual or pre-1.6 index under their names.
pub(crate) fn virtual_dir(layout: &Layout, id: &str) -> Result<std::path::PathBuf> {
    safe_join(&layout.assets().join("virtual"), safe_segment(id)?)
}

/// Every object of the index at `assets/virtual/<id>/<name>` (a hard link to the object, a copy where linking
/// fails), when not there with its size already. Names are paths inside that folder (`safe_join`).
pub(crate) fn materialize_virtual(layout: &Layout, id: &str, body: &[u8]) -> Result<()> {
    let parsed: IndexFile = serde_json::from_slice(body).map_err(|source| Error::Parse {
        what: "asset index".into(),
        source,
    })?;
    let root = virtual_dir(layout, id)?;
    for (name, obj) in &parsed.objects {
        let hash = obj.hash.to_ascii_lowercase();
        if hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::BadData(format!(
                "asset {name}: hash is not 40 hex characters"
            )));
        }
        let to = safe_join(&root, name)?;
        place_copy(&object_path(layout, &hash), &to, obj.size)?;
    }
    Ok(())
}

/// `from` at `to` unless `to` is a file of `size` already: a hard link, else a copy (written beside, renamed).
fn place_copy(from: &std::path::Path, to: &std::path::Path, size: u64) -> Result<()> {
    if std::fs::metadata(to).is_ok_and(|m| m.is_file() && m.len() == size) {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
    }
    let _ = std::fs::remove_file(to);
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    let part = part_of(to);
    std::fs::copy(from, &part).map_err(|e| io_err(from, e))?;
    std::fs::rename(&part, to).map_err(|e| io_err(to, e))
}

/// A pre-1.6 game's `resources/` (in `game_dir`), filled from the store's `assets/virtual/<tree>` (`tree` is
/// [`crate::mojang::resolve::ResolvedVersion::resources`]): every file missing there or of another size is
/// copied (never linked: the game may write there). Files the game added are kept.
pub fn fill_resources(layout: &Layout, tree: &str, game_dir: &std::path::Path) -> Result<()> {
    let from = safe_join(&layout.assets(), tree)?;
    let to = game_dir.join("resources");
    copy_tree(&from, &to)
}

/// `<path>.pgl-part`, the copy's name until it is complete.
fn part_of(p: &std::path::Path) -> std::path::PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".pgl-part");
    s.into()
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(to).map_err(|e| io_err(to, e))?;
    for entry in std::fs::read_dir(from).map_err(|e| io_err(from, e))? {
        let entry = entry.map_err(|e| io_err(from, e))?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().map_err(|e| io_err(&src, e))?;
        if kind.is_dir() {
            copy_tree(&src, &dst)?;
        } else if kind.is_file() {
            let size = entry.metadata().map_err(|e| io_err(&src, e))?.len();
            if !std::fs::metadata(&dst).is_ok_and(|m| m.is_file() && m.len() == size) {
                let part = part_of(&dst);
                std::fs::copy(&src, &part).map_err(|e| io_err(&src, e))?;
                std::fs::rename(&part, &dst).map_err(|e| io_err(&dst, e))?;
            }
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct IndexObject {
    hash: String,
    size: u64,
}

fn io_err(path: &std::path::Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The distinct objects of an asset index: `(lower-case sha1, size)`, every hash checked to be
/// 40 hex characters.
pub(crate) fn index_objects(body: &[u8]) -> Result<Vec<(String, u64)>> {
    let parsed: IndexFile = serde_json::from_slice(body).map_err(|source| Error::Parse {
        what: "asset index".into(),
        source,
    })?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (name, obj) in &parsed.objects {
        if obj.hash.len() != 40 || !obj.hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::BadData(format!(
                "asset {name}: hash is not 40 hex characters"
            )));
        }
        let hash = obj.hash.to_ascii_lowercase();
        if seen.insert(hash.clone()) {
            out.push((hash, obj.size));
        }
    }
    Ok(out)
}

/// `assets/objects/<first two>/<hash>` of a checked hash.
pub(crate) fn object_path(layout: &Layout, hash: &str) -> std::path::PathBuf {
    layout.assets().join("objects").join(&hash[..2]).join(hash)
}

/// `assets/indexes/<id>.json`; the id must be one safe segment.
pub(crate) fn index_path(layout: &Layout, id: &str) -> Result<std::path::PathBuf> {
    safe_join(
        &layout.assets().join("indexes"),
        &format!("{}.json", safe_segment(id)?),
    )
}

/// Downloads and verifies the asset index, then lists one `Download` per distinct object.
pub async fn asset_downloads(
    client: &reqwest::Client,
    ep: &Endpoints,
    layout: &Layout,
    idx: &AssetIndexRef,
) -> Result<Vec<Download>> {
    // The id becomes a file name: it must be one safe segment.
    let indexes = layout.assets().join("indexes");
    let index_path = index_path(layout, &idx.id)?;

    ep.allowed_hosts().check(&idx.url)?;
    let body = get_bytes(client, &idx.url, JSON_MAX).await?;
    if body.len() as u64 != idx.size {
        return Err(Error::SizeMismatch {
            url: idx.url.clone(),
            expected: idx.size,
            actual: body.len() as u64,
        });
    }
    let actual = hex::encode(Sha1::digest(&body));
    if !actual.eq_ignore_ascii_case(&idx.sha1) {
        return Err(Error::HashMismatch {
            url: idx.url.clone(),
            expected: idx.sha1.clone(),
            actual,
        });
    }
    let mut out = Vec::new();
    for (hash, size) in index_objects(&body)? {
        let prefix = &hash[..2];
        out.push(Download {
            url: format!("{}/{prefix}/{hash}", ep.resources),
            dest: object_path(layout, &hash),
            hash: Hash::Sha1(hash.clone()),
            size: Some(size),
            executable: false,
        });
    }

    // Only after everything checked out: write the index atomically.
    let what = index_path.clone();
    blocking(&what, move || {
        std::fs::create_dir_all(&indexes).map_err(|e| io_err(&indexes, e))?;
        write_atomic(&index_path, &body, 0o644)
    })
    .await?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{ClientOpts, http_client};
    use sha1::{Digest, Sha1};
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    fn sha1_hex(b: &[u8]) -> String {
        hex::encode(Sha1::digest(b))
    }

    async fn setup(
        index: &str,
        id: &str,
    ) -> (
        MockServer,
        tempfile::TempDir,
        Layout,
        AssetIndexRef,
        Endpoints,
    ) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/idx.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(index.as_bytes().to_vec()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let idx = AssetIndexRef {
            id: id.into(),
            sha1: sha1_hex(index.as_bytes()),
            size: index.len() as u64,
            url: format!("{}/idx.json", server.uri()),
        };
        let ep = Endpoints::all(&server.uri());
        (server, dir, layout, idx, ep)
    }

    const H1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const H2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[tokio::test]
    async fn asset_index_to_downloads() {
        let index = format!(
            r#"{{"objects":{{"a.ogg":{{"hash":"{H1}","size":10}},"b.ogg":{{"hash":"{H1}","size":10}},"c.ogg":{{"hash":"{H2}","size":20}}}}}}"#
        );
        let (server, _dir, layout, idx, ep) = setup(&index, "17").await;
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let mut d = asset_downloads(&client, &ep, &layout, &idx).await.unwrap();
        d.sort_by(|a, b| a.dest.cmp(&b.dest));
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].dest, layout.assets().join("objects/aa").join(H1));
        assert_eq!(d[0].url, format!("{}/aa/{H1}", ep.resources));
        assert_eq!(d[0].hash, Hash::Sha1(H1.into()));
        assert_eq!(d[0].size, Some(10));
        assert_eq!(d[1].dest, layout.assets().join("objects/bb").join(H2));
        let saved = std::fs::read(layout.assets().join("indexes/17.json")).unwrap();
        assert_eq!(saved, index.as_bytes());
        drop(server);
    }

    #[tokio::test]
    async fn rejects_non_hex_hash() {
        for bad in [
            "../../etc/passwd",
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
            "abc",
        ] {
            let index = format!(r#"{{"objects":{{"a":{{"hash":"{bad}","size":1}}}}}}"#);
            let (_s, _dir, layout, idx, ep) = setup(&index, "17").await;
            let client = http_client(
                ClientOpts { allow_http: true },
                crate::net::AllowedHosts::default(),
            )
            .unwrap();
            assert!(asset_downloads(&client, &ep, &layout, &idx).await.is_err());
        }
    }

    #[tokio::test]
    async fn rejects_bad_index_hash_and_id() {
        let index = r#"{"objects":{}}"#;
        let (_s, _dir, layout, mut idx, ep) = setup(index, "17").await;
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        idx.sha1 = H1.into();
        assert!(asset_downloads(&client, &ep, &layout, &idx).await.is_err());
        assert!(!layout.assets().join("indexes/17.json").exists());

        for id in ["../x", "a/b", "", ".."] {
            let (_s, _dir, layout, idx, ep) = setup(index, id).await;
            assert!(
                asset_downloads(&client, &ep, &layout, &idx).await.is_err(),
                "{id}"
            );
        }
    }

    /// The real pre-1.6 index's flags; a virtual index's objects by name, a pre-1.6 one's then copied into the
    /// game folder's `resources/` (a file the game wrote there stays); a name leaving the folder is refused.
    #[test]
    fn legacy_indexes_place_their_objects_by_name() {
        let pre = include_bytes!("../tests/fixtures/pre-1.6.json");
        assert_eq!(index_layout(pre).unwrap(), AssetLayout::Resources);
        assert_eq!(
            index_layout(br#"{"virtual":true,"objects":{}}"#).unwrap(),
            AssetLayout::Virtual
        );
        assert_eq!(
            index_layout(br#"{"objects":{}}"#).unwrap(),
            AssetLayout::Objects
        );

        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let index = format!(
            r#"{{"map_to_resources":true,"objects":{{"sound/step/grass1.ogg":{{"hash":"{H1}","size":3}},"music/calm1.ogg":{{"hash":"{H2}","size":4}}}}}}"#
        );
        for (h, body) in [(H1, &b"abc"[..]), (H2, &b"defg"[..])] {
            let p = object_path(&layout, h);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        materialize_virtual(&layout, "pre-1.6", index.as_bytes()).unwrap();
        let v = layout.assets().join("virtual/pre-1.6");
        assert_eq!(
            std::fs::read(v.join("sound/step/grass1.ogg")).unwrap(),
            b"abc"
        );
        assert_eq!(std::fs::read(v.join("music/calm1.ogg")).unwrap(), b"defg");
        // Again: nothing to do, nothing broken.
        materialize_virtual(&layout, "pre-1.6", index.as_bytes()).unwrap();

        let game = dir.path().join("game");
        std::fs::create_dir_all(game.join("resources")).unwrap();
        std::fs::write(game.join("resources/mine.txt"), b"kept").unwrap();
        fill_resources(&layout, "virtual/pre-1.6", &game).unwrap();
        assert_eq!(
            std::fs::read(game.join("resources/sound/step/grass1.ogg")).unwrap(),
            b"abc"
        );
        assert_eq!(
            std::fs::read(game.join("resources/mine.txt")).unwrap(),
            b"kept"
        );
        // A copy, not a link: the game writing there never reaches the store.
        std::fs::write(game.join("resources/music/calm1.ogg"), b"xxxx").unwrap();
        assert_eq!(std::fs::read(v.join("music/calm1.ogg")).unwrap(), b"defg");

        let evil =
            format!(r#"{{"virtual":true,"objects":{{"../../x":{{"hash":"{H1}","size":3}}}}}}"#);
        assert!(materialize_virtual(&layout, "legacy", evil.as_bytes()).is_err());
        assert!(!dir.path().join("x").exists());
    }
}
