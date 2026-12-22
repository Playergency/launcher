//! Modrinth modpacks (`.mrpack`, format 1; support.modrinth.com "Modrinth Modpack Format"): read and check a pack,
//! install it into a game folder, update it to another version, and write a game folder out as a pack.
//!
//! - A pack is a zip with `modrinth.index.json` at its root (the files to download, each with sha1 and sha512, its
//!   `env` and its download URLs; the `dependencies`: `minecraft` and one loader) and the folders `overrides/` and
//!   `client-overrides/` (copied over the game folder in that order; `server-overrides/` is a server's).
//! - **Hostile archives** (SECURITY-CHECKLIST.md "Archives"): every `path` of the index and every override entry
//!   must be a plain relative path (no `..`, no leading `/` or `\`, no drive letter, no backslash, no empty or `.`
//!   part, at most [`PATH_MAX`] bytes); a symlink entry is refused; entries are capped at [`ENTRIES_MAX`] and the
//!   unpacked overrides at [`UNPACKED_MAX`]; nothing is written through a link that is already in the game folder.
//! - Files come only from Modrinth's file host: a file whose downloads name no
//!   such URL refuses the whole pack, by name. Each is checked against its sha512.
//! - `env.client = "unsupported"` files are left out; `optional` ones are installed (Modrinth's app asks; we take
//!   the pack as its author tested it).
//! - What a pack put into a game is kept in `<instance>/pgl-modpack.json` ([`Installed`]): the project and version,
//!   and every file with its sha512. An update removes the old version's files that the player did not change
//!   (same sha512) and the new one does not list; it never writes `options.txt`, `servers.dat` or `saves/`, and a
//!   shader loader's settings (`packopts::SHADER_CONFIGS`) only where the game has none yet. A first
//!   install merges a pack's `options.txt` into the game's (the pack's keys win, the player's others stay).

use super::{Modrinth, Target};
use crate::download::{Download, Hash};
use crate::error::{Error, Result};
use crate::fsutil::write_atomic;
use crate::os::beneath;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha512};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

/// The index at a pack's root.
pub const INDEX: &str = "modrinth.index.json";
/// What a pack put into an instance, beside `instance.toml`.
pub const INSTALLED_FILE: &str = "pgl-modpack.json";
/// The longest path accepted in a pack.
pub const PATH_MAX: usize = 512;
/// The most zip entries (and index files) a pack may have.
pub const ENTRIES_MAX: usize = 20_000;
/// The most the overrides may unpack to.
pub const UNPACKED_MAX: u64 = 4 << 30;
/// The largest index read.
pub const INDEX_MAX: u64 = 16 << 20;
/// The largest `options.txt` merged.
const OPTIONS_MAX: u64 = 1 << 20;

/// Files an update never writes: the player's options, server list and worlds.
const KEPT_ON_UPDATE: [&str; 3] = ["options.txt", "servers.dat", "saves"];

/// Whether `rel` is one of [`KEPT_ON_UPDATE`] or lies in one. In any case, on every system: to Windows `Options.txt`
/// is the player's `options.txt`, and no pack means another file by it.
fn kept_on_update(rel: &Path) -> bool {
    (rel.components().next()).is_some_and(|c| {
        KEPT_ON_UPDATE
            .iter()
            .any(|k| c.as_os_str().eq_ignore_ascii_case(k))
    })
}

/// Whether `rel` is a shader loader's settings file, in any case ([`kept_on_update`]).
fn shader_config(rel: &Path) -> bool {
    let rel = key(rel);
    crate::packopts::SHADER_CONFIGS
        .iter()
        .any(|k| rel.eq_ignore_ascii_case(k))
}

/// `path` as this system tells file names apart: Windows does not by case, so one file may be written two ways there.
fn same_name(path: &str) -> String {
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub format_version: u32,
    pub game: String,
    pub version_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub files: Vec<IndexFile>,
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexFile {
    pub path: String,
    pub hashes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<Env>,
    #[serde(default)]
    pub downloads: Vec<String>,
    #[serde(default)]
    pub file_size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Env {
    pub client: Side,
    pub server: Side,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Required,
    Optional,
    Unsupported,
}

impl IndexFile {
    /// Whether a client install takes it.
    pub fn for_client(&self) -> bool {
        self.env.is_none_or(|e| e.client != Side::Unsupported)
    }

    pub fn sha512(&self) -> Option<&str> {
        self.hashes.get("sha512").map(String::as_str)
    }
}

/// The loader a pack wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackLoader {
    Vanilla,
    Fabric(String),
    /// NeoForge, this version (Modrinth's `neoforge` key; NeoForge packs install in 1.0). The game
    /// gets exactly the pack's NeoForge, installed and checked as any NeoForge game's.
    NeoForge(String),
    /// Forge, this build (Modrinth's `forge` key: `47.4.28`, a build number; Forge packs install in 1.0): the game
    /// gets that Forge, installed and checked as any Forge game's (`crate::forge`).
    Forge(String),
    /// Quilt, this loader version (Modrinth's `quilt-loader` key; also beside `fabric-loader`, which Quilt provides):
    /// the game gets exactly the pack's Quilt Loader, as a CurseForge or ATLauncher Quilt pack does.
    Quilt(String),
    /// A pack naming two loaders (Fabric or Quilt with NeoForge or Forge), or one we do not know: its key.
    Other(String),
}

impl Index {
    pub fn minecraft(&self) -> Option<&str> {
        self.dependencies.get("minecraft").map(String::as_str)
    }

    pub fn loader(&self) -> PackLoader {
        let other = (self.dependencies.keys()).find(|k| {
            !matches!(
                k.as_str(),
                "minecraft" | "fabric-loader" | "quilt-loader" | "neoforge" | "forge"
            )
        });
        let d = |k: &str| self.dependencies.get(k);
        if let Some(q) = d("quilt-loader") {
            return match (d("neoforge"), d("forge"), other) {
                (None, None, None) => PackLoader::Quilt(q.clone()),
                _ => PackLoader::Other("quilt-loader".into()),
            };
        }
        if let Some(f) = d("forge") {
            return match (d("fabric-loader"), d("neoforge"), other) {
                (None, None, None) => PackLoader::Forge(f.clone()),
                _ => PackLoader::Other("forge".into()),
            };
        }
        match (d("fabric-loader"), d("neoforge"), other) {
            (_, _, Some(o)) => PackLoader::Other(o.clone()),
            (Some(_), Some(_), None) => PackLoader::Other("neoforge".into()),
            (None, Some(v), None) => PackLoader::NeoForge(v.clone()),
            (Some(v), None, None) => PackLoader::Fabric(v.clone()),
            (None, None, None) => PackLoader::Vanilla,
        }
    }

    /// Checks what can be checked without the zip: format, game, a Minecraft version, every path, sha512 present.
    pub fn check(&self) -> Result<()> {
        if self.format_version != 1 {
            return Err(Error::Unsupported(format!(
                "modpack format {} (this launcher reads 1)",
                self.format_version
            )));
        }
        if self.game != "minecraft" {
            return Err(Error::Unsupported(format!("a modpack for {:?}", self.game)));
        }
        let plain = |m: &str| {
            !m.is_empty()
                && m.len() <= 64
                && m.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_ ".contains(&b))
        };
        if !self.minecraft().is_some_and(plain) {
            return Err(Error::BadData("modpack: no Minecraft version".into()));
        }
        if self.files.len() > ENTRIES_MAX {
            return Err(Error::BadData(format!(
                "modpack: {} files",
                self.files.len()
            )));
        }
        for f in &self.files {
            safe_path(&f.path)?;
            let ok = f.sha512().is_some_and(is_hex(128));
            if !ok {
                return Err(Error::BadData(format!("modpack: {} has no sha512", f.path)));
            }
        }
        Ok(())
    }
}

fn is_hex(len: usize) -> impl Fn(&str) -> bool {
    move |s: &str| s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `p` as a relative path inside the game folder, or why not (the format's rules and ours: see the module). The
/// Windows name rules hold on every system (a pack is one file for both, and the hostile-pack tests run on Linux): no
/// `:` (a drive or an NTFS stream, `mods/x.jar:hidden`), none of `<>"|?*` or a control character, no reserved device
/// name (`CON`, `nul.txt`, `Com1.tar.gz`), no part ending in a dot or a space (Windows drops them: `a.` is `a`).
pub fn safe_path(p: &str) -> Result<PathBuf> {
    let bad = |why: &str| Err(Error::unsafe_name(p, why));
    if p.is_empty() || p.len() > PATH_MAX {
        return bad("empty or too long");
    }
    if !plain_relative(p) {
        return bad("not a plain relative path");
    }
    for seg in p.split('/') {
        if let Some(why) = windows_bad(seg) {
            return bad(why);
        }
    }
    let mut out = PathBuf::new();
    for c in Path::new(p).components() {
        match c {
            Component::Normal(n) => out.push(n),
            _ => return bad("not a plain relative path"),
        }
    }
    if out.as_os_str().is_empty() {
        return bad("not a plain relative path");
    }
    Ok(out)
}

/// `/`-separated, relative, every part a name: no leading `/`, no backslash or NUL, no drive letter, no empty, `.`
/// or `..` part. The core of [`safe_path`] without its Windows name rules (a jar's entry names, never written to disk
/// one by one, use only this; a folder entry's trailing `/` is allowed when `dir_slash`).
pub(crate) fn plain_relative_entry(p: &str, dir_slash: bool) -> bool {
    let p = if dir_slash {
        p.strip_suffix('/').unwrap_or(p)
    } else {
        p
    };
    plain_relative(p)
}

fn plain_relative(p: &str) -> bool {
    let b = p.as_bytes();
    !(p.is_empty()
        || p.contains(['\\', '\0'])
        || (b.len() >= 2 && b[1] == b':')
        || p.split('/').any(|s| s.is_empty() || s == "." || s == ".."))
}

/// Why `seg` cannot be one name on Windows, or `None`.
fn windows_bad(seg: &str) -> Option<&'static str> {
    if seg.contains(':') {
        return Some("a colon (a drive or a hidden stream on Windows)");
    }
    if seg.contains(['<', '>', '"', '|', '?', '*']) || seg.chars().any(|c| c.is_control()) {
        return Some("a character Windows refuses in a name");
    }
    if seg.ends_with('.') || seg.ends_with(' ') {
        return Some("a name ending in a dot or a space");
    }
    // `nul.txt`, `CON .log`: Windows reads the part before the first dot, trailing spaces dropped.
    let stem = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((upper.starts_with("COM") || upper.starts_with("LPT"))
        && matches!(
            &upper[3..],
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        ));
    if reserved {
        return Some("a device name Windows reserves");
    }
    None
}

/// Whether `rel` (a path in the game folder) is one the launcher writes and reads back itself, so no pack may put it
/// there: its markers (`.pgl-lang`, `.pgl-frames-uncapped`, any `.pgl…` name), its temporary files (`….pgl-part`) and
/// our pad and join jars in `mods/` (`playergency-pad-…`: the pad sync and the mod lists take them for ours). Every
/// other path a pack may write, its `options.txt` and shader settings included (the author's settings, 1:1).
pub(crate) fn launcher_owned(rel: &Path) -> bool {
    let parts: Vec<String> = (rel.components())
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    let ours = |n: &String| n.starts_with(".pgl") || n.ends_with(".pgl-part");
    parts.iter().any(ours)
        || (parts.len() == 2 && parts[0] == "mods" && parts[1].starts_with(crate::pad::PREFIX))
}

/// `rel`'s folder in `game`, opened without following a link (`os::beneath`; made when missing when `create`), and
/// its file name: every write and removal of the pack engine goes by name through it.
fn folder<'a>(
    game: &Path,
    rel: &'a Path,
    create: bool,
) -> Result<(beneath::Dir, &'a std::ffi::OsStr)> {
    beneath::open_parent(game, rel, create).map_err(|e| match e.kind() {
        std::io::ErrorKind::InvalidInput => Error::BadData(format!(
            "modpack: {}: {e} in the game folder",
            rel.display()
        )),
        _ => Error::Io {
            path: game.join(rel),
            source: e,
        },
    })
}

/// `game/rel`, refused when any folder on the way (or the file itself) is a link: nothing is read through a link a
/// game folder holds. (Writes go through [`folder`].)
fn dest(game: &Path, rel: &Path) -> Result<PathBuf> {
    let mut at = game.to_path_buf();
    for c in rel.components() {
        at.push(c);
        if fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(Error::BadData(format!(
                "modpack: {} is a link in the game folder",
                rel.display()
            )));
        }
    }
    Ok(at)
}

/// One override entry: its path in the game folder, its index in the zip, its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Override {
    rel: PathBuf,
    entry: usize,
    size: u64,
}

/// A pack read and checked.
#[derive(Debug, Clone)]
pub struct Pack {
    pub index: Index,
    path: PathBuf,
    /// `overrides/` then `client-overrides/` merged (the client's wins), in zip order.
    overrides: Vec<Override>,
}

/// Reads and checks the pack at `path`.
pub fn open(path: &Path) -> Result<Pack> {
    let io = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let file = fs::File::open(path).map_err(io)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| zip_err(path, e))?;
    if zip.len() > ENTRIES_MAX {
        return Err(Error::BadData(format!("modpack: {} entries", zip.len())));
    }
    let index: Index = {
        let mut f = zip.by_name(INDEX).map_err(|_| {
            Error::BadData(format!("{}: no {INDEX}: not a modpack", path.display()))
        })?;
        if f.size() > INDEX_MAX {
            return Err(Error::BadData("modpack: index too large".into()));
        }
        let mut bytes = Vec::new();
        (&mut f)
            .take(INDEX_MAX)
            .read_to_end(&mut bytes)
            .map_err(io)?;
        serde_json::from_slice(&bytes).map_err(|source| Error::Parse {
            what: INDEX.into(),
            source,
        })?
    };
    index.check()?;
    drop(zip);
    let overrides = read_overrides(path, &["overrides/", "client-overrides/"])?;
    Ok(Pack {
        index,
        path: path.to_path_buf(),
        overrides,
    })
}

/// The entries of the zip at `path` under each of `prefixes` (a later prefix's file wins over an earlier one's at the
/// same path; `""` takes the whole zip), as paths in the game folder, in path order: each checked by [`safe_path`], no
/// link, at most [`ENTRIES_MAX`] entries and [`UNPACKED_MAX`] unpacked.
pub(crate) fn read_overrides(path: &Path, prefixes: &[&str]) -> Result<Vec<Override>> {
    let file = fs::File::open(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| zip_err(path, e))?;
    if zip.len() > ENTRIES_MAX {
        return Err(Error::BadData(format!("modpack: {} entries", zip.len())));
    }
    let mut layers: Vec<BTreeMap<PathBuf, Override>> = vec![BTreeMap::new(); prefixes.len()];
    let mut total: u64 = 0;
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(|e| zip_err(path, e))?;
        let name = f.name().map_err(|e| zip_err(path, e))?.to_string();
        // The longest prefix that fits (`client-overrides/` before `overrides/`, any before `""`).
        let Some((at, rest)) = (prefixes.iter().enumerate())
            .filter_map(|(k, p)| name.strip_prefix(p).map(|r| (k, r)))
            .max_by_key(|(k, _)| prefixes[*k].len())
        else {
            continue;
        };
        if f.is_symlink() {
            return Err(Error::unsafe_name(&name, "a link"));
        }
        if f.is_dir() || rest.is_empty() {
            continue;
        }
        let rel = safe_path(rest)?;
        total = total.saturating_add(f.size());
        if total > UNPACKED_MAX {
            return Err(Error::BadData("modpack: overrides unpack too large".into()));
        }
        layers[at].insert(
            rel.clone(),
            Override {
                rel,
                entry: i,
                size: f.size(),
            },
        );
    }
    let mut merged: BTreeMap<PathBuf, Override> = BTreeMap::new();
    for layer in layers {
        merged.extend(layer);
    }
    Ok(merged.into_values().collect())
}

fn zip_err(path: &Path, e: zip::result::ZipError) -> Error {
    Error::BadData(format!("{}: {e}", path.display()))
}

/// Passes zip entry `f` whole to `sink`: at most the `size` its header names (a lying one cannot fill the disk), and an
/// error (`InvalidData`) when it is shorter, longer or not what its CRC-32 says. The zip reader compares the CRC only
/// once it has been read to its end, so stopping at `size` bytes would never have checked it.
pub(crate) fn read_whole(
    f: &mut impl Read,
    size: u64,
    mut sink: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let bad = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string());
    let mut buf = vec![0u8; 64 * 1024];
    let mut left = size;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        left = (left.checked_sub(n as u64)).ok_or_else(|| bad("longer than its size"))?;
        sink(&buf[..n])?;
    }
    match left {
        0 => Ok(()),
        _ => Err(bad("shorter than its size")),
    }
}

/// A failed [`read_whole`] of entry `name` of the zip at `zip`, written to `to`: a damaged entry is the pack's fault,
/// anything else the disk's.
pub(crate) fn entry_err(zip: &Path, name: &Path, to: &Path, e: std::io::Error) -> Error {
    match e.kind() {
        std::io::ErrorKind::InvalidData => Error::BadData(format!(
            "{}: {} is damaged ({e})",
            zip.display(),
            name.display()
        )),
        _ => Error::Io {
            path: to.to_path_buf(),
            source: e,
        },
    }
}

/// The sha512 of override `o` of the open zip at `path`.
fn override_sha(zip: &mut zip::ZipArchive<fs::File>, path: &Path, o: &Override) -> Result<String> {
    let mut f = zip.by_index(o.entry).map_err(|e| zip_err(path, e))?;
    let mut h = Sha512::new();
    read_whole(&mut f, o.size, |b| {
        h.update(b);
        Ok(())
    })
    .map_err(|e| entry_err(path, &o.rel, path, e))?;
    Ok(hex::encode(h.finalize()))
}

/// The sha512 of override `o` in the zip at `path`.
fn ships_override(path: &Path, o: &Override) -> Result<String> {
    let file = fs::File::open(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| zip_err(path, e))?;
    override_sha(&mut zip, path, o)
}

impl Pack {
    /// The index files a client install takes.
    pub fn client_files(&self) -> impl Iterator<Item = &IndexFile> {
        self.index.files.iter().filter(|f| f.for_client())
    }

    /// The paths in the game folder the pack's overrides write (`overrides/` and `client-overrides/` merged), `/`
    /// separated: what a preview of its lists shows besides the index's downloads.
    pub fn override_files(&self) -> impl Iterator<Item = String> + '_ {
        self.overrides.iter().map(|o| key(&o.rel))
    }

    /// Files in `mods/` (downloads and overrides) whose names look like another controller mod (Controlify,
    /// MidnightControls, Controllable): the screens warn that ours turns them off.
    pub fn controller_mods(&self) -> Vec<String> {
        let names = (self.client_files().map(|f| f.path.clone()))
            .chain(self.overrides.iter().map(|o| key(&o.rel)));
        let mut out: Vec<String> = names
            .filter_map(|p| p.strip_prefix("mods/").map(str::to_string))
            .filter(|n| {
                let l = n.to_ascii_lowercase();
                crate::pad::OTHER_CONTROLLER_MODS
                    .iter()
                    .any(|m| l.starts_with(m))
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The files whose downloads name no URL on a host Modrinth's pack format allows
    /// ([`crate::net::Endpoints::mrpack_file_hosts`]).
    pub fn foreign_files(&self, api: &Modrinth) -> Vec<String> {
        (self.client_files())
            .filter(|f| !f.downloads.iter().any(|u| api.pack_host_allows(u)))
            .map(|f| f.path.clone())
            .collect()
    }

    /// How many override files it carries.
    pub fn override_count(&self) -> usize {
        self.overrides.len()
    }
}

/// What a pack put into an instance (`pgl-modpack.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub format: u32,
    /// The pack's name (its index's).
    pub name: String,
    /// Where the pack came from (an older record without the field: Modrinth). The project and version ids below are
    /// that source's: never sent to another.
    #[serde(default, skip_serializing_if = "Source::is_modrinth")]
    pub source: Source,
    /// The source's project and version when it came from one (an imported file has neither).
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub version_id: Option<String>,
    /// The index's `versionId` (Modrinth's version number).
    pub version_number: String,
    /// Every file it wrote, by path under the game folder, with its sha512.
    pub files: BTreeMap<String, String>,
    /// The Modrinth project of each downloaded file (from its CDN address), so a mod switched off keeps off in its
    /// next version (another file name).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, String>,
}

/// The service a pack came from (`pgl-modpack.json`'s `source`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Modrinth,
    CurseForge,
    #[serde(rename = "atlauncher")]
    AtLauncher,
}

impl Source {
    pub fn is_modrinth(&self) -> bool {
        *self == Source::Modrinth
    }
}

/// The project id in a Modrinth CDN address (`…/data/<id>/versions/…`).
fn project_of(url: &str) -> Option<String> {
    let rest = url.split("/data/").nth(1)?;
    let id = rest.split('/').next()?;
    (!id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| id.to_string())
}

impl Installed {
    pub fn load(instance_dir: &Path) -> Option<Self> {
        let bytes = fs::read(instance_dir.join(INSTALLED_FILE)).ok()?;
        serde_json::from_slice::<Self>(&bytes)
            .ok()
            .filter(|i| i.format == 1)
    }

    pub fn save(&self, instance_dir: &Path) -> Result<()> {
        let mut text = serde_json::to_vec_pretty(self).map_err(|source| Error::Parse {
            what: INSTALLED_FILE.into(),
            source,
        })?;
        text.push(b'\n');
        write_atomic(&instance_dir.join(INSTALLED_FILE), &text, 0o644)
    }
}

/// Progress of an install: `done` of `total` steps (each download, then the overrides as one).
pub type OnStep<'a> = &'a dyn Fn(usize, usize);

/// Installs `pack` into `target`'s game folder; `previous` is what an older version of it put there (an update).
/// Returns the record of what it wrote (the caller saves it with the project and version it knows). Files are
/// downloaded first (verified), then the overrides written; on an error the caller removes a new game whole, or
/// puts an update's snapshot back.
pub async fn install(
    api: &Modrinth,
    pack: &Pack,
    target: &Target,
    previous: Option<&Installed>,
    progress: OnStep<'_>,
) -> Result<Installed> {
    let foreign = pack.foreign_files(api);
    if !foreign.is_empty() {
        return Err(Error::Unsupported(format!(
            "the modpack downloads files from hosts Modrinth does not allow: {}",
            foreign.join(", ")
        )));
    }
    let mut files = Vec::new();
    for f in pack.client_files() {
        // Modrinth's own file host first (a mod there is a Mody item), then the other allowed hosts.
        let url = (f.downloads.iter().find(|u| api.file_host_allows(u)))
            .or_else(|| f.downloads.iter().find(|u| api.pack_host_allows(u)))
            .cloned()
            .unwrap_or_default();
        let project = Some(&url)
            .filter(|u| api.file_host_allows(u))
            .and_then(|u| project_of(u));
        files.push(PackFile {
            path: f.path.clone(),
            from: From::Url(url),
            hash: Hash::Sha512(f.sha512().unwrap_or_default().to_ascii_lowercase()),
            size: (f.file_size > 0).then_some(f.file_size),
            project,
        });
    }
    let (files, projects) = install_files(
        &api.pack_dl,
        files,
        Some((&pack.path, &pack.overrides)),
        target,
        previous,
        progress,
    )
    .await?;
    Ok(Installed {
        format: 1,
        name: pack.index.name.clone(),
        source: Source::Modrinth,
        project_id: None,
        version_id: None,
        version_number: pack.index.version_id.clone(),
        files,
        projects,
    })
}

/// Where a pack's file comes from: a download, or a file the player fetched himself (a CurseForge mod whose author
/// allows no app downloads, an ATLauncher `browser` mod), copied in after its hash is checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum From {
    Url(String),
    Local(PathBuf),
}

/// One file a pack puts into the game folder, with the hash its source publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackFile {
    /// Its path under the game folder (`mods/x.jar`), checked by [`safe_path`].
    pub path: String,
    pub from: From,
    pub hash: Hash,
    pub size: Option<u64>,
    /// The project it belongs to on its source (a switched-off mod keeps off in its next version, another name).
    pub project: Option<String>,
}

/// The engine every pack source shares (Modrinth's `.mrpack`, CurseForge's zip, ATLauncher's lists): `files` into
/// `target`'s game folder (downloads by `dl`, eight at a time, each against its published hash; a player's own copy
/// against the same hash), then the overrides (`zip` and its entries), the update rules of the module (a changed file
/// kept, a switched-off one kept off, the old version's stale files removed, never `options.txt`, `servers.dat` or
/// `saves/` on an update). Returns every file written with its sha512, and the projects of the files.
pub(crate) async fn install_files(
    dl: &crate::download::Downloader,
    pack_files: Vec<PackFile>,
    overrides: Option<(&Path, &[Override])>,
    target: &Target,
    previous: Option<&Installed>,
    progress: OnStep<'_>,
) -> Result<(BTreeMap<String, String>, BTreeMap<String, String>)> {
    let game = &target.game_dir;
    fs::create_dir_all(game).map_err(|source| Error::Io {
        path: game.clone(),
        source,
    })?;
    let updating = previous.is_some();
    // An update keeps what the player made his: a file he changed since the old version wrote it (kept, its old
    // record kept), and one he switched off (the new version written switched off). A file that is already the new
    // version's is no change of his: an update that stopped half way wrote it.
    let ships = |path: &str, at: &Path, sha: &str| {
        pack_files
            .iter()
            .any(|f| same_name(&f.path) == same_name(path) && f.hash.matches_file(at))
            || overrides.is_some_and(|(zip, os)| {
                (os.iter()
                    .rfind(|o| same_name(&key(&o.rel)) == same_name(path)))
                .is_some_and(|o| ships_override(zip, o).is_ok_and(|h| h == sha))
            })
    };
    let mut changed: BTreeMap<String, String> = BTreeMap::new();
    let mut disabled: Vec<String> = Vec::new();
    if let Some(old) = previous {
        for (path, sha) in &old.files {
            let Ok(rel) = safe_path(path) else { continue };
            let Ok(at) = dest(game, &rel) else { continue };
            match super::content::sha512_file(&at) {
                Ok(h) if !h.eq_ignore_ascii_case(sha) && !ships(path, &at, &h) => {
                    changed.insert(path.clone(), sha.clone());
                }
                Ok(_) => {}
                Err(_) if fs::symlink_metadata(game.join(format!("{path}.disabled"))).is_ok() => {
                    disabled.push(path.clone())
                }
                Err(_) => {}
            }
        }
    }
    let changed_names: HashSet<String> = changed.keys().map(|k| same_name(k)).collect();
    let kept = |rel: &Path| {
        updating && (kept_on_update(rel) || changed_names.contains(&same_name(&key(rel))))
    };

    let mut files: BTreeMap<String, String> = changed.clone();
    let mut hashes: BTreeMap<String, Hash> = BTreeMap::new();
    let mut projects: BTreeMap<String, String> = BTreeMap::new();
    let mut downloads = Vec::new();
    let mut copies = Vec::new();
    let owned = |rel: &Path| Error::unsafe_name(&rel.to_string_lossy(), "the launcher's own file");
    if let Some(o) = overrides.and_then(|(_, os)| os.iter().find(|o| launcher_owned(&o.rel))) {
        return Err(owned(&o.rel));
    }
    for f in pack_files {
        let rel = safe_path(&f.path)?;
        if launcher_owned(&rel) {
            return Err(owned(&rel));
        }
        if kept(&rel) {
            continue;
        }
        // A path listed twice: once is enough; with two hashes the pack is wrong.
        match hashes.get(&f.path) {
            Some(h) if *h == f.hash => continue,
            Some(_) => {
                return Err(Error::BadData(format!(
                    "modpack: {} listed twice with different hashes",
                    f.path
                )));
            }
            None => {}
        }
        if let Some(p) = &f.project {
            projects.insert(f.path.clone(), p.clone());
        }
        let to = dest(game, &rel)?;
        hashes.insert(f.path.clone(), f.hash.clone());
        match f.from {
            From::Url(url) => {
                // Its folder made without following a link; the download itself goes by path (a part file created
                // new, renamed over the name: never written through a link at the name).
                folder(game, &rel, true)?;
                downloads.push((
                    f.path,
                    Download {
                        url,
                        dest: to,
                        hash: f.hash,
                        size: f.size,
                        executable: false,
                    },
                ))
            }
            From::Local(from) => copies.push((from, rel, f.hash, f.path)),
        }
    }
    let total = downloads.len() + copies.len() + 1;
    progress(0, total);
    let mut done = 0;
    // The player's own copies: checked again against the published hash right before they are copied in.
    for (from, rel, hash, path) in &copies {
        if !hash.matches_file(from) {
            return Err(Error::BadData(format!(
                "{}: not the file the pack names (its hash differs)",
                from.display()
            )));
        }
        let bytes = fs::read(from).map_err(|source| Error::Io {
            path: from.clone(),
            source,
        })?;
        let (dir, name) = folder(game, rel, true)?;
        dir.write_atomic(name, &bytes).map_err(|source| Error::Io {
            path: game.join(rel),
            source,
        })?;
        files.insert(path.clone(), hex::encode(Sha512::digest(&bytes)));
        done += 1;
        progress(done, total);
    }
    // Eight at a time; each file checked against its hash (one already in place and valid is kept).
    {
        use futures::StreamExt;
        let mut stream = futures::stream::iter(downloads.iter())
            .map(|(_, d)| dl.fetch(d))
            .buffer_unordered(8);
        while let Some(r) = stream.next().await {
            r?;
            done += 1;
            progress(done, total);
        }
    }
    // The record keeps each file's sha512: published by Modrinth, computed here for a source that publishes sha1 or md5.
    for (path, d) in &downloads {
        let sha = match &d.hash {
            Hash::Sha512(h) => h.to_ascii_lowercase(),
            _ => super::content::sha512_file(&d.dest)?,
        };
        files.insert(path.clone(), sha);
    }

    // The overrides, off the async threads (a zip read is blocking).
    if let Some((path, overrides)) = overrides {
        let path = path.to_path_buf();
        let overrides = overrides.to_vec();
        let game2 = game.clone();
        let skip: Vec<PathBuf> = (overrides.iter())
            .filter(|o| kept(&o.rel))
            .map(|o| o.rel.clone())
            .collect();
        let written = tokio::task::spawn_blocking(move || {
            write_overrides(&path, &overrides, &game2, updating, &skip)
        })
        .await
        .map_err(|e| Error::BadData(format!("modpack overrides: {e}")))??;
        files.extend(written);
    }
    // What the player had switched off stays off in its new version (the old switched-off copy goes below).
    for path in &disabled {
        let old_project = previous.and_then(|o| o.projects.get(path));
        let listed = files.keys().find(|k| same_name(k) == same_name(path));
        let new_path = if let Some(listed) = listed {
            Some(listed.clone())
        } else {
            old_project.and_then(|p| {
                projects
                    .iter()
                    .find(|(_, q)| *q == p)
                    .map(|(k, _)| k.clone())
            })
        };
        if let Some(new_path) = new_path
            && let Ok(rel) = safe_path(&new_path)
            && let Ok((dir, name)) = folder(game, &rel, false)
        {
            let mut off = name.to_os_string();
            off.push(".disabled");
            let _ = dir.rename(name, &off);
        }
    }

    if let Some(old) = previous {
        remove_stale(game, old, &files);
    }
    progress(total, total);
    Ok((files, projects))
}

/// Writes the overrides into `game`; returns each file written with its sha512.
fn write_overrides(
    zip_path: &Path,
    overrides: &[Override],
    game: &Path,
    updating: bool,
    skip: &[PathBuf],
) -> Result<BTreeMap<String, String>> {
    let file = fs::File::open(zip_path).map_err(|source| Error::Io {
        path: zip_path.to_path_buf(),
        source,
    })?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| zip_err(zip_path, e))?;
    let mut out = BTreeMap::new();
    for o in overrides {
        if (updating && kept_on_update(&o.rel)) || skip.contains(&o.rel) {
            continue;
        }
        let (dir, name) = folder(game, &o.rel, true)?;
        let to = dir.path().join(name);
        if fs::symlink_metadata(&to).is_ok_and(|m| m.file_type().is_symlink()) {
            // Never followed either way (the write renames over the name); refused as any link on the way is.
            return Err(Error::BadData(format!(
                "modpack: {} is a link in the game folder",
                o.rel.display()
            )));
        }
        let io = |source| Error::Io {
            path: to.clone(),
            source,
        };
        // The shader loaders' settings hold the player's shader choice: an update writes one only where the game has
        // none yet (a pack version that newly ships it), never over the player's.
        if updating && shader_config(&o.rel) && dir.open_read(name).is_ok() {
            continue;
        }
        let mut f = zip.by_index(o.entry).map_err(|e| zip_err(zip_path, e))?;
        if o.rel.as_os_str().eq_ignore_ascii_case("options.txt")
            && let Ok(mut old_f) = dir.open_read(name)
        {
            // Merged in memory: an options file is small.
            if o.size > OPTIONS_MAX {
                return Err(Error::BadData(format!(
                    "modpack: options.txt of {} bytes",
                    o.size
                )));
            }
            let mut bytes = Vec::new();
            read_whole(&mut f, o.size, |b| {
                bytes.extend_from_slice(b);
                Ok(())
            })
            .map_err(|e| entry_err(zip_path, &o.rel, &to, e))?;
            let mut old = Vec::new();
            old_f.read_to_end(&mut old).map_err(io)?;
            let merged = merge_options(&old, &bytes);
            dir.write_atomic(name, &merged).map_err(io)?;
            out.insert(key(&o.rel), hex::encode(Sha512::digest(&merged)));
            continue;
        }
        // Streamed to a temporary file beside it (hashed on the way), then renamed, all inside the folder opened
        // without following a link: never more than the entry says, never whole in memory, and nothing at the name
        // when the entry is damaged.
        let sha = dir
            .write_with(name, |out_f| {
                let mut h = Sha512::new();
                read_whole(&mut f, o.size, |b| {
                    h.update(b);
                    out_f.write_all(b)
                })?;
                Ok(hex::encode(h.finalize()))
            })
            .map_err(|e| entry_err(zip_path, &o.rel, &to, e))?;
        out.insert(key(&o.rel), sha);
    }
    Ok(out)
}

/// `options.txt` with the pack's keys over the player's: the player's other keys (controls, sound) stay, in
/// their order, and the pack's new keys follow. Bytes, never decoded: a line in a legacy code page (an old game on
/// Windows) is kept exactly as it was, never turned into U+FFFD.
pub fn merge_options(player: &[u8], pack: &[u8]) -> Vec<u8> {
    let lines = |t: &'_ [u8]| -> Vec<Vec<u8>> {
        let t = t.strip_suffix(b"\n").unwrap_or(t);
        if t.is_empty() {
            return Vec::new();
        }
        t.split(|b| *b == b'\n').map(<[u8]>::to_vec).collect()
    };
    let key = |l: &[u8]| l.iter().position(|b| *b == b':').map(|i| l[..i].to_vec());
    let packed: Vec<(Vec<u8>, Vec<u8>)> = (lines(pack).into_iter())
        .filter_map(|l| Some((key(&l)?, l)))
        .collect();
    let mut used = std::collections::HashSet::new();
    let mut out = Vec::new();
    for line in lines(player) {
        match key(&line).and_then(|k| packed.iter().find(|(pk, _)| *pk == k)) {
            Some((k, l)) => {
                used.insert(k.clone());
                out.extend_from_slice(l);
            }
            None => out.extend_from_slice(&line),
        }
        out.push(b'\n');
    }
    for (k, l) in &packed {
        if used.insert(k.clone()) {
            out.extend_from_slice(l);
            out.push(b'\n');
        }
    }
    out
}

/// The sha512 of what `r` reads, in hex.
fn sha512_of(mut r: impl Read) -> std::io::Result<String> {
    let mut h = Sha512::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(hex::encode(h.finalize()));
        }
        h.update(&buf[..n]);
    }
}

/// After an update: the old version's files the new one does not list, removed where the player left them as the
/// pack wrote them (same sha512; a disabled copy too). A changed or missing file is left alone.
fn remove_stale(game: &Path, old: &Installed, now: &BTreeMap<String, String>) {
    let now: HashSet<String> = now.keys().map(|k| same_name(k)).collect();
    for (path, sha) in &old.files {
        if now.contains(&same_name(path)) {
            continue;
        }
        let Ok(rel) = safe_path(path) else { continue };
        // A shader loader's settings the new version ships too are not listed (they were not written): never stale.
        if kept_on_update(&rel) || shader_config(&rel) {
            continue;
        }
        for name in [rel.clone(), PathBuf::from(format!("{path}.disabled"))] {
            let Ok((dir, file)) = folder(game, &name, false) else {
                continue;
            };
            let same = (dir.open_read(file).ok()).and_then(|f| sha512_of(f).ok());
            if same.is_some_and(|h| h.eq_ignore_ascii_case(sha)) {
                let _ = dir.remove_file(file);
            }
        }
    }
}

/// The files of `pack` that are in `game` as the pack has them (same sha512; downloads and overrides): what an
/// imported game installed from that pack (Prism's Modrinth pack) is recorded with, so its update knows what to
/// replace. A file not there or changed is left out (an update keeps it).
pub fn recorded(pack: &Pack, game: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for f in pack.client_files() {
        let Ok(rel) = safe_path(&f.path) else {
            continue;
        };
        let sha = f.sha512().unwrap_or_default().to_ascii_lowercase();
        if super::content::sha512_file(&game.join(&rel)).is_ok_and(|h| h == sha) {
            out.insert(f.path.clone(), sha);
        }
    }
    let file = fs::File::open(&pack.path).map_err(|source| Error::Io {
        path: pack.path.clone(),
        source,
    })?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| zip_err(&pack.path, e))?;
    for o in &pack.overrides {
        let Ok(on_disk) = super::content::sha512_file(&game.join(&o.rel)) else {
            continue;
        };
        // A damaged entry is nothing the game can have from the pack: left out.
        let sha = match override_sha(&mut zip, &pack.path, o) {
            Ok(sha) => sha,
            Err(Error::BadData(_)) => continue,
            Err(e) => return Err(e),
        };
        if sha == on_disk {
            out.insert(key(&o.rel), sha);
        }
    }
    Ok(out)
}

/// Downloads a modpack version's `.mrpack` (its primary file, verified by sha512) to `to`.
pub async fn fetch(api: &Modrinth, version: &super::Version, to: &Path) -> Result<()> {
    let file = pack_file(version)
        .ok_or_else(|| Error::BadData(format!("modpack version {} has no .mrpack", version.id)))?;
    api.dl
        .fetch(&Download {
            url: file.url.clone(),
            dest: to.to_path_buf(),
            hash: Hash::Sha512(file.hashes.sha512.clone()),
            size: Some(file.size),
            executable: false,
        })
        .await
}

/// A modpack version's `.mrpack` file: the primary one, else the first `.mrpack` ([`fetch`] downloads this one).
pub fn pack_file(version: &super::Version) -> Option<&super::VersionFile> {
    (version.files.iter())
        .find(|f| f.primary && f.filename.ends_with(".mrpack"))
        .or_else(|| (version.files.iter()).find(|f| f.filename.ends_with(".mrpack")))
}

/// After an install or an import: the mods, shader and resource packs in `target`'s folders that are Modrinth
/// files (found by sha512, one bulk call) become items of the record, so Mody names them and updates them.
/// Already recorded files are left as they are; unknown ones stay local. Returns how many were added.
pub async fn adopt(api: &Modrinth, target: &Target) -> Result<usize> {
    let scan = super::content::scan(target)?;
    let local: Vec<&super::Entry> = scan.entries.iter().filter(|e| e.is_local()).collect();
    if local.is_empty() {
        return Ok(0);
    }
    let hashes: Vec<String> = local.iter().map(|e| e.sha512.clone()).collect();
    let versions = api.versions_for_hashes(&hashes).await?;
    let mut ids: Vec<String> = versions.values().map(|v| v.project_id.clone()).collect();
    ids.sort();
    ids.dedup();
    let projects: HashMap<String, super::Project> = (api.projects(&ids).await?.into_iter())
        .map(|p| (p.id.clone(), p))
        .collect();
    let mut record = scan.record();
    let mut added = 0;
    for e in local {
        let Some(v) = versions.get(&e.sha512) else {
            continue;
        };
        let Some(file) = v
            .files
            .iter()
            .find(|f| f.hashes.sha512.eq_ignore_ascii_case(&e.sha512))
        else {
            continue;
        };
        if record
            .items
            .iter()
            .any(|i| i.kind == e.kind && i.project_id == v.project_id)
        {
            continue;
        }
        let p = projects.get(&v.project_id);
        record.items.push(super::Item {
            kind: e.kind,
            project_id: v.project_id.clone(),
            slug: p.map(|p| p.slug.clone()).unwrap_or_default(),
            title: p.map_or_else(|| e.file_name.clone(), |p| p.title.clone()),
            version_id: v.id.clone(),
            version_number: v.version_number.clone(),
            file_name: e.file_name.clone(),
            sha512: e.sha512.clone(),
            url: file.url.clone(),
            size: e.size,
            side: v.environment.clone(),
            published: v.date_published.clone(),
            enabled: e.enabled,
            dependency: false,
            requires: v.required_projects().map(str::to_string).collect(),
            icon_url: p.and_then(|p| p.icon_url.clone()),
            game_versions: v.game_versions.clone(),
            loaders: v.loaders.clone(),
            beta: v.version_type != super::VersionType::Release,
            previous: None,
        });
        added += 1;
    }
    if added > 0 {
        record.save(target)?;
    }
    Ok(added)
}

// ---- export ----

/// What an export puts in: the content folders and the game's settings; the worlds only when asked. Everything
/// else (logs, crash reports, screenshots, the launcher's own files, accounts and tokens, which never live in a
/// game folder anyway) stays out: a list of what goes in, never a list of what stays out.
pub const EXPORTED: [&str; 7] = [
    "mods",
    "config",
    "resourcepacks",
    "shaderpacks",
    "options.txt",
    "servers.dat",
    "saves",
];

/// The game's description for its index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportInfo {
    pub name: String,
    pub version: String,
    pub minecraft: String,
    pub fabric_loader: Option<String>,
    /// A NeoForge game's NeoForge version: the index's `neoforge` dependency (Modrinth's pack format), never with
    /// `fabric_loader` (a NeoForge game was exported as a pack without a loader).
    pub neoforge: Option<String>,
    /// A Forge game's Forge maven version (`1.20.1-47.4.28`): the index's `forge` dependency is its build number.
    pub forge: Option<String>,
    pub worlds: bool,
}

/// What an export did: files as downloads, files as overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exported {
    pub downloads: usize,
    pub overrides: usize,
}

/// One file the export takes, by its path under the game folder.
fn exported_files(game: &Path, worlds: bool) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for top in EXPORTED {
        if top == "saves" && !worlds {
            continue;
        }
        walk(game, Path::new(top), &mut out)?;
    }
    out.retain(|(rel, _)| {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        !(name.starts_with(crate::pad::PREFIX)
            || name.ends_with(".disabled")
            || name.ends_with(".part")
            || crate::crashfile::is_crash_file(name)
            || name.starts_with('.'))
    });
    // A name no pack may hold (a Linux folder can have `a:b` or `nul.txt`): left out, so the export installs anywhere.
    out.retain(|(rel, _)| safe_path(rel).is_ok_and(|r| !launcher_owned(&r)));
    Ok(out)
}

/// Regular files under `game/rel`, never through a link.
/// A file's key in the records (and the pack's own spelling): its relative path with `/` between the parts on every
/// system. Windows: `to_string_lossy` gave `config\c.txt` there, which never matched the pack's
/// `config/c.txt`, so an update overwrote a file the player had changed.
fn key(rel: &Path) -> String {
    let parts: Vec<String> = (rel.components())
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

fn walk(game: &Path, rel: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let at = game.join(rel);
    let Ok(meta) = fs::symlink_metadata(&at) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_file() {
        out.push((key(rel), at));
        return Ok(());
    }
    if !meta.is_dir() {
        return Ok(());
    }
    let mut names: Vec<_> = (fs::read_dir(&at).map_err(|source| Error::Io {
        path: at.clone(),
        source,
    })?)
    .filter_map(|e| e.ok().map(|e| e.file_name()))
    .collect();
    names.sort();
    for n in names {
        walk(game, &rel.join(n), out)?;
        if out.len() > ENTRIES_MAX {
            return Err(Error::BadData("too many files to export".into()));
        }
    }
    Ok(())
}

/// A file to export: its path in the game folder, on disk, its sha512, sha1 and size.
type Hashed = (String, PathBuf, String, String, u64);

/// Writes `target`'s game folder as a `.mrpack` at `to`: mods, shader and resource packs Modrinth knows (by sha512,
/// one bulk call) as downloads from its file host, everything else of [`EXPORTED`] as overrides. Written to a
/// temporary name beside `to` and renamed: half written is not left.
pub async fn export(
    api: &Modrinth,
    target: &Target,
    info: &ExportInfo,
    to: &Path,
) -> Result<Exported> {
    let game = target.game_dir.clone();
    let worlds = info.worlds;
    let files = tokio::task::spawn_blocking(move || -> Result<Vec<Hashed>> {
        let list = exported_files(&game, worlds)?;
        let mut out = Vec::with_capacity(list.len());
        for (rel, path) in list {
            let bytes = fs::read(&path).map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?;
            out.push((
                rel,
                path,
                hex::encode(Sha512::digest(&bytes)),
                hex::encode(Sha1::digest(&bytes)),
                bytes.len() as u64,
            ));
        }
        Ok(out)
    })
    .await
    .map_err(|e| Error::BadData(format!("export: {e}")))??;

    let content = |rel: &str| {
        ["mods/", "resourcepacks/", "shaderpacks/"]
            .iter()
            .any(|p| rel.starts_with(p))
    };
    let hashes: Vec<String> = (files.iter())
        .filter(|f| content(&f.0))
        .map(|f| f.2.clone())
        .collect();
    let known = api.versions_for_hashes(&hashes).await?;

    let mut index = Index {
        format_version: 1,
        game: "minecraft".into(),
        version_id: info.version.clone(),
        name: info.name.clone(),
        summary: None,
        files: Vec::new(),
        dependencies: BTreeMap::new(),
    };
    index
        .dependencies
        .insert("minecraft".into(), info.minecraft.clone());
    match (&info.neoforge, &info.fabric_loader) {
        _ if info.forge.is_some() => {
            let f = info.forge.as_deref().unwrap_or_default();
            let build = crate::forge::build_of(f, &info.minecraft).unwrap_or(f);
            index.dependencies.insert("forge".into(), build.to_string());
        }
        (Some(n), _) => {
            index.dependencies.insert("neoforge".into(), n.clone());
        }
        // A Quilt game keeps Quilt's version in `fabric_loader`: its pack names `quilt-loader`.
        (None, Some(l)) if target.quilt => {
            index.dependencies.insert("quilt-loader".into(), l.clone());
        }
        (None, Some(l)) => {
            index.dependencies.insert("fabric-loader".into(), l.clone());
        }
        (None, None) => {}
    }
    let mut overrides: Vec<(String, PathBuf)> = Vec::new();
    for (rel, path, sha512, sha1, size) in files {
        let url = (known.get(&sha512))
            .filter(|_| content(&rel))
            .and_then(|v| {
                let f = v
                    .files
                    .iter()
                    .find(|f| f.hashes.sha512.eq_ignore_ascii_case(&sha512))?;
                api.file_host_allows(&f.url)
                    .then(|| (f.url.clone(), v.environment.clone()))
            });
        match url {
            Some((url, side)) => {
                let server = match side.as_deref() {
                    Some("client_only") => Side::Unsupported,
                    _ => Side::Required,
                };
                index.files.push(IndexFile {
                    path: rel,
                    hashes: BTreeMap::from([("sha1".into(), sha1), ("sha512".into(), sha512)]),
                    env: Some(Env {
                        client: Side::Required,
                        server,
                    }),
                    downloads: vec![url],
                    file_size: size,
                });
            }
            None => overrides.push((rel, path)),
        }
    }
    let done = Exported {
        downloads: index.files.len(),
        overrides: overrides.len(),
    };
    let to = to.to_path_buf();
    tokio::task::spawn_blocking(move || write_zip(&to, &index, &overrides))
        .await
        .map_err(|e| Error::BadData(format!("export: {e}")))??;
    Ok(done)
}

fn write_zip(to: &Path, index: &Index, overrides: &[(String, PathBuf)]) -> Result<()> {
    let dir = to
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let tmp = dir.join(format!(
        ".{}.part",
        to.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| Error::Io { path, source }
    };
    let ze = |e: zip::result::ZipError| Error::BadData(format!("{}: {e}", to.display()));
    let result = (|| -> Result<()> {
        let file = fs::File::create(&tmp).map_err(io(&tmp))?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(true);
        zip.start_file(INDEX, opts).map_err(ze)?;
        let text = serde_json::to_vec_pretty(index).map_err(|source| Error::Parse {
            what: INDEX.into(),
            source,
        })?;
        zip.write_all(&text).map_err(io(&tmp))?;
        for (rel, path) in overrides {
            zip.start_file(format!("overrides/{rel}"), opts)
                .map_err(ze)?;
            let mut f = fs::File::open(path).map_err(io(path))?;
            std::io::copy(&mut f, &mut zip).map_err(io(path))?;
        }
        zip.finish().map_err(ze)?.sync_all().map_err(io(&tmp))?;
        fs::rename(&tmp, to).map_err(io(to))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
