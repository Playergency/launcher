//! „Dodaj plik moda”: a `.jar` of the player's own copied into a game's `mods/`, after a check
//! that it is a mod for that game's loader. Such a file is the game's „Własny plik”: no updates, on/off and Usuń as
//! any other. Never into a ready pack's game (the app refuses it; „Zrób z tego swoją grę” is the way).
//!
//! What a loader reads: Fabric `fabric.mod.json`; Quilt `quilt.mod.json` and Fabric's file too (it runs Fabric's
//! mods); NeoForge `META-INF/neoforge.mods.toml` (NeoForge 20.5, Minecraft 1.20.5, on) and, before 1.20.5,
//! `META-INF/mods.toml` (NeoForge 20.2–20.4 still read Forge's file name); Forge `META-INF/mods.toml` (1.13 on) and,
//! before 1.13, `mcmod.info` (a legacy mod without one is refused: nothing else in the jar says it is a Forge mod).
//! Legacy Fabric and Babric read Fabric's file. A vanilla game takes no mods.

use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use crate::instance::{InstanceConfig, LoaderKind};

/// The largest jar taken (a mod is rarely over 50 MB; a modpack's fat jar is not one mod).
pub const MAX_JAR: u64 = 512 << 20;

/// Why a file is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Not a `.jar` (by its name), a link, or not a plain file.
    NotAJar,
    /// Larger than [`MAX_JAR`].
    TooLarge,
    /// Not a zip archive.
    NotAZip,
    /// A zip with no mod description a loader reads.
    NoMod,
    /// A mod for another loader: its name (`Fabric`, `Quilt`, `NeoForge`, `Forge`).
    OtherLoader(&'static str),
    /// The game has no mod loader (vanilla).
    Vanilla,
    /// A file of that name is in `mods/` already (on or off).
    Exists,
    /// Our own pad jar's name: the launcher's own file.
    Ours,
    /// The copy failed (the reason).
    Io(String),
}

/// The loaders a jar describes itself for, as file names inside it.
fn descriptors<R: Read + Seek>(r: &mut R) -> Result<Vec<&'static str>, Refused> {
    let entries = crate::pad::zip_entries(r)
        .map_err(|_| Refused::NotAZip)?
        .ok_or(Refused::NotAZip)?;
    let has = |name: &str| entries.iter().any(|e| e.name == name.as_bytes());
    Ok([
        "fabric.mod.json",
        "quilt.mod.json",
        crate::pad::NEOFORGE_MODS_TOML,
        "META-INF/mods.toml",
        "mcmod.info",
    ]
    .into_iter()
    .filter(|n| has(n))
    .collect())
}

/// Whether a NeoForge game on `minecraft` still reads `META-INF/mods.toml` (before 1.20.5).
fn neoforge_reads_mods_toml(minecraft: &str) -> bool {
    let mut parts = minecraft.split('.').map(|p| p.parse::<u32>().ok());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Some(1)), Some(Some(20)), patch) => patch.flatten().unwrap_or(0) < 5,
        (Some(Some(1)), Some(Some(minor)), _) => minor < 20,
        _ => false,
    }
}

/// Whether a Forge game on `minecraft` reads `META-INF/mods.toml` (1.13 on; before, `mcmod.info`).
fn forge_reads_mods_toml(minecraft: &str) -> bool {
    let mut parts = minecraft.split('.').map(|p| p.parse::<u32>().ok());
    match (parts.next(), parts.next()) {
        (Some(Some(1)), Some(Some(minor))) => minor >= 13,
        // 26.x and any later scheme: the modern file.
        (Some(Some(major)), _) => major > 1,
        _ => false,
    }
}

/// Checks `jar` against `cfg`'s loader without copying it.
pub fn check(jar: &Path, cfg: &InstanceConfig) -> Result<(), Refused> {
    let name = jar.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let meta = std::fs::symlink_metadata(jar).map_err(|e| Refused::Io(e.to_string()))?;
    if !meta.is_file() || !name.to_ascii_lowercase().ends_with(".jar") || name.starts_with('.') {
        return Err(Refused::NotAJar);
    }
    if meta.len() > MAX_JAR {
        return Err(Refused::TooLarge);
    }
    let mut f = std::fs::File::open(jar).map_err(|e| Refused::Io(e.to_string()))?;
    let found = descriptors(&mut f)?;
    let fabric = found.contains(&"fabric.mod.json");
    let quilt = found.contains(&"quilt.mod.json");
    let neo = found.contains(&crate::pad::NEOFORGE_MODS_TOML);
    let forge = found.contains(&"META-INF/mods.toml");
    let legacy_forge = found.contains(&"mcmod.info");
    let fits = if cfg.forge.is_some() {
        // Forge's own file by era: mods.toml from 1.13, mcmod.info before (the same split as NeoForge's above).
        if forge_reads_mods_toml(&cfg.minecraft) {
            forge
        } else {
            legacy_forge
        }
    } else if cfg.neoforge.is_some() {
        neo || (forge && neoforge_reads_mods_toml(&cfg.minecraft))
    } else if cfg.fabric_loader.is_some() {
        match cfg.loader {
            // Legacy Fabric and Babric read Fabric's own descriptor (`crate::legacyfabric`).
            LoaderKind::Fabric | LoaderKind::LegacyFabric | LoaderKind::Babric => fabric,
            LoaderKind::Quilt => fabric || quilt,
        }
    } else {
        return Err(Refused::Vanilla);
    };
    if fits {
        return Ok(());
    }
    Err(match () {
        _ if neo => Refused::OtherLoader("NeoForge"),
        _ if quilt => Refused::OtherLoader("Quilt"),
        _ if fabric => Refused::OtherLoader("Fabric"),
        _ if forge || legacy_forge => Refused::OtherLoader("Forge"),
        _ => Refused::NoMod,
    })
}

/// Copies `jar` into `mods` (a folder of a game run by `cfg`) under its own name, after [`check`]: never over a file
/// there (on or off), never our pad jar's name; written beside as a hidden part file, renamed when whole. Returns the
/// new file.
pub fn add(jar: &Path, mods: &Path, cfg: &InstanceConfig) -> Result<PathBuf, Refused> {
    check(jar, cfg)?;
    let name = jar
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Refused::NotAJar)?;
    crate::layout::safe_segment(name).map_err(|_| Refused::NotAJar)?;
    if name.starts_with(crate::pad::PREFIX) {
        return Err(Refused::Ours);
    }
    let io = |e: std::io::Error| Refused::Io(e.to_string());
    std::fs::create_dir_all(mods).map_err(io)?;
    let to = mods.join(name);
    let off = mods.join(format!("{name}{}", crate::modrinth::content::DISABLED));
    if std::fs::symlink_metadata(&to).is_ok() || std::fs::symlink_metadata(&off).is_ok() {
        return Err(Refused::Exists);
    }
    let part = mods.join(format!(".{name}.{}.part", std::process::id()));
    let copied = (|| {
        let mut from = std::fs::File::open(jar)?;
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)?;
        std::io::copy(&mut from, &mut out)?;
        out.sync_all()?;
        drop(out);
        // Not over a file that came meanwhile: a hard link fails when the name is taken.
        std::fs::hard_link(&part, &to)?;
        std::fs::remove_file(&part)
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&part);
        return Err(match e.kind() {
            std::io::ErrorKind::AlreadyExists => Refused::Exists,
            _ => io(e),
        });
    }
    Ok(to)
}

/// The `.jar` files directly in `dir` (gaming mode's list: the Downloads folder), plain files only, newest first.
pub fn jars_in(dir: &Path) -> Vec<(PathBuf, u64)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(PathBuf, u64, std::time::SystemTime)> = read
        .flatten()
        .filter_map(|e| {
            let m = std::fs::symlink_metadata(e.path()).ok()?;
            let name = e.file_name().to_str()?.to_string();
            (m.is_file() && name.to_ascii_lowercase().ends_with(".jar") && !name.starts_with('.'))
                .then(|| {
                    (
                        e.path(),
                        m.len(),
                        m.modified().unwrap_or(std::time::UNIX_EPOCH),
                    )
                })
        })
        .collect();
    out.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    out.into_iter().map(|(p, n, _)| (p, n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modcheck::testjar::zip_stored;

    fn jar(dir: &Path, name: &str, files: &[&str]) -> PathBuf {
        let entries: Vec<(String, Vec<u8>)> = files
            .iter()
            .map(|f| (f.to_string(), b"{}".to_vec()))
            .collect();
        let p = dir.join(name);
        std::fs::write(&p, zip_stored(&entries)).unwrap();
        p
    }

    fn fabric() -> InstanceConfig {
        let mut c = InstanceConfig::new("g", "26.3");
        c.fabric_loader = Some("0.17.2".into());
        c
    }

    #[test]
    fn a_jar_must_be_a_mod_for_the_games_loader() {
        let d = tempfile::tempdir().unwrap();
        let fab = jar(d.path(), "sodium.jar", &["fabric.mod.json", "a.class"]);
        let qui = jar(d.path(), "q.jar", &["quilt.mod.json"]);
        let neo = jar(d.path(), "n.jar", &["META-INF/neoforge.mods.toml"]);
        let forge = jar(d.path(), "f.jar", &["META-INF/mods.toml"]);
        let none = jar(d.path(), "lib.jar", &["a.class"]);
        let text = d.path().join("notes.jar");
        std::fs::write(&text, "not a zip").unwrap();
        let png = jar(d.path(), "pic.png", &["fabric.mod.json"]);

        let f = fabric();
        assert_eq!(check(&fab, &f), Ok(()));
        assert_eq!(check(&qui, &f), Err(Refused::OtherLoader("Quilt")));
        assert_eq!(check(&neo, &f), Err(Refused::OtherLoader("NeoForge")));
        assert_eq!(check(&forge, &f), Err(Refused::OtherLoader("Forge")));
        assert_eq!(check(&none, &f), Err(Refused::NoMod));
        assert_eq!(check(&text, &f), Err(Refused::NotAZip));
        assert_eq!(check(&png, &f), Err(Refused::NotAJar));

        let mut q = fabric();
        q.loader = LoaderKind::Quilt;
        assert_eq!(check(&fab, &q), Ok(()));
        assert_eq!(check(&qui, &q), Ok(()));
        assert_eq!(check(&neo, &q), Err(Refused::OtherLoader("NeoForge")));

        let mut n = InstanceConfig::new("g", "26.3");
        n.neoforge = Some("26.3.0.1".into());
        assert_eq!(check(&neo, &n), Ok(()));
        assert_eq!(check(&forge, &n), Err(Refused::OtherLoader("Forge")));
        assert_eq!(check(&fab, &n), Err(Refused::OtherLoader("Fabric")));
        n.minecraft = "1.20.4".into();
        assert_eq!(check(&forge, &n), Ok(()));
        n.minecraft = "1.20.6".into();
        assert_eq!(check(&forge, &n), Err(Refused::OtherLoader("Forge")));

        let vanilla = InstanceConfig::new("g", "26.3");
        assert_eq!(check(&fab, &vanilla), Err(Refused::Vanilla));
    }

    #[test]
    fn a_forge_game_takes_forge_mods_of_its_era_and_old_fabric_takes_fabrics() {
        let d = tempfile::tempdir().unwrap();
        let modern = jar(d.path(), "jei.jar", &["META-INF/mods.toml", "a.class"]);
        let legacy = jar(d.path(), "old.jar", &["mcmod.info", "a.class"]);
        let bare = jar(d.path(), "bare.jar", &["a.class"]);
        let fab = jar(d.path(), "fab.jar", &["fabric.mod.json"]);
        let neo = jar(d.path(), "n.jar", &["META-INF/neoforge.mods.toml"]);

        let mut f = InstanceConfig::new("g", "1.20.1");
        f.forge = Some("1.20.1-47.4.28".into());
        assert_eq!(check(&modern, &f), Ok(()));
        assert_eq!(check(&legacy, &f), Err(Refused::OtherLoader("Forge")));
        assert_eq!(check(&fab, &f), Err(Refused::OtherLoader("Fabric")));
        assert_eq!(check(&neo, &f), Err(Refused::OtherLoader("NeoForge")));
        f.minecraft = "26.4".into();
        assert_eq!(check(&modern, &f), Ok(()));
        f.minecraft = "1.12.2".into();
        assert_eq!(check(&legacy, &f), Ok(()));
        assert_eq!(check(&modern, &f), Err(Refused::OtherLoader("Forge")));
        assert_eq!(check(&bare, &f), Err(Refused::NoMod));

        for kind in [LoaderKind::LegacyFabric, LoaderKind::Babric] {
            let mut c = InstanceConfig::new("g", "1.8.9");
            c.fabric_loader = Some("0.20.1".into());
            c.loader = kind;
            assert_eq!(check(&fab, &c), Ok(()), "{kind:?}");
            assert_eq!(check(&legacy, &c), Err(Refused::OtherLoader("Forge")));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_no_jar() {
        let d = tempfile::tempdir().unwrap();
        let fab = jar(d.path(), "real.jar", &["fabric.mod.json"]);
        let link = d.path().join("link.jar");
        std::os::unix::fs::symlink(&fab, &link).unwrap();
        assert_eq!(check(&link, &fabric()), Err(Refused::NotAJar));
    }

    #[test]
    fn a_mod_is_copied_never_over_one_there_or_ours() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        let mods = d.path().join("game/mods");
        let fab = jar(&src, "sodium.jar", &["fabric.mod.json"]);
        let to = add(&fab, &mods, &fabric()).unwrap();
        assert_eq!(to, mods.join("sodium.jar"));
        assert_eq!(std::fs::read(&to).unwrap(), std::fs::read(&fab).unwrap());
        assert_eq!(add(&fab, &mods, &fabric()), Err(Refused::Exists));
        // Off counts as there.
        std::fs::rename(&to, mods.join("sodium.jar.disabled")).unwrap();
        assert_eq!(add(&fab, &mods, &fabric()), Err(Refused::Exists));
        let ours = jar(&src, "playergency-pad-9.9.9.jar", &["fabric.mod.json"]);
        assert_eq!(add(&ours, &mods, &fabric()), Err(Refused::Ours));
        // Nothing half-written is left.
        let left: Vec<_> = std::fs::read_dir(&mods).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "{left:?}");
    }

    #[test]
    fn the_downloads_list_has_the_jars_only() {
        let d = tempfile::tempdir().unwrap();
        jar(d.path(), "a.jar", &["fabric.mod.json"]);
        jar(d.path(), "B.JAR", &["fabric.mod.json"]);
        std::fs::write(d.path().join("x.zip"), "z").unwrap();
        std::fs::write(d.path().join(".hidden.jar"), "z").unwrap();
        std::fs::create_dir(d.path().join("dir.jar")).unwrap();
        let mut names: Vec<String> = jars_in(d.path())
            .into_iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["B.JAR", "a.jar"]);
        assert!(jars_in(&d.path().join("none")).is_empty());
    }
}
