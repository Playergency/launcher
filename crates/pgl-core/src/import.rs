//! „Importuj”: a game from a file or another launcher into a new game of the player's own. What is recognised:
//!
//! - a `.mrpack` (or any zip with `modrinth.index.json` at its root): installed like a Modrinth pack
//!   (`modrinth::mrpack`);
//! - a zip of a game folder (`mods/`, `saves/`, `options.txt`… at its root or under one folder, `.minecraft/` or
//!   `minecraft/` included), a Prism Launcher / MultiMC export among them (`instance.cfg` + `mmc-pack.json` beside
//!   the game folder);
//! - a Prism Launcher / MultiMC instance folder (`instance.cfg` + `mmc-pack.json`, game folder `minecraft/` (Prism)
//!   or `.minecraft/` (MultiMC, older Prism)): version and loader from `mmc-pack.json`'s components
//!   (`net.minecraft`, `net.fabricmc.fabric-loader`; Quilt, Forge and NeoForge are named, not imported); a pack
//!   Prism installed from Modrinth keeps its project and version (`ManagedPack*` in `instance.cfg`);
//! - a vanilla `.minecraft` folder: only its worlds, resource packs, options and server list;
//! - a Prism/MultiMC instance (folder or zip, a game folder inside or not) with patches or jar mods of its own
//!   (Better than Adventure's MultiMC zip): [`Found::custom`], built by `crate::mmc` ([`stage_custom`]).
//!
//! Only [`IMPORTED`] is taken (the same list an export writes), never through a link, never a crash file; zips
//! by the archive rules of `modrinth::mrpack` (plain relative paths, no link entries, entry and size caps). The
//! source is only read.

use crate::error::{Error, Result};
use crate::modrinth::mrpack::{ENTRIES_MAX, UNPACKED_MAX, safe_path};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// What is taken from a game folder.
pub const IMPORTED: [&str; 7] = [
    "mods",
    "config",
    "resourcepacks",
    "shaderpacks",
    "saves",
    "options.txt",
    "servers.dat",
];
/// What is taken from a vanilla `.minecraft` (its `mods/` would be another loader's).
pub const IMPORTED_VANILLA: [&str; 4] = ["saves", "resourcepacks", "options.txt", "servers.dat"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loader {
    Vanilla,
    Fabric(String),
    /// A `.mrpack`'s NeoForge version: installed as a NeoForge game (a game folder of another launcher on NeoForge
    /// is [`Loader::Other`]).
    NeoForge(String),
    /// A `.mrpack`'s Forge build or a Prism game's Forge component version: installed as a Forge game.
    Forge(String),
    /// Quilt, NeoForge: named, not imported.
    Other(String),
    /// Not known (a zip of a game folder without a launcher's file): mods there mean Fabric, the caller decides.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Mrpack,
    /// A CurseForge modpack zip (`manifest.json`): installed through CurseForge's API (official builds only).
    CurseForge,
    /// A zip of a game folder; `root` is the folder's prefix inside it (`""` or `x/minecraft/`).
    Zip {
        root: String,
    },
    Prism,
    Vanilla,
}

/// Something that can be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    /// The file or folder picked (an instance's folder, not its game folder).
    pub path: PathBuf,
    /// The game folder (folders only).
    pub game: Option<PathBuf>,
    /// A name for the new game.
    pub name: String,
    pub minecraft: Option<String>,
    pub loader: Loader,
    /// Prism's record of a Modrinth pack it installed: project and version ids.
    pub modrinth: Option<(String, String)>,
    /// Whether it has mods (a zip or folder without a launcher's file: then it wants Fabric).
    pub has_mods: bool,
    /// An instance with patches or jar mods of its own (`crate::mmc`): its name, icon and whether it is refused.
    pub custom: Option<crate::mmc::Custom>,
}

fn bad(what: impl std::fmt::Display) -> Error {
    Error::Unsupported(what.to_string())
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .or_else(|| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What `path` is (a file or a folder the player picked).
pub fn detect(path: &Path) -> Result<Found> {
    let meta = fs::metadata(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if meta.is_dir() {
        return detect_dir(path);
    }
    detect_zip(path)
}

fn detect_dir(dir: &Path) -> Result<Found> {
    if dir.join("instance.cfg").is_file() && dir.join("mmc-pack.json").is_file() {
        return prism(dir);
    }
    // A `.minecraft` itself, or a folder that holds one.
    let game = if dir.join(".minecraft").is_dir() && !looks_like_game(dir) {
        dir.join(".minecraft")
    } else {
        dir.to_path_buf()
    };
    if !looks_like_game(&game) {
        return Err(bad(format!(
            "{}: not a game folder, a Prism or MultiMC instance or a .minecraft",
            dir.display()
        )));
    }
    Ok(Found {
        kind: Kind::Vanilla,
        path: dir.to_path_buf(),
        minecraft: last_version(&game),
        name: "Minecraft".into(),
        game: Some(game),
        loader: Loader::Vanilla,
        modrinth: None,
        has_mods: false,
        custom: None,
    })
}

fn looks_like_game(dir: &Path) -> bool {
    ["saves", "mods", "options.txt", "resourcepacks"]
        .iter()
        .any(|n| fs::symlink_metadata(dir.join(n)).is_ok_and(|m| !m.file_type().is_symlink()))
}

/// The vanilla launcher's last played version (`launcher_profiles.json`'s newest `lastVersionId` that is a plain
/// release id), when it says.
fn last_version(game: &Path) -> Option<String> {
    let bytes = read_capped(&game.join("launcher_profiles.json"), 4 << 20)?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let mut best: Option<(String, String)> = None;
    for p in v.get("profiles")?.as_object()?.values() {
        let id = p
            .get("lastVersionId")
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let used = p
            .get("lastUsed")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        if id.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && !id.is_empty()
            && best.as_ref().is_none_or(|(u, _)| used > *u)
        {
            best = Some((used, id.to_string()));
        }
    }
    best.map(|(_, id)| id)
}

fn read_capped(path: &Path, max: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    fs::read(path).ok()
}

/// Version and loader from `mmc-pack.json`'s components.
fn components(bytes: &[u8]) -> Result<(Option<String>, Loader)> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|source| Error::Parse {
        what: "mmc-pack.json".into(),
        source,
    })?;
    let list = (v.get("components").and_then(|c| c.as_array()))
        .cloned()
        .unwrap_or_default();
    let ver = |uid: &str| {
        (list.iter())
            .find(|c| c.get("uid").and_then(|u| u.as_str()) == Some(uid))
            .map(|c| {
                c.get("version")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string()
            })
    };
    let other = [
        ("org.quiltmc.quilt-loader", "Quilt"),
        ("net.neoforged", "NeoForge"),
    ]
    .into_iter()
    .find(|(uid, _)| ver(uid).is_some())
    .map(|(_, n)| n.to_string());
    // Prism's Forge component (`net.minecraftforge`, its version a Forge build): imported as a Forge game.
    let forge = ver("net.minecraftforge").filter(|v| !v.is_empty());
    let loader = match (other, ver("net.fabricmc.fabric-loader")) {
        (Some(o), _) => Loader::Other(o),
        (None, _) if forge.is_some() => Loader::Forge(forge.unwrap_or_default()),
        (None, Some(f)) if !f.is_empty() => Loader::Fabric(f),
        _ => Loader::Vanilla,
    };
    Ok((ver("net.minecraft").filter(|m| !m.is_empty()), loader))
}

/// `key=value` of an `instance.cfg`.
fn cfg_value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn prism(dir: &Path) -> Result<Found> {
    let cfg = read_capped(&dir.join("instance.cfg"), 1 << 20).unwrap_or_default();
    let cfg = String::from_utf8_lossy(&cfg).into_owned();
    let custom = crate::mmc::detect(&crate::mmc::Source::Dir(dir), &cfg)?;
    let pack = read_capped(&dir.join("mmc-pack.json"), 1 << 20)
        .ok_or_else(|| bad("mmc-pack.json cannot be read"))?;
    let (minecraft, loader) = components(&pack)?;
    let game = ["minecraft", ".minecraft"]
        .iter()
        .map(|n| dir.join(n))
        .find(|g| fs::symlink_metadata(g).is_ok_and(|m| m.is_dir()))
        .unwrap_or_else(|| dir.join("minecraft"));
    let modrinth = match cfg_value(&cfg, "ManagedPackType").as_deref() {
        Some("modrinth") => {
            cfg_value(&cfg, "ManagedPackID").zip(cfg_value(&cfg, "ManagedPackVersionID"))
        }
        _ => None,
    };
    Ok(Found {
        kind: Kind::Prism,
        path: dir.to_path_buf(),
        has_mods: dir_has_files(&game.join("mods")),
        game: Some(game),
        name: (custom.as_ref().map(|c| c.title.clone()))
            .or_else(|| cfg_value(&cfg, "name"))
            .unwrap_or_else(|| stem(dir)),
        minecraft,
        loader,
        modrinth,
        custom,
    })
}

fn dir_has_files(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut r| r.any(|e| e.is_ok_and(|e| e.path().is_file())))
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<fs::File>> {
    let f = fs::File::open(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let z =
        zip::ZipArchive::new(f).map_err(|e| bad(format!("{}: not a zip ({e})", path.display())))?;
    if z.len() > ENTRIES_MAX {
        return Err(Error::BadData(format!(
            "{}: {} entries",
            path.display(),
            z.len()
        )));
    }
    Ok(z)
}

fn names(z: &mut zip::ZipArchive<fs::File>) -> Result<Vec<String>> {
    (0..z.len())
        .map(|i| {
            let f = z
                .by_index_raw(i)
                .map_err(|e| Error::BadData(e.to_string()))?;
            Ok(f.name()
                .map_err(|e| Error::BadData(e.to_string()))?
                .to_string())
        })
        .collect()
}

fn detect_zip(path: &Path) -> Result<Found> {
    let mut z = open_zip(path)?;
    let names = names(&mut z)?;
    if names.iter().any(|n| n == crate::modrinth::mrpack::INDEX) {
        let pack = crate::modrinth::mrpack::open(path)?;
        let loader = match pack.index.loader() {
            crate::modrinth::mrpack::PackLoader::Vanilla => Loader::Vanilla,
            crate::modrinth::mrpack::PackLoader::Fabric(v) => Loader::Fabric(v),
            crate::modrinth::mrpack::PackLoader::NeoForge(v) => Loader::NeoForge(v),
            crate::modrinth::mrpack::PackLoader::Forge(v) => Loader::Forge(v),
            // As a CurseForge Quilt pack's: named, not imported (Dodaj grę installs it).
            crate::modrinth::mrpack::PackLoader::Quilt(v) => Loader::Other(format!("Quilt {v}")),
            crate::modrinth::mrpack::PackLoader::Other(o) => Loader::Other(o),
        };
        return Ok(Found {
            kind: Kind::Mrpack,
            path: path.to_path_buf(),
            game: None,
            name: pack.index.name.clone(),
            minecraft: pack.index.minecraft().map(str::to_string),
            has_mods: pack.client_files().any(|f| f.path.starts_with("mods/")),
            loader,
            modrinth: None,
            custom: None,
        });
    }
    if names.iter().any(|n| n == crate::curseforge::pack::MANIFEST) {
        let pack = crate::curseforge::pack::open(path)?;
        let m = &pack.manifest;
        use crate::atlauncher::PackLoader as L;
        let loader = match m.loader()? {
            L::Vanilla => Loader::Vanilla,
            L::Fabric(v) => Loader::Fabric(v),
            L::NeoForge(v) => Loader::NeoForge(v),
            L::Quilt(v) => Loader::Other(format!("Quilt {v}")),
            L::Forge(v) => Loader::Forge(v),
        };
        return Ok(Found {
            kind: Kind::CurseForge,
            path: path.to_path_buf(),
            game: None,
            name: m.name.clone(),
            minecraft: Some(m.minecraft.version.clone()),
            has_mods: !m.files.is_empty(),
            loader,
            modrinth: None,
            custom: None,
        });
    }
    // A Prism/MultiMC export: `<p>mmc-pack.json` beside `<p>minecraft/` or `<p>.minecraft/`.
    let mut prism: Option<(String, String)> = None;
    for n in &names {
        if let Some(p) = n.strip_suffix("mmc-pack.json")
            && (p.is_empty() || p.ends_with('/'))
            && p.matches('/').count() <= 1
        {
            let root = ["minecraft/", ".minecraft/"]
                .iter()
                .map(|g| format!("{p}{g}"))
                .find(|r| names.iter().any(|x| x.starts_with(r.as_str())));
            if let Some(r) = root {
                prism = Some((p.to_string(), r));
                break;
            }
            // An instance with patches or jar mods of its own needs no game folder (BTA's MultiMC zip has none).
            let src = crate::mmc::Source::Zip { path, prefix: p };
            if crate::mmc::is_custom(&src)? {
                prism = Some((p.to_string(), format!("{p}minecraft/")));
                break;
            }
        }
    }
    if let Some((p, root)) = prism {
        let mut bytes = Vec::new();
        z.by_name(&format!("{p}mmc-pack.json"))
            .map_err(|e| Error::BadData(e.to_string()))?
            .take(1 << 20)
            .read_to_end(&mut bytes)
            .map_err(|source| Error::Io {
                path: path.to_path_buf(),
                source,
            })?;
        let (minecraft, loader) = components(&bytes)?;
        let mut cfg = Vec::new();
        if let Ok(f) = z.by_name(&format!("{p}instance.cfg")) {
            let _ = f.take(1 << 20).read_to_end(&mut cfg);
        }
        let cfg = String::from_utf8_lossy(&cfg).into_owned();
        let custom = crate::mmc::detect(&crate::mmc::Source::Zip { path, prefix: &p }, &cfg)?;
        return Ok(Found {
            kind: Kind::Zip { root: root.clone() },
            path: path.to_path_buf(),
            game: None,
            name: (custom.as_ref().map(|c| c.title.clone()))
                .or_else(|| cfg_value(&cfg, "name"))
                .unwrap_or_else(|| stem(path)),
            custom,
            minecraft,
            has_mods: names
                .iter()
                .any(|n| n.starts_with(&format!("{root}mods/")) && !n.ends_with('/')),
            loader,
            modrinth: None,
        });
    }
    // A game folder: the shortest prefix with one of its marks.
    let marks = ["mods/", "saves/", "options.txt", "resourcepacks/"];
    let root = (names.iter())
        .filter_map(|n| {
            marks.iter().find_map(|m| {
                let i = n.find(m)?;
                let p = &n[..i];
                (p.is_empty() || p.ends_with('/')).then(|| p.to_string())
            })
        })
        .filter(|p| p.matches('/').count() <= 2)
        .min_by_key(|p| p.len())
        .ok_or_else(|| bad(format!("{}: no game folder in the zip", path.display())))?;
    let has_mods = names
        .iter()
        .any(|n| n.starts_with(&format!("{root}mods/")) && n.ends_with(".jar"));
    Ok(Found {
        kind: Kind::Zip { root },
        path: path.to_path_buf(),
        game: None,
        name: stem(path),
        minecraft: None,
        loader: Loader::Unknown,
        modrinth: None,
        has_mods,
        custom: None,
    })
}

/// The Prism Launcher and MultiMC instances in the usual folders under `home` (native and Flatpak), for Gaming
/// Mode, where no file chooser opens. Unreadable or other-loader instances are listed too (the screen says why
/// they cannot be imported).
pub fn find_instances(home: &Path) -> Vec<Found> {
    let roots = [
        ".local/share/PrismLauncher/instances",
        ".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/instances",
        ".local/share/multimc/instances",
        ".local/share/MultiMC/instances",
        ".var/app/org.multimc.MultiMC/data/multimc/instances",
    ];
    let mut out = Vec::new();
    for r in roots {
        let Ok(rd) = fs::read_dir(home.join(r)) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect();
        dirs.sort();
        for d in dirs {
            if let Ok(f) = prism(&d)
                && d.join("instance.cfg").is_file()
            {
                out.push(f);
            }
            if out.len() >= 50 {
                return out;
            }
        }
    }
    out
}

/// Stages a [`Found::custom`] instance's own files into `dest` (the new game's `crate::mmc::DIR`) and returns their
/// fingerprint; the icon goes as `icon.png`.
pub fn stage_custom(found: &Found, dest: &Path) -> Result<String> {
    let c = found
        .custom
        .as_ref()
        .ok_or_else(|| bad("not an instance with patches or jar mods"))?;
    if c.refused.is_some() {
        return Err(bad("this instance cannot be imported"));
    }
    let (cfg, src) = match &found.kind {
        Kind::Prism => (
            read_capped(&found.path.join("instance.cfg"), 1 << 20).unwrap_or_default(),
            crate::mmc::Source::Dir(&found.path),
        ),
        Kind::Zip { .. } => {
            let mut z = open_zip(&found.path)?;
            let mut cfg = Vec::new();
            if let Ok(f) = z.by_name(&format!("{}instance.cfg", c.prefix)) {
                let _ = f.take(1 << 20).read_to_end(&mut cfg);
            }
            (
                cfg,
                crate::mmc::Source::Zip {
                    path: &found.path,
                    prefix: &c.prefix,
                },
            )
        }
        _ => return Err(bad("not an instance with patches or jar mods")),
    };
    crate::mmc::stage(&src, &String::from_utf8_lossy(&cfg), dest)
}

/// A new game `name` of a [`Found::custom`] instance (the CLI's and the rig's import; the app makes its game its own
/// way): vanilla on the instance's Minecraft, titled with its name, its files staged, its game folder copied. Half
/// made is not made: a failure removes the game.
pub fn create_custom(layout: &crate::Layout, found: &Found, name: &str) -> Result<()> {
    let c = found
        .custom
        .as_ref()
        .ok_or_else(|| bad("not an instance with patches or jar mods"))?;
    match &c.refused {
        Some(crate::mmc::Refused::Updater) => {
            return Err(bad(
                "BTA's updater installs into Prism's own folders: import BTA's MultiMC instance zip instead",
            ));
        }
        Some(crate::mmc::Refused::Other(why)) => return Err(bad(why)),
        None => {}
    }
    let mc = found
        .minecraft
        .clone()
        .ok_or_else(|| bad("mmc-pack.json names no Minecraft version"))?;
    let mut cfg = crate::InstanceConfig::new(name, mc);
    cfg.title = Some(found.name.clone());
    crate::instance::create(layout, &cfg)?;
    let dir = layout.instance(name)?;
    let done = stage_custom(found, &dir.join(crate::mmc::DIR))
        .and_then(|_| copy_into(found, &dir.join(".minecraft")));
    if let Err(e) = done {
        let _ = crate::instance::remove(layout, name);
        return Err(e);
    }
    Ok(())
}

/// Copies what `found` brings into the new game folder `game` (empty or holding only the copied options): from a
/// folder [`IMPORTED`] (a vanilla one [`IMPORTED_VANILLA`]), from a zip the same under its root. Returns how many
/// files. Not for a `.mrpack` (that is installed).
pub fn copy_into(found: &Found, game: &Path) -> Result<usize> {
    fs::create_dir_all(game).map_err(|source| Error::Io {
        path: game.to_path_buf(),
        source,
    })?;
    match &found.kind {
        Kind::Mrpack | Kind::CurseForge => Err(bad("a modpack is installed, not copied")),
        Kind::Zip { root } => unzip(&found.path, root, game),
        Kind::Prism | Kind::Vanilla => {
            let from = found.game.as_deref().ok_or_else(|| bad("no game folder"))?;
            let list: &[&str] = match found.kind {
                Kind::Vanilla => &IMPORTED_VANILLA,
                _ => &IMPORTED,
            };
            let mut n = 0usize;
            let mut bytes = 0u64;
            for top in list {
                copy_tree(&from.join(top), &game.join(top), &mut n, &mut bytes)?;
            }
            Ok(n)
        }
    }
}

fn copy_tree(from: &Path, to: &Path, n: &mut usize, bytes: &mut u64) -> Result<()> {
    let io = |p: &Path| {
        let p = p.to_path_buf();
        move |source| Error::Io { path: p, source }
    };
    let Ok(meta) = fs::symlink_metadata(from) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_file() {
        let name = from
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if crate::crashfile::is_crash_file(&name) || name.ends_with(".part") {
            return Ok(());
        }
        *n += 1;
        *bytes = bytes.saturating_add(meta.len());
        if *n > ENTRIES_MAX * 5 || *bytes > UNPACKED_MAX * 4 {
            return Err(Error::BadData("too much to import".into()));
        }
        if fs::symlink_metadata(to).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(Error::BadData(format!("{} is a link", to.display())));
        }
        fs::copy(from, to).map_err(io(to))?;
        return Ok(());
    }
    if !meta.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(to).map_err(io(to))?;
    let mut entries: Vec<_> = (fs::read_dir(from).map_err(io(from))?)
        .filter_map(|e| e.ok().map(|e| e.file_name()))
        .collect();
    entries.sort();
    for e in entries {
        copy_tree(&from.join(&e), &to.join(&e), n, bytes)?;
    }
    Ok(())
}

fn unzip(path: &Path, root: &str, game: &Path) -> Result<usize> {
    let mut z = open_zip(path)?;
    let mut n = 0usize;
    let mut total = 0u64;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| Error::BadData(e.to_string()))?;
        let name = f
            .name()
            .map_err(|e| Error::BadData(e.to_string()))?
            .to_string();
        let Some(rest) = name.strip_prefix(root) else {
            continue;
        };
        if rest.is_empty() || f.is_dir() || name.ends_with('/') {
            continue;
        }
        let top = rest.split('/').next().unwrap_or("");
        if !IMPORTED.contains(&top) {
            continue;
        }
        if f.is_symlink() {
            return Err(Error::unsafe_name(&name, "a link"));
        }
        let rel = safe_path(rest)?;
        let file_name = rest.rsplit('/').next().unwrap_or(rest);
        if crate::crashfile::is_crash_file(file_name) {
            continue;
        }
        total = total.saturating_add(f.size());
        if total > UNPACKED_MAX {
            return Err(Error::BadData("the zip unpacks too large".into()));
        }
        // Never through a link already there (the folder is new, but be strict).
        let mut at = game.to_path_buf();
        for c in rel.components() {
            at.push(c);
            if fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(Error::BadData(format!("{} is a link", at.display())));
            }
        }
        if let Some(p) = at.parent() {
            fs::create_dir_all(p).map_err(|source| Error::Io {
                path: p.to_path_buf(),
                source,
            })?;
        }
        let size = f.size();
        let mut out = fs::File::create(&at).map_err(|source| Error::Io {
            path: at.clone(),
            source,
        })?;
        crate::modrinth::mrpack::read_whole(&mut f, size, |b| out.write_all(b))
            .map_err(|e| crate::modrinth::mrpack::entry_err(path, &rel, &at, e))?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_of(at: &Path, entries: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(fs::File::create(at).unwrap());
        for (n, b) in entries {
            z.start_file(*n, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
    }

    fn mmc(mc: &str, extra: &str) -> String {
        format!(
            r#"{{"formatVersion":1,"components":[{{"uid":"org.lwjgl3","version":"3.4.3"}},{{"uid":"net.minecraft","version":"{mc}"}}{extra}]}}"#
        )
    }

    const FABRIC: &str = r#",{"uid":"net.fabricmc.intermediary","version":"26.3"},{"uid":"net.fabricmc.fabric-loader","version":"0.20.1"}"#;

    /// A file in the zip whose bytes are not the ones its CRC-32 names fails the import (a damaged world or mod is
    /// never taken for the player's own).
    #[test]
    fn a_damaged_zip_entry_fails_the_import() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("g.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        z.start_file("saves/w/level.dat", stored).unwrap();
        z.write_all(b"the whole world").unwrap();
        z.finish().unwrap();
        assert_eq!(unzip(&p, "", &d.path().join("ok")).unwrap(), 1);
        let mut b = fs::read(&p).unwrap();
        let i = b.windows(15).position(|w| w == b"the whole world").unwrap();
        b[i] = b'T';
        fs::write(&p, b).unwrap();
        assert!(unzip(&p, "", &d.path().join("bad")).is_err());
    }

    #[cfg(unix)]
    /// A Prism instance folder (the shape of a real one: `instance.cfg`, `mmc-pack.json`, `minecraft/`): version,
    /// loader, name, Modrinth pack ids; only the listed folders copied, never logs or links.
    #[test]
    fn a_prism_instance_imports() {
        let d = tempfile::tempdir().unwrap();
        let inst = d.path().join("26.3");
        let g = inst.join("minecraft");
        for s in ["mods", "saves/w", "logs", "config"] {
            fs::create_dir_all(g.join(s)).unwrap();
        }
        fs::write(
            inst.join("instance.cfg"),
            "InstanceType=OneSix\nname=Moja 26.3\nManagedPackType=modrinth\nManagedPackID=P1\nManagedPackVersionID=V1\n",
        )
        .unwrap();
        fs::write(inst.join("mmc-pack.json"), mmc("26.3", FABRIC)).unwrap();
        fs::write(g.join("mods/a.jar"), b"a").unwrap();
        fs::write(g.join("saves/w/level.dat"), b"w").unwrap();
        fs::write(g.join("logs/latest.log"), b"token").unwrap();
        fs::write(g.join("options.txt"), b"o").unwrap();
        std::os::unix::fs::symlink("/etc", g.join("config/etc")).unwrap();
        let f = detect(&inst).unwrap();
        assert_eq!(f.kind, Kind::Prism);
        assert_eq!(f.name, "Moja 26.3");
        assert_eq!(f.minecraft.as_deref(), Some("26.3"));
        assert_eq!(f.loader, Loader::Fabric("0.20.1".into()));
        assert_eq!(f.modrinth, Some(("P1".into(), "V1".into())));
        assert!(f.has_mods);
        let to = d.path().join("new");
        assert_eq!(copy_into(&f, &to).unwrap(), 3);
        assert!(to.join("mods/a.jar").is_file() && to.join("saves/w/level.dat").is_file());
        assert!(!to.join("logs").exists() && !to.join("config/etc").exists());

        // Found in the usual folder; Forge's component makes a Forge game.
        let home = d.path().join("home");
        let other = home.join(".local/share/PrismLauncher/instances/forge");
        fs::create_dir_all(other.join(".minecraft")).unwrap();
        fs::write(other.join("instance.cfg"), "name=Forge\n").unwrap();
        fs::write(
            other.join("mmc-pack.json"),
            mmc("1.20.1", r#",{"uid":"net.minecraftforge","version":"47"}"#),
        )
        .unwrap();
        let found = find_instances(&home);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].loader, Loader::Forge("47".into()));
        assert_eq!(
            found[0].game.as_deref(),
            Some(other.join(".minecraft").as_path())
        );
        // A Forge game keeps its mods: Prism's folder is copied by kind, never by loader.
        fs::create_dir_all(other.join(".minecraft/mods")).unwrap();
        fs::write(other.join(".minecraft/mods/jei-forge.jar"), b"jar").unwrap();
        let into = d.path().join("forge-copy");
        copy_into(&found[0], &into).unwrap();
        assert_eq!(fs::read(into.join("mods/jei-forge.jar")).unwrap(), b"jar");
    }

    #[test]
    fn a_vanilla_minecraft_brings_worlds_packs_and_options_only() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join(".minecraft");
        for s in ["saves/w", "resourcepacks", "mods", "versions/26.3"] {
            fs::create_dir_all(g.join(s)).unwrap();
        }
        fs::write(g.join("saves/w/level.dat"), b"w").unwrap();
        fs::write(g.join("resourcepacks/r.zip"), b"r").unwrap();
        fs::write(g.join("mods/forge.jar"), b"f").unwrap();
        fs::write(g.join("options.txt"), b"o").unwrap();
        fs::write(
            g.join("launcher_profiles.json"),
            r#"{"profiles":{"a":{"lastVersionId":"1.21.4","lastUsed":"2026-01-01"},"b":{"lastVersionId":"26.3","lastUsed":"2026-11-01"},"c":{"lastVersionId":"fabric-loader-x","lastUsed":"2026-12-01"}}}"#,
        )
        .unwrap();
        // The folder that holds `.minecraft` is taken as well as `.minecraft` itself.
        let f = detect(d.path()).unwrap();
        assert_eq!(f.kind, Kind::Vanilla);
        assert_eq!(f.minecraft.as_deref(), Some("26.3"));
        let to = d.path().join("new");
        assert_eq!(copy_into(&f, &to).unwrap(), 3);
        assert!(!to.join("mods").exists());
        assert!(detect(&d.path().join("new/saves")).is_err());
    }

    /// A CurseForge pack zip (`manifest.json`): installed (through CurseForge's API), never copied; its loader read.
    #[test]
    fn a_curseforge_pack_zip_is_a_pack() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("Sample Pack.zip");
        zip_of(
            &z,
            &[
                (
                    "manifest.json",
                    include_bytes!("curseforge/fixtures/sample.manifest.json"),
                ),
                ("overrides/options.txt", b"x"),
            ],
        );
        let f = detect(&z).unwrap();
        assert_eq!(f.kind, Kind::CurseForge);
        assert_eq!(f.minecraft.as_deref(), Some("26.3"));
        assert!(matches!(f.loader, Loader::Fabric(_)), "{:?}", f.loader);
        assert!(f.has_mods);
        assert!(copy_into(&f, &d.path().join("to")).is_err());
    }

    #[test]
    fn zips_of_game_folders_and_prism_exports() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("export.zip");
        zip_of(
            &z,
            &[
                ("Moja/instance.cfg", b"name=Z Prisma\n"),
                ("Moja/mmc-pack.json", mmc("1.21.1", FABRIC).as_bytes()),
                ("Moja/.minecraft/mods/a.jar", b"a"),
                ("Moja/.minecraft/logs/latest.log", b"x"),
            ],
        );
        let f = detect(&z).unwrap();
        assert_eq!(
            f.kind,
            Kind::Zip {
                root: "Moja/.minecraft/".into()
            }
        );
        assert_eq!(f.name, "Z Prisma");
        assert_eq!(f.minecraft.as_deref(), Some("1.21.1"));
        let to = d.path().join("a");
        assert_eq!(copy_into(&f, &to).unwrap(), 1);
        assert!(to.join("mods/a.jar").is_file() && !to.join("logs").exists());

        let z = d.path().join("game.zip");
        zip_of(
            &z,
            &[
                ("saves/w/level.dat", b"w"),
                ("mods/b.jar", b"b"),
                ("screenshots/s.png", b"s"),
            ],
        );
        let f = detect(&z).unwrap();
        assert_eq!(
            f.kind,
            Kind::Zip {
                root: String::new()
            }
        );
        assert_eq!(f.loader, Loader::Unknown);
        assert!(f.has_mods);
        let to = d.path().join("b");
        assert_eq!(copy_into(&f, &to).unwrap(), 2);

        // A climbing entry under the root refuses the zip.
        let z = d.path().join("evil.zip");
        zip_of(&z, &[("mods/a.jar", b"a"), ("mods/../../evil", b"e")]);
        let f = detect(&z).unwrap();
        assert!(copy_into(&f, &d.path().join("c")).is_err());
        assert!(!d.path().join("evil").exists());

        // One name Windows cannot hold (a Linux folder zipped can) refuses the whole zip, on every system; the same
        // zip with a plain name imports.
        let z = d.path().join("plain.zip");
        zip_of(&z, &[("mods/a.jar", b"a"), ("mods/ok.jar", b"x")]);
        assert_eq!(
            copy_into(&detect(&z).unwrap(), &d.path().join("p")).unwrap(),
            2
        );
        for (i, bad) in [
            "mods/a:b.jar",
            "mods/nul.txt",
            "saves/w/trail.",
            "mods/q?.jar",
        ]
        .into_iter()
        .enumerate()
        {
            let z = d.path().join(format!("win{i}.zip"));
            zip_of(&z, &[("mods/a.jar", b"a"), (bad, b"x")]);
            let copied = detect(&z).and_then(|f| copy_into(&f, &d.path().join(format!("w{i}"))));
            // The refusal names the entry (under the zip's game folder), as it is.
            assert!(
                matches!(&copied, Err(Error::UnsafeName { name, .. }) if name == bad),
                "{bad}: {copied:?}"
            );
        }
        // An entry name with control and direction characters, very long: named without them, capped.
        let long = format!("mods/\u{1b}[31m\u{202e}{}a:b.jar", "x".repeat(300));
        let z = d.path().join("hidden.zip");
        zip_of(&z, &[("mods/a.jar", b"a"), (&long, b"x")]);
        match detect(&z).and_then(|f| copy_into(&f, &d.path().join("h"))) {
            Err(Error::UnsafeName { name, .. }) => {
                assert!(
                    name.starts_with("mods/[31mxxx") && name.ends_with("xxxa:b.jar"),
                    "{name}"
                );
                assert!(
                    name.contains('…') && !name.chars().any(|c| c.is_control() || c == '\u{202e}')
                );
                assert_eq!(name.chars().count(), crate::error::SHOWN_NAME_MAX);
            }
            other => panic!("{other:?}"),
        }

        let z = d.path().join("none.zip");
        zip_of(&z, &[("readme.txt", b"r")]);
        assert!(detect(&z).is_err());
    }

    /// BTA's MultiMC zip (no game folder, a jar mod and patches): found under its own name, staged for the install;
    /// its updater (a jar mod that installs into Prism's folders) is refused.
    #[test]
    fn an_instance_zip_with_jar_mods_is_found_and_staged() {
        let d = tempfile::tempdir().unwrap();
        let jarmod = {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            w.start_file(
                "net/minecraft/client/Minecraft.class",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.write_all(b"bta").unwrap();
            w.finish().unwrap().into_inner()
        };
        let z = d.path().join("bta.v8.0.1.mmc.zip");
        zip_of(
            &z,
            &[
                (
                    "mmc-pack.json",
                    include_bytes!("../tests/fixtures/bta-8_0_1-mmc-pack.json"),
                ),
                (
                    "instance.cfg",
                    b"iconKey=v8_0_1\nname=Better than Adventure! (Managed)\n",
                ),
                ("v8_0_1.png", b"png"),
                (
                    "patches/net.minecraft.json",
                    include_bytes!("../tests/fixtures/bta-8_0_1-net.minecraft.json"),
                ),
                (
                    "patches/org.lwjgl.json",
                    include_bytes!("../tests/fixtures/bta-8_0_1-org.lwjgl.json"),
                ),
                (
                    "patches/custom.jarmod.bta.json",
                    include_bytes!("../tests/fixtures/bta-8_0_1-custom.jarmod.bta.json"),
                ),
                ("jarmods/bta.jar", &jarmod),
            ],
        );
        let f = detect(&z).unwrap();
        assert_eq!(f.name, "Better than Adventure! 8_0_1");
        assert_eq!(f.minecraft.as_deref(), Some("b1.7.3"));
        assert_eq!(f.loader, Loader::Vanilla);
        let c = f.custom.clone().unwrap();
        assert_eq!((c.refused, c.icon.as_deref()), (None, Some("v8_0_1.png")));
        let to = d.path().join("game");
        assert_eq!(copy_into(&f, &to.join(".minecraft")).unwrap(), 0);
        let fp = stage_custom(&f, &to.join(crate::mmc::DIR)).unwrap();
        assert_eq!(crate::mmc::recorded(&to), Some(fp));
        assert!(to.join("mmc/icon.png").is_file());

        // The same as a folder (Prism's instances folder).
        let inst = d.path().join("inst");
        fs::create_dir_all(inst.join("patches")).unwrap();
        fs::create_dir_all(inst.join("jarmods")).unwrap();
        let mut a = zip::ZipArchive::new(fs::File::open(&z).unwrap()).unwrap();
        for i in 0..a.len() {
            let mut e = a.by_index(i).unwrap();
            let mut b = Vec::new();
            e.read_to_end(&mut b).unwrap();
            fs::write(inst.join(e.name().unwrap().to_string()), b).unwrap();
        }
        let f = detect(&inst).unwrap();
        assert_eq!(f.kind, Kind::Prism);
        assert_eq!(f.name, "Better than Adventure! 8_0_1");
        assert!(stage_custom(&f, &d.path().join("g2/mmc")).is_ok());
    }
}
