//! Files a pack lists that the launcher may not download itself: a CurseForge mod whose author turned app downloads
//! off (the API gives no `downloadUrl`), an ATLauncher mod marked `browser` or `direct`. The player opens the file's
//! page, downloads it in a browser, and the launcher picks it up from the Downloads folder: by its published hash
//! only (a name proves nothing), never a half-downloaded file. No URL is ever built for such a file (CurseForge's
//! rule, Prism Launcher's "blocked mods" dialog does the same).

use crate::download::Hash;
use std::fs;
use std::path::{Path, PathBuf};

/// One file the player fetches by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualFile {
    /// What it is („Entity Culling”).
    pub name: String,
    /// Its file name as the source publishes it (`entityculling-fabric-1.12.2-mc26.3.jar`).
    pub file_name: String,
    /// Its path in the game folder (`mods/…`).
    pub path: String,
    pub hash: Hash,
    pub size: Option<u64>,
    /// The page the player downloads it from (the source's own page of that file).
    pub page: String,
    /// The project on its source, when known (a switched-off mod keeps off across versions).
    pub project: Option<String>,
}

/// The largest folder scanned (entries): a Downloads folder with more is read only this far.
const SCAN_MAX: usize = 5000;

/// Endings of files a browser is still writing.
const PARTIAL: [&str; 5] = [".part", ".crdownload", ".download", ".tmp", ".partial"];

/// Where each of `files` is in `dirs` (each folder read once, not its subfolders): the file whose size (when known)
/// and hash match, the one of the same name looked at first. `None` for a file not there yet.
pub fn find(files: &[ManualFile], dirs: &[PathBuf]) -> Vec<Option<PathBuf>> {
    let mut found: Vec<Option<PathBuf>> = vec![None; files.len()];
    for dir in dirs {
        let Ok(rd) = fs::read_dir(dir) else { continue };
        let mut entries: Vec<(PathBuf, u64)> = Vec::new();
        for e in rd.flatten().take(SCAN_MAX) {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if PARTIAL.iter().any(|p| name.ends_with(p)) || name.starts_with('.') {
                continue;
            }
            // Regular files only, never through a link.
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_file() {
                entries.push((path, meta.len()));
            }
        }
        for (i, f) in files.iter().enumerate() {
            if found[i].is_some() {
                continue;
            }
            let fits = |(p, len): &&(PathBuf, u64)| f.size.is_none_or(|s| s == *len) && is_it(f, p);
            let same_name = entries
                .iter()
                .filter(|(p, _)| p.file_name().is_some_and(|n| *n == *f.file_name))
                .find(fits);
            found[i] = same_name
                .or_else(|| entries.iter().find(fits))
                .map(|(p, _)| p.clone());
        }
    }
    found
}

fn is_it(f: &ManualFile, path: &Path) -> bool {
    f.hash.matches_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, body: &[u8]) -> ManualFile {
        ManualFile {
            name: name.into(),
            file_name: format!("{name}.jar"),
            path: format!("mods/{name}.jar"),
            hash: Hash::Sha1(Hash::Sha1(String::new()).digest(body)),
            size: Some(body.len() as u64),
            page: "https://www.curseforge.com/minecraft/mc-mods/x/download/1".into(),
            project: None,
        }
    }

    #[test]
    fn files_are_found_by_hash_never_by_name_alone_and_never_half_downloaded() {
        let d = tempfile::tempdir().unwrap();
        let a = file("a", b"the real a");
        let b = file("b", b"the real b");
        let c = file("c", b"the real c");
        // a: right name, wrong bytes; the real one under another name (a browser's "a (1).jar").
        fs::write(d.path().join("a.jar"), b"not a").unwrap();
        fs::write(d.path().join("a (1).jar"), b"the real a").unwrap();
        // b: still downloading.
        fs::write(d.path().join("b.jar.part"), b"the real b").unwrap();
        // c: there.
        fs::write(d.path().join("c.jar"), b"the real c").unwrap();
        let got = find(&[a, b, c], &[d.path().to_path_buf()]);
        assert_eq!(
            got[0].as_deref(),
            Some(d.path().join("a (1).jar").as_path())
        );
        assert_eq!(got[1], None);
        assert_eq!(got[2].as_deref(), Some(d.path().join("c.jar").as_path()));
    }

    #[test]
    fn md5_files_are_found_too() {
        let d = tempfile::tempdir().unwrap();
        let mut f = file("m", b"md5 body");
        f.hash = Hash::Md5(Hash::Md5(String::new()).digest(b"md5 body"));
        fs::write(d.path().join("whatever.jar"), b"md5 body").unwrap();
        assert!(find(&[f], &[d.path().to_path_buf()])[0].is_some());
    }
}
