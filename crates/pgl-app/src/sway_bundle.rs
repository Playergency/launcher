//! The installed binary's own sway (stage 4b): SteamOS and Bazzite have gamescope but no
//! sway, and their system is read-only. The release build embeds `scripts/sway-bundle.sh`'s tar (sway, swaymsg and
//! the few libraries bookworm's glibc-2.36 image had too old, RPATH `$ORIGIN`); an own install unpacks it once per
//! content into `<data>/bin/split-<sha12>/` (temp folder, then rename) and split screen runs that sway. The Flatpak
//! has its own (`/app/bin`), the AUR package the system's; a build without the bundle (dev, rig) finds none.

use sha2::Digest;
use std::path::{Path, PathBuf};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/sway_bundle.rs"));
}

/// The folder the bundle unpacks to under `bin_dir`, named by its content.
pub fn target_dir(bin_dir: &Path, bundle: &[u8]) -> PathBuf {
    let sum = hex::encode(sha2::Sha256::digest(bundle));
    bin_dir.join(format!("split-{}", &sum[..12]))
}

/// One entry of a ustar archive: (path, kind, mode, data or link target).
struct Entry<'a> {
    path: String,
    kind: u8,
    mode: u32,
    data: &'a [u8],
    link: String,
}

fn field(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn octal(b: &[u8]) -> Option<u64> {
    let t = field(b);
    u64::from_str_radix(t.trim(), 8).ok()
}

/// The entries of a ustar archive (regular files, folders, symlinks), refusing anything else.
fn entries(tar: &[u8]) -> Result<Vec<Entry<'_>>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 512 <= tar.len() {
        let h = &tar[at..at + 512];
        if h.iter().all(|&c| c == 0) {
            break;
        }
        let size = usize::try_from(octal(&h[124..136]).ok_or("tar: bad size")?)
            .map_err(|e| e.to_string())?;
        let mode = u32::try_from(octal(&h[100..108]).unwrap_or(0o644) & 0o777).unwrap_or(0o644);
        let (name, prefix) = (field(&h[0..100]), field(&h[345..500]));
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let start = at + 512;
        let data = tar.get(start..start + size).ok_or("tar: truncated")?;
        out.push(Entry {
            path,
            kind: h[156],
            mode,
            data,
            link: field(&h[157..257]),
        });
        at = start + size.div_ceil(512) * 512;
    }
    Ok(out)
}

/// A relative path inside the bundle's top folder `pgl-sway/`, without `..` or absolute parts.
fn inner(path: &str) -> Option<PathBuf> {
    let rest = path.trim_end_matches('/').strip_prefix("pgl-sway")?;
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let p = Path::new(rest);
    p.components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
        .then(|| p.to_path_buf())
}

/// Unpacks `tar` into `dir` (through `<dir>.tmp`, renamed into place). Links may only point inside the bundle.
pub fn unpack(tar: &[u8], dir: &Path) -> Result<(), String> {
    use pgl_core::os::fs::PermissionsExt;
    let tmp = dir.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    let io = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(&tmp).map_err(io)?;
    for e in entries(tar)? {
        let Some(rel) = inner(&e.path) else {
            if e.path.trim_end_matches('/') == "pgl-sway" {
                continue;
            }
            return Err(format!("bundle: {} is outside pgl-sway/", e.path));
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let to = tmp.join(&rel);
        match e.kind {
            b'5' => std::fs::create_dir_all(&to).map_err(io)?,
            b'0' | 0 => {
                if let Some(p) = to.parent() {
                    std::fs::create_dir_all(p).map_err(io)?;
                }
                std::fs::write(&to, e.data).map_err(io)?;
                std::fs::set_permissions(&to, std::fs::Permissions::from_mode(e.mode))
                    .map_err(io)?;
            }
            b'2' => {
                if e.link.contains('/') || e.link.contains("..") {
                    return Err(format!(
                        "bundle: link {} -> {} leaves its folder",
                        e.path, e.link
                    ));
                }
                if let Some(p) = to.parent() {
                    std::fs::create_dir_all(p).map_err(io)?;
                }
                std::os::unix::fs::symlink(&e.link, &to).map_err(io)?;
            }
            k => return Err(format!("bundle: {} has entry type {k}", e.path)),
        }
    }
    if !tmp.join("bin/sway").is_file() {
        return Err("bundle: no bin/sway".into());
    }
    let _ = std::fs::remove_dir_all(dir);
    std::fs::rename(&tmp, dir).map_err(io)
}

/// The embedded sway, unpacked for this own install when needed; `None` when this build has none, or for a
/// Flatpak or package install (theirs comes from /app or the system). Older `split-*` folders are removed.
pub fn ensure(layout: &pgl_core::Layout) -> Option<Result<PathBuf, String>> {
    let bundle = embedded::BUNDLE?;
    let exe = std::env::current_exe().ok()?;
    if pgl_core::host::in_flatpak() || exe.starts_with("/usr") {
        return None;
    }
    let bin = layout.bin_path().parent()?.to_path_buf();
    let dir = target_dir(&bin, bundle);
    if dir.join("bin/sway").is_file() {
        return Some(Ok(dir));
    }
    let made = unpack(bundle, &dir).map(|()| dir.clone());
    if made.is_ok() {
        for e in std::fs::read_dir(&bin).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("split-") && e.path() != dir {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(name: &str, kind: u8, size: usize, link: &str) -> Vec<u8> {
        let mut h = vec![0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..107].copy_from_slice(b"0000755");
        h[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
        h[156] = kind;
        h[157..157 + link.len()].copy_from_slice(link.as_bytes());
        h
    }

    fn tar(items: &[(&str, u8, &[u8], &str)]) -> Vec<u8> {
        let mut t = Vec::new();
        for (n, k, d, l) in items {
            t.extend(header(n, *k, d.len(), l));
            t.extend_from_slice(d);
            t.resize(t.len().div_ceil(512) * 512, 0);
        }
        t.extend(vec![0u8; 1024]);
        t
    }

    #[test]
    fn unpacks_the_bundle_and_refuses_escapes() {
        let tmp = tempfile::tempdir().unwrap();
        let good = tar(&[
            ("pgl-sway/", b'5', b"", ""),
            ("pgl-sway/bin/sway", b'0', b"ELF", ""),
            ("pgl-sway/lib/libx.so.1.2", b'0', b"lib", ""),
            ("pgl-sway/lib/libx.so.1", b'2', b"", "libx.so.1.2"),
        ]);
        let dir = target_dir(tmp.path(), &good);
        unpack(&good, &dir).unwrap();
        assert_eq!(std::fs::read(dir.join("bin/sway")).unwrap(), b"ELF");
        assert_eq!(std::fs::read(dir.join("lib/libx.so.1")).unwrap(), b"lib");
        assert!(!dir.with_extension("tmp").exists());
        for bad in [
            tar(&[("pgl-sway/../evil", b'0', b"x", "")]),
            tar(&[("etc/passwd", b'0', b"x", "")]),
            tar(&[
                ("pgl-sway/bin/sway", b'0', b"x", ""),
                ("pgl-sway/l", b'2', b"", "/etc/passwd"),
            ]),
            tar(&[("pgl-sway/lib/x", b'0', b"x", "")]),
        ] {
            assert!(unpack(&bad, &tmp.path().join("b")).is_err());
        }
    }
}
