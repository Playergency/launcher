//! Unpacking a version's natives jars (LWJGL 2, JInput, the old LWJGL 3 classifiers) into
//! `versions/<base id>/natives/`, as Mojang's launcher does for every version with `natives` libraries.
//!
//! The jars are downloaded and hash-checked by the install like every library. The folder is built beside its
//! place and renamed in whole; a marker inside names the jars' hashes, so an unchanged set is never unpacked
//! again. Entry names are paths inside the folder (`safe_join`): an entry leaving it fails the step.

use crate::{
    download::Hash,
    error::{Error, Result},
    layout::{Layout, safe_join},
    mojang::resolve::ResolvedVersion,
};
use std::path::{Path, PathBuf};

/// Inside the natives folder: the hashes of the jars it was unpacked from, one per line.
const MARKER: &str = ".pgl-natives";
/// The largest file unpacked from a natives jar (LWJGL 2's biggest is about 1 MiB).
const MAX_FILE: usize = 64 << 20;

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The natives folder of `v` (`versions/<natives_dir>`), `None` when it has nothing to unpack.
pub fn dir(layout: &Layout, v: &ResolvedVersion) -> Result<Option<PathBuf>> {
    match &v.natives_dir {
        Some(rel) if !v.natives.is_empty() => Ok(Some(safe_join(&layout.versions(), rel)?)),
        _ => Ok(None),
    }
}

fn marker_text(v: &ResolvedVersion) -> String {
    v.natives
        .iter()
        .map(|n| match &n.file.hash {
            Some(Hash::Sha1(h) | Hash::Sha256(h) | Hash::Sha512(h) | Hash::Md5(h)) => {
                format!("{h}\n")
            }
            None => format!("{}\n", n.file.rel_path),
        })
        .collect()
}

/// Whether the natives folder of `v` is complete for its jars (nothing to unpack counts as complete).
pub fn ready(layout: &Layout, v: &ResolvedVersion) -> Result<bool> {
    let Some(d) = dir(layout, v)? else {
        return Ok(true);
    };
    Ok(std::fs::read_to_string(d.join(MARKER)).is_ok_and(|m| m == marker_text(v)))
}

/// Unpacks every natives jar of `v` (already downloaded and checked) into its natives folder, leaving out the
/// entries under its `exclude` prefixes and folders; does nothing when the folder is [`ready`].
pub fn unpack(layout: &Layout, v: &ResolvedVersion) -> Result<()> {
    let Some(target) = dir(layout, v)? else {
        return Ok(());
    };
    if ready(layout, v)? {
        return Ok(());
    }
    let parent = target
        .parent()
        .ok_or_else(|| Error::BadData("natives folder has no parent".into()))?;
    std::fs::create_dir_all(parent).map_err(io_err(parent))?;
    let staging = parent.join(format!(".natives.pgl-part-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let built = build(layout, v, &staging);
    if let Err(e) = built {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&staging, &target).map_err(io_err(&target))
}

fn build(layout: &Layout, v: &ResolvedVersion, staging: &Path) -> Result<()> {
    std::fs::create_dir_all(staging).map_err(io_err(staging))?;
    for n in &v.natives {
        let jar = safe_join(&layout.libraries(), &n.file.rel_path)?;
        let mut f = std::fs::File::open(&jar).map_err(io_err(&jar))?;
        let bad = || {
            Error::BadData(format!(
                "natives jar {} is not a readable zip",
                n.file.rel_path
            ))
        };
        let entries = crate::pad::zip_entries(&mut f)
            .map_err(io_err(&jar))?
            .ok_or_else(bad)?;
        for e in &entries {
            let name = String::from_utf8_lossy(&e.name).into_owned();
            if name.ends_with('/') || n.exclude.iter().any(|x| name.starts_with(x.as_str())) {
                continue;
            }
            let to = safe_join(staging, &name)?;
            let body = crate::pad::zip_read(&mut f, e, MAX_FILE)
                .map_err(io_err(&jar))?
                .ok_or_else(bad)?;
            if let Some(p) = to.parent() {
                std::fs::create_dir_all(p).map_err(io_err(p))?;
            }
            std::fs::write(&to, body).map_err(io_err(&to))?;
        }
    }
    let m = staging.join(MARKER);
    std::fs::write(&m, marker_text(v)).map_err(io_err(&m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modcheck::testjar::zip_stored;
    use crate::mojang::resolve::{LibraryFile, NativeJar};

    fn version(natives: Vec<NativeJar>) -> ResolvedVersion {
        let v: crate::mojang::version::VersionJson =
            serde_json::from_slice(include_bytes!("../tests/fixtures/b1.7.3.json")).unwrap();
        let mut r = crate::mojang::resolve::resolve(
            &v,
            None,
            &crate::mojang::rules::Env::host(Default::default()),
        )
        .unwrap();
        r.natives = natives;
        r
    }

    fn jar(layout: &Layout, rel: &str, entries: &[(&str, &[u8])]) -> NativeJar {
        let p = layout.libraries().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let e: Vec<(String, Vec<u8>)> = entries
            .iter()
            .map(|(n, b)| ((*n).to_string(), b.to_vec()))
            .collect();
        std::fs::write(&p, zip_stored(&e)).unwrap();
        NativeJar {
            file: LibraryFile {
                rel_path: rel.into(),
                url: String::new(),
                hash: Some(Hash::Sha1(format!("{:0>40}", rel.len()))),
                size: None,
            },
            exclude: vec!["META-INF/".into()],
        }
    }

    /// LWJGL 2's shape: the libraries at the jar's root, `META-INF/` left out; the second run changes nothing;
    /// another jar set unpacks again.
    #[test]
    fn natives_unpack_once_without_meta_inf() {
        let t = tempfile::tempdir().unwrap();
        let layout = Layout::new(t.path());
        let a = jar(
            &layout,
            "org/lwjgl/lwjgl-platform-natives-linux.jar",
            &[
                ("META-INF/MANIFEST.MF", b"m"),
                ("liblwjgl64.so", b"elf64"),
                ("libopenal64.so", b"al"),
            ],
        );
        let b = jar(
            &layout,
            "jinput-natives-linux.jar",
            &[("libjinput-linux64.so", b"ji")],
        );
        let v = version(vec![a.clone(), b]);
        assert!(!ready(&layout, &v).unwrap());
        unpack(&layout, &v).unwrap();
        let d = layout.versions().join("b1.7.3/natives");
        assert_eq!(std::fs::read(d.join("liblwjgl64.so")).unwrap(), b"elf64");
        assert_eq!(
            std::fs::read(d.join("libjinput-linux64.so")).unwrap(),
            b"ji"
        );
        assert!(!d.join("META-INF").exists());
        assert!(ready(&layout, &v).unwrap());
        std::fs::write(d.join("liblwjgl64.so"), b"touched").unwrap();
        unpack(&layout, &v).unwrap();
        assert_eq!(std::fs::read(d.join("liblwjgl64.so")).unwrap(), b"touched");
        // One jar less: unpacked again, the other jar's file gone.
        let v = version(vec![a]);
        unpack(&layout, &v).unwrap();
        assert!(!d.join("libjinput-linux64.so").exists());
        assert_eq!(std::fs::read(d.join("liblwjgl64.so")).unwrap(), b"elf64");
    }

    /// An entry leaving the folder fails the step and leaves nothing behind (no half folder, nothing outside).
    #[test]
    fn a_natives_entry_leaving_the_folder_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let layout = Layout::new(t.path());
        let a = jar(&layout, "evil.jar", &[("../../../escaped.so", b"x")]);
        let v = version(vec![a]);
        assert!(unpack(&layout, &v).is_err());
        assert!(!t.path().join("escaped.so").exists());
        assert!(!layout.versions().join("b1.7.3/natives").exists());
        let left: Vec<_> = std::fs::read_dir(layout.versions().join("b1.7.3"))
            .unwrap()
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }
}
