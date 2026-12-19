//! Ornithe (gen2): the Fabric loader on Minecraft versions older than Fabric's own range (Classic, Infdev, Alpha,
//! Beta, 1.0–1.13.2). The game files still come from Mojang only: Ornithe's profile names a `<id>-vanilla` parent
//! that is not a Mojang id, so the launcher puts Mojang's own version JSON in its place, after checking that
//! Mojang's client jar is the jar Ornithe mapped ([`GAMES`], matched by sha1).
//!
//! The seven Mojang ids Ornithe has no jar of (`c0.0.13a`, `c0.0.11a`, the `rd-` builds)
//! start the same way on our own intermediary ([`OwnGame`], `data/own-intermediary.tsv`, written by
//! `scripts/own-intermediary.py`): Mojang shipped those jars unobfuscated, so the mapping is the identity and the
//! launcher writes it as a jar into the libraries (pinned by the table's sha256). The loader profile is Ornithe's for
//! the oldest game it has ([`OwnGame::base`]), with its intermediary library and game version swapped for ours.

use crate::{
    error::{Error, Result},
    fabric::{LoaderRef, newest_first},
    layout::safe_segment,
    mojang::version::VersionJson,
    net::{Endpoints, JSON_MAX, get_bytes},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Mojang id → Ornithe id → Mojang's client sha1, one line each (`scripts/ornithe-games.py`).
const GAMES: &str = include_str!("../data/ornithe-games.tsv");

/// Ornithe's name for a Mojang version, and the client jar both mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrnitheGame {
    pub id: &'static str,
    pub client_sha1: &'static str,
}

/// The Ornithe game for a Mojang version id, `None` for a version Ornithe has no jar of, or one Fabric itself covers
/// (1.14 and later are not in the table).
pub fn game_for(minecraft: &str) -> Option<OrnitheGame> {
    GAMES.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
        let mut f = l.split('\t');
        (f.next()? == minecraft).then_some(())?;
        Some(OrnitheGame {
            id: f.next()?,
            client_sha1: f.next()?,
        })
    })
}

/// Mojang id → client sha1 → our identity intermediary (`data/own-intermediary/…`) → Ornithe base game.
const OWN: &str = include_str!("../data/own-intermediary.tsv");

/// The mapping files the table names (one per distinct jar; `rd-20090515` is `rd-161348`'s jar).
const OWN_MAPPINGS: &[(&str, &str)] = &[
    (
        "c0.0.13a.tiny",
        include_str!("../data/own-intermediary/c0.0.13a.tiny"),
    ),
    (
        "c0.0.11a.tiny",
        include_str!("../data/own-intermediary/c0.0.11a.tiny"),
    ),
    (
        "rd-161348.tiny",
        include_str!("../data/own-intermediary/rd-161348.tiny"),
    ),
    (
        "rd-160052.tiny",
        include_str!("../data/own-intermediary/rd-160052.tiny"),
    ),
    (
        "rd-132328.tiny",
        include_str!("../data/own-intermediary/rd-132328.tiny"),
    ),
    (
        "rd-132211.tiny",
        include_str!("../data/own-intermediary/rd-132211.tiny"),
    ),
];

/// The Maven path of our intermediary library (`gg.playergency:own-intermediary:<id>`): written by the launcher, never
/// downloaded ([`place_own`]).
pub const OWN_LIBRARY_PATH: &str = "gg/playergency/own-intermediary/";

/// A Mojang version Ornithe has no jar of, started on our own intermediary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnGame {
    pub id: &'static str,
    pub client_sha1: &'static str,
    /// The mapping file (`data/own-intermediary/<mapping>`) and its pinned sha256.
    pub mapping: &'static str,
    pub mapping_sha256: &'static str,
    /// The Ornithe game whose loader versions and loader profile this id uses.
    pub base: &'static str,
}

/// Our own intermediary for a Mojang id, `None` for every id Ornithe maps or Fabric covers.
pub fn own_game_for(minecraft: &str) -> Option<OwnGame> {
    OWN.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
        let mut f = l.split('\t');
        (f.next()? == minecraft).then_some(())?;
        Some(OwnGame {
            id: l.split('\t').next()?,
            client_sha1: f.next()?,
            mapping: f.next()?,
            mapping_sha256: f.next()?,
            base: f.next()?,
        })
    })
}

/// Whether the launcher starts `minecraft` on Ornithe's loader: a game Ornithe maps, or one of ours.
pub fn has_loader(minecraft: &str) -> bool {
    game_for(minecraft).is_some() || own_game_for(minecraft).is_some()
}

/// The Ornithe game id whose loader meta serves `minecraft` (its own, or the base of ours).
fn loader_game(minecraft: &str) -> Result<&'static str> {
    match own_game_for(minecraft) {
        Some(o) => Ok(o.base),
        None => game(minecraft).map(|g| g.id),
    }
}

/// The mapping text of an own game, checked against the table's sha256.
fn own_mapping(o: &OwnGame) -> Result<&'static str> {
    let text = OWN_MAPPINGS
        .iter()
        .find_map(|(f, t)| (*f == o.mapping).then_some(*t))
        .ok_or_else(|| Error::BadData(format!("no mapping file {}", o.mapping)))?;
    if sha256_hex(text.as_bytes()) != o.mapping_sha256 {
        return Err(Error::BadData(format!(
            "our intermediary {} is not the one the table pins",
            o.mapping
        )));
    }
    Ok(text)
}

fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// Our intermediary as the jar the loader reads (`mappings/mappings.tiny`; stored, fixed time, so the bytes and their
/// sha256 are the same on every machine).
pub fn own_jar(minecraft: &str) -> Result<Vec<u8>> {
    let o = own_game_for(minecraft)
        .ok_or_else(|| Error::Config(format!("Minecraft {minecraft} has no own intermediary")))?;
    let text = own_mapping(&o)?;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        let bad = |e: zip::result::ZipError| Error::BadData(format!("own intermediary jar: {e}"));
        z.start_file("mappings/mappings.tiny", opts).map_err(bad)?;
        std::io::Write::write_all(&mut z, text.as_bytes())
            .map_err(|e| Error::BadData(format!("own intermediary jar: {e}")))?;
        z.finish().map_err(bad)?;
    }
    Ok(buf.into_inner())
}

/// The library entry of our intermediary in a loader profile (its sha256 is the jar's, so no published hash is asked).
fn own_library(minecraft: &str) -> Result<crate::mojang::version::Library> {
    let jar = own_jar(minecraft)?;
    Ok(crate::mojang::version::Library {
        name: format!("gg.playergency:own-intermediary:{minecraft}"),
        downloads: None,
        url: Some(OWN_URL.into()),
        sha1: None,
        sha256: Some(sha256_hex(&jar)),
        sha512: None,
        size: Some(jar.len() as u64),
        rules: None,
        natives: None,
        extract: None,
    })
}

/// The base URL our intermediary's library entry names: nothing is fetched from it ([`take_own`] holds the file back
/// from the download and host checks, [`place_own`] writes it).
const OWN_URL: &str = "https://playergency.com/embedded/";

/// Takes our intermediary's file out of a resolved library list (it is written, not downloaded): put it back after
/// the downloads with [`place_own`].
pub fn take_own(
    libraries: &mut Vec<crate::mojang::resolve::LibraryFile>,
) -> Option<crate::mojang::resolve::LibraryFile> {
    let i = libraries
        .iter()
        .position(|l| l.rel_path.starts_with(OWN_LIBRARY_PATH))?;
    Some(libraries.remove(i))
}

/// Writes our intermediary jar of `minecraft` at its library path (when it is not there already with the same bytes).
pub fn place_own(
    libraries_dir: &std::path::Path,
    lf: &crate::mojang::resolve::LibraryFile,
    minecraft: &str,
) -> Result<()> {
    let jar = own_jar(minecraft)?;
    let want = crate::download::Hash::Sha256(sha256_hex(&jar));
    if lf.hash.as_ref() != Some(&want) {
        return Err(Error::BadData(format!(
            "{} does not name our intermediary of {minecraft}",
            lf.rel_path
        )));
    }
    let path = crate::layout::safe_join(libraries_dir, &lf.rel_path)?;
    if std::fs::read(&path).ok().as_deref() != Some(&jar[..]) {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|source| Error::Io {
                path: dir.to_path_buf(),
                source,
            })?;
        }
        crate::fsutil::write_atomic(&path, &jar, 0o644)?;
    }
    Ok(())
}

/// Classes the Fabric loader must not see in one of our games' client jar: rd-161348 (and rd-20090515, the same jar)
/// carries an empty `com.mojang.minecraft.MinecraftApplet` (no fields, javap), which the loader's entrypoint search
/// picks before the real main class `com.mojang.minecraft.RubyDung` and then cannot follow ("Could not find main
/// method in com.mojang.minecraft.MinecraftApplet!"). Nothing in the jar uses that class.
const LOADER_DROPS: &[(&str, &str)] = &[(
    "6323bd14ed7f83852e17ebc8ec418e55c97ddfe4",
    "com/mojang/minecraft/MinecraftApplet.class",
)];

/// The class path name of [`loader_client`]'s copy, `None` when `minecraft` uses Mojang's jar as it is (pure: the rig
/// builds its argv from it).
pub fn loader_client_rel(client_rel: &str, minecraft: &str) -> Option<String> {
    let o = own_game_for(minecraft)?;
    LOADER_DROPS
        .iter()
        .any(|(sha1, _)| *sha1 == o.client_sha1)
        .then(|| {
            client_rel
                .strip_suffix(".jar")
                .map(|stem| format!("{stem}-loader.jar"))
        })?
}

/// The client jar a loader start of `minecraft` puts on the class path, relative to the versions folder: Mojang's own,
/// or for a game with [`LOADER_DROPS`] a copy without those classes, written next to it on this machine (Mojang's jar
/// stays as downloaded, nothing of it is shipped).
pub fn loader_client(
    versions_dir: &std::path::Path,
    client_rel: &str,
    minecraft: &str,
) -> Result<String> {
    let Some(rel) = loader_client_rel(client_rel, minecraft) else {
        return Ok(client_rel.to_string());
    };
    let o = own_game_for(minecraft)
        .ok_or_else(|| Error::Config(format!("Minecraft {minecraft} has no own intermediary")))?;
    let drops: Vec<&str> = LOADER_DROPS
        .iter()
        .filter(|(sha1, _)| *sha1 == o.client_sha1)
        .map(|(_, c)| *c)
        .collect();
    let src = crate::layout::safe_join(versions_dir, client_rel)?;
    let dst = crate::layout::safe_join(versions_dir, &rel)?;
    let io = |path: &std::path::Path| {
        let path = path.to_path_buf();
        move |source| Error::Io { path, source }
    };
    let bytes = std::fs::read(&src).map_err(io(&src))?;
    let bad = |e: zip::result::ZipError| Error::BadData(format!("{client_rel}: {e}"));
    let mut zin = zip::ZipArchive::new(std::io::Cursor::new(&bytes[..])).map_err(bad)?;
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut out);
        for i in 0..zin.len() {
            let f = zin.by_index_raw(i).map_err(bad)?;
            let drop = drops.contains(&&*f.name().map_err(bad)?);
            if drop {
                continue;
            }
            z.raw_copy_file(f).map_err(bad)?;
        }
        z.finish().map_err(bad)?;
    }
    let out = out.into_inner();
    if std::fs::read(&dst).ok().as_deref() != Some(&out[..]) {
        crate::fsutil::write_atomic(&dst, &out, 0o644)?;
    }
    Ok(rel)
}

#[derive(Deserialize)]
struct LoaderEntry {
    loader: LoaderInfo,
}

#[derive(Deserialize)]
struct LoaderInfo {
    version: String,
    stable: bool,
}

fn segment(what: &str, s: &str) -> Result<()> {
    let ok = safe_segment(s).is_ok()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    ok.then_some(())
        .ok_or_else(|| Error::Config(format!("invalid {what}: {s:?}")))
}

fn game(minecraft: &str) -> Result<OrnitheGame> {
    game_for(minecraft).ok_or_else(|| {
        Error::Config(format!(
            "Minecraft {minecraft} has no Ornithe loader (only Mojang versions before 1.14 whose jar Ornithe maps)"
        ))
    })
}

/// Fabric loader versions Ornithe offers for a Mojang version, newest first.
pub async fn ornithe_loaders(
    client: &reqwest::Client,
    ep: &Endpoints,
    minecraft: &str,
) -> Result<Vec<LoaderRef>> {
    let g = loader_game(minecraft)?;
    segment("Ornithe game", g)?;
    let url = format!("{}/v3/versions/gen2/fabric-loader/{g}", ep.ornithe_meta);
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let entries: Vec<LoaderEntry> =
        serde_json::from_slice(&body).map_err(|source| Error::Parse {
            what: format!("Ornithe loaders for {minecraft}"),
            source,
        })?;
    let mut l: Vec<LoaderRef> = entries
        .into_iter()
        .map(|e| LoaderRef {
            version: e.loader.version,
            stable: e.loader.stable,
        })
        .collect();
    newest_first(&mut l);
    Ok(l)
}

/// Ornithe's launcher profile for `minecraft` + `loader`, made to build on Mojang's own version JSON: its parent
/// must be `<Ornithe id>-vanilla`, and is renamed to the Mojang id.
pub async fn fetch_ornithe_profile(
    client: &reqwest::Client,
    ep: &Endpoints,
    minecraft: &str,
    loader: &str,
) -> Result<VersionJson> {
    let g = loader_game(minecraft)?;
    segment("Ornithe game", g)?;
    segment("loader version", loader)?;
    let url = format!(
        "{}/v3/versions/gen2/fabric-loader/{g}/{loader}/profile/json",
        ep.ornithe_meta
    );
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let p: VersionJson = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: format!("Ornithe profile {g}/{loader}"),
        source,
    })?;
    adopt_profile(p, minecraft)
}

/// Ornithe's server profile for `minecraft` + `loader` (`…/server/json`: `KnotServer` and the loader's libraries; the
/// game itself is Mojang's server jar), its parent checked as for the client profile.
pub async fn fetch_ornithe_server_profile(
    client: &reqwest::Client,
    ep: &Endpoints,
    minecraft: &str,
    loader: &str,
) -> Result<VersionJson> {
    let g = game(minecraft)?;
    segment("Ornithe game", g.id)?;
    segment("loader version", loader)?;
    let url = format!(
        "{}/v3/versions/gen2/fabric-loader/{}/{loader}/server/json",
        ep.ornithe_meta, g.id
    );
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let p: VersionJson = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: format!("Ornithe server profile {}/{loader}", g.id),
        source,
    })?;
    adopt_profile(p, minecraft)
}

/// Checks the profile's parent is Ornithe's vanilla of this game and points it at the Mojang id. For one of our own
/// games ([`OwnGame`]) the profile is the base game's: its Ornithe intermediary library becomes ours and its
/// `fabric.gameVersion` the Mojang id (the loader reads `rd-132211` as `0.0.0-rd.132211`).
pub fn adopt_profile(mut p: VersionJson, minecraft: &str) -> Result<VersionJson> {
    let g = loader_game(minecraft)?;
    let want = format!("{g}-vanilla");
    if p.inherits_from.as_deref() != Some(want.as_str()) {
        return Err(Error::BadData(format!(
            "Ornithe profile {} builds on {:?}, not {want}",
            p.id, p.inherits_from
        )));
    }
    p.inherits_from = Some(minecraft.to_string());
    if own_game_for(minecraft).is_some() {
        let calamus = format!("net.ornithemc:calamus-intermediary-gen2:{g}");
        let n = p.libraries.len();
        p.libraries.retain(|l| l.name != calamus);
        if p.libraries.len() + 1 != n {
            return Err(Error::BadData(format!(
                "Ornithe profile {} does not name {calamus} once",
                p.id
            )));
        }
        p.libraries.push(own_library(minecraft)?);
        let old = format!("-Dfabric.gameVersion={g}");
        let mut swapped = false;
        if let Some(args) = p.arguments.as_mut() {
            for a in args.jvm.iter_mut() {
                if matches!(a, crate::mojang::args::ArgEntry::Plain(x) if *x == old) {
                    *a = crate::mojang::args::ArgEntry::Plain(format!(
                        "-Dfabric.gameVersion={minecraft}"
                    ));
                    swapped = true;
                }
            }
        }
        if !swapped {
            return Err(Error::BadData(format!(
                "Ornithe profile {} does not set {old}",
                p.id
            )));
        }
        p.id = format!("{}-own-{minecraft}", p.id);
    }
    Ok(p)
}

/// Mojang's version JSON made ready for the loader: its client jar must be the one Ornithe mapped, and the old
/// `asm-all` (launchwrapper's, ASM 4) leaves the classpath, since the loader brings its own ASM 9 and two ASMs in
/// one class path break Mixin. Ornithe's own vanilla parent does the same (it lists no `asm-all`).
pub fn adapt_base(base: &mut VersionJson) -> Result<()> {
    let (gid, want) = match own_game_for(&base.id) {
        Some(o) => (o.id, o.client_sha1),
        None => {
            let g = game(&base.id)?;
            (g.id, g.client_sha1)
        }
    };
    let sha = base
        .downloads
        .as_ref()
        .map(|d| d.client.sha1.to_ascii_lowercase())
        .unwrap_or_default();
    if sha != want {
        return Err(Error::BadData(format!(
            "Mojang's {} client jar ({sha}) is not the jar {gid}'s intermediary maps ({want})",
            base.id
        )));
    }
    base.libraries
        .retain(|l| !l.name.starts_with("org.ow2.asm:asm-all:"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mojang::resolve::resolve;
    use crate::mojang::rules::Env;
    use std::collections::HashMap;

    const BASE: &[u8] = include_bytes!("../tests/fixtures/a1.0.4.json");
    const PROFILE: &[u8] = include_bytes!("../tests/fixtures/ornithe-a1.0.4-launcher-0.20.1.json");

    #[test]
    fn the_table_maps_mojang_ids_by_their_jar() {
        let g = game_for("a1.0.4").unwrap();
        assert_eq!(g.id, "a1.0.4-launcher");
        assert_eq!(g.client_sha1, "e5838277b3bb193e58408713f1fc6e005c5f3c0c");
        assert_eq!(game_for("b1.7.3").unwrap().id, "b1.7.3");
        assert_eq!(game_for("1.12.2").unwrap().id, "1.12.2");
        // Fabric's own range and versions Ornithe has no jar of are not in it.
        assert!(game_for("1.14.4").is_none());
        assert!(game_for("26.3").is_none());
        assert!(
            game_for("rd-132211").is_none(),
            "ours, not Ornithe's: own_game_for"
        );
        assert!(game_for("a1.0.4-launcher").is_none());
    }

    #[test]
    fn alpha_with_ornithe_resolves_on_mojangs_json() {
        let mut base: VersionJson = serde_json::from_slice(BASE).unwrap();
        adapt_base(&mut base).unwrap();
        let p = adopt_profile(serde_json::from_slice(PROFILE).unwrap(), "a1.0.4").unwrap();
        assert_eq!(p.inherits_from.as_deref(), Some("a1.0.4"));
        let r = resolve(&base, Some(&p), &Env::linux(HashMap::new())).unwrap();
        assert_eq!(
            r.main_class,
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );
        assert!(r.legacy);
        assert_eq!(r.client.rel_path, "a1.0.4/a1.0.4.jar");
        let has = |s: &str| r.libraries.iter().any(|l| l.rel_path.contains(s));
        assert!(!has("asm-all"));
        assert!(has("asm-9.10.1.jar") && has("calamus-intermediary-gen2"));
        assert!(has("lwjgl") && has("launchwrapper"));
        assert!(
            r.jvm_args
                .iter()
                .any(|a| a == "-Dfabric.gameVersion=a1.0.4-launcher")
        );
        assert!(
            r.game_args
                .iter()
                .any(|a| a.contains("AlphaVanillaTweaker"))
        );
        assert_eq!(r.java.major_version, 8);
    }

    const RD_BASE: &[u8] = include_bytes!("../tests/fixtures/rd-132211.json");
    const C013_PROFILE: &[u8] =
        include_bytes!("../tests/fixtures/ornithe-c0.0.13a_03-launcher-0.20.1.json");

    #[test]
    fn the_seven_ids_ornithe_lacks_have_our_pinned_intermediary() {
        for id in [
            "c0.0.13a",
            "c0.0.11a",
            "rd-161348",
            "rd-160052",
            "rd-20090515",
            "rd-132328",
            "rd-132211",
        ] {
            let o = own_game_for(id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(o.id, id);
            assert!(game_for(id).is_none() && has_loader(id));
            assert_eq!(o.base, "c0.0.13a_03-launcher");
            // The text is the one the table pins, and the jar is the same bytes every time.
            let text = own_mapping(&o).unwrap();
            assert!(text.starts_with("tiny\t2\t0\tofficial\tintermediary\n"));
            assert_eq!(own_jar(id).unwrap(), own_jar(id).unwrap());
        }
        // One jar, two ids: one mapping.
        assert_eq!(
            own_game_for("rd-20090515").unwrap().mapping,
            own_game_for("rd-161348").unwrap().mapping
        );
        assert!(own_game_for("c0.0.13a_03").is_none() && own_game_for("a1.0.4").is_none());
        assert!(!has_loader("1.14.4") && !has_loader("26.3"));
    }

    #[test]
    fn rd_161348_on_the_loader_gets_its_jar_without_the_empty_applet() {
        let dir = tempfile::tempdir().unwrap();
        let rel = "rd-161348/rd-161348.jar";
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            for name in [
                "com/mojang/minecraft/MinecraftApplet.class",
                "com/mojang/minecraft/RubyDung.class",
            ] {
                z.start_file(name, o).unwrap();
                std::io::Write::write_all(&mut z, b"x").unwrap();
            }
            z.finish().unwrap();
        }
        std::fs::write(&path, buf.into_inner()).unwrap();
        let got = loader_client(dir.path(), rel, "rd-161348").unwrap();
        assert_eq!(got, "rd-161348/rd-161348-loader.jar");
        let f = std::fs::File::open(dir.path().join(&got)).unwrap();
        let z = zip::ZipArchive::new(f).unwrap();
        let names: Vec<String> = z.file_names().map(|n| n.unwrap().to_string()).collect();
        assert_eq!(names, ["com/mojang/minecraft/RubyDung.class"]);
        // Mojang's jar stays as it was; the other ids keep theirs.
        assert_eq!(
            zip::ZipArchive::new(std::fs::File::open(&path).unwrap())
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            loader_client(dir.path(), "x/x.jar", "rd-132211").unwrap(),
            "x/x.jar"
        );
        assert_eq!(
            loader_client(dir.path(), "x/x.jar", "1.21").unwrap(),
            "x/x.jar"
        );
    }

    #[test]
    fn rd_132211_resolves_on_mojangs_json_with_our_intermediary() {
        let mut base: VersionJson = serde_json::from_slice(RD_BASE).unwrap();
        adapt_base(&mut base).unwrap();
        let p = adopt_profile(serde_json::from_slice(C013_PROFILE).unwrap(), "rd-132211").unwrap();
        assert_eq!(p.inherits_from.as_deref(), Some("rd-132211"));
        let r = resolve(&base, Some(&p), &Env::linux(HashMap::new())).unwrap();
        assert_eq!(
            r.main_class,
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );
        assert_eq!(r.client.rel_path, "rd-132211/rd-132211.jar");
        let has = |s: &str| r.libraries.iter().any(|l| l.rel_path.contains(s));
        assert!(!has("asm-all") && !has("calamus-intermediary"));
        assert!(has("fabric-loader-0.20.1") && has("asm-9.10.1.jar"));
        assert!(
            r.jvm_args
                .iter()
                .any(|a| a == "-Dfabric.gameVersion=rd-132211")
        );
        assert!(!r.jvm_args.iter().any(|a| a.contains("c0.0.13a_03")));
        // Our intermediary: held back from the downloads, written with the sha256 its entry names.
        let mut libs = r.libraries.clone();
        let own = take_own(&mut libs).unwrap();
        assert!(own.rel_path.starts_with(OWN_LIBRARY_PATH));
        assert!(take_own(&mut libs).is_none());
        let dir = tempfile::tempdir().unwrap();
        place_own(dir.path(), &own, "rd-132211").unwrap();
        let back = std::fs::read(dir.path().join(&own.rel_path)).unwrap();
        assert_eq!(back, own_jar("rd-132211").unwrap());
        // A file for another id is refused.
        assert!(place_own(dir.path(), &own, "rd-132328").is_err());
        // Mojang's rd-132211 jar is the one the table maps.
        let mut wrong: VersionJson = serde_json::from_slice(RD_BASE).unwrap();
        wrong.downloads.as_mut().unwrap().client.sha1 = "00".into();
        assert!(adapt_base(&mut wrong).is_err());
    }

    #[test]
    fn a_profile_for_another_parent_or_jar_is_refused() {
        let p: VersionJson = serde_json::from_slice(PROFILE).unwrap();
        assert!(adopt_profile(p.clone(), "a1.0.5_01").is_err());
        let mut base: VersionJson = serde_json::from_slice(BASE).unwrap();
        base.downloads.as_mut().unwrap().client.sha1 = "00".into();
        assert!(adapt_base(&mut base).is_err());
    }
}
