//! Copies the running launcher to its fixed place in the data folder, which Steam starts.

use crate::error::{Error, Result};
use crate::fsutil::write_atomic;
use crate::layout::Layout;
use crate::os::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Copies `current` (the running binary) to `layout.bin_path` (temp file + rename, mode 0755)
/// and returns the target. Nothing is written when `current` is the target itself or the
/// target already holds the same bytes; a failed copy leaves the old target in place. A
/// symlink at the target counts as not installed and is replaced by a copy: the copy Steam
/// starts never depends on a file elsewhere (a build in `~/Downloads`), and the link's own
/// target is never changed (its mode, its bytes).
///
/// The updater's install ([`managed`]) is left as it is, whichever copy is newer: its version only goes up, through
/// the signed manifest (or `install.sh`, which writes the record with the program), and a copy run by hand carries
/// neither a signature nor the files and the update state that belong to the program there.
pub fn install_self(layout: &Layout, current: &Path) -> Result<PathBuf> {
    let target = layout.bin_path();
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| Error::Io { path, source }
    };
    let src_meta = fs::metadata(current).map_err(io(current))?;
    // Not followed: only a regular file at the target can be what is installed.
    let target_meta = fs::symlink_metadata(&target)
        .ok()
        .filter(|m| m.file_type().is_file());
    if let Some(t) = &target_meta
        && t.dev() == src_meta.dev()
        && t.ino() == src_meta.ino()
    {
        return Ok(target);
    }
    if target_meta.is_some() && managed(&target) {
        return Ok(target);
    }
    let bytes = fs::read(current).map_err(io(current))?;
    // The installed copy is read only when its size matches, so a new build of another size
    // is copied without reading the old one.
    let same_size = target_meta.is_some_and(|t| t.len() == bytes.len() as u64);
    if same_size && fs::read(&target).is_ok_and(|old| old == bytes) {
        ensure_mode(&target)?;
        return Ok(target);
    }
    // May be the first thing to create the data folder, which holds account.json: 0700 like
    // `Layout::lock`.
    if let Some(dir) = target.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(io(dir))?;
    }
    write_atomic(&target, &bytes, 0o755)?;
    ensure_mode(&target)?;
    Ok(target)
}

/// Whether the installed copy at `target` is the updater's: the install record beside it (`install.toml`,
/// scripts/install.sh) says `kind = "own"`, as `pgl_update::channel::detect` reads it. No record, or one that cannot
/// be read: no.
fn managed(target: &Path) -> bool {
    fs::read_to_string(target.with_file_name("install.toml"))
        .ok()
        .and_then(|t| t.parse::<toml::Table>().ok())
        .is_some_and(|t| t.get("kind").and_then(|k| k.as_str()) == Some("own"))
}

/// Windows: no mode bits; the copy inherits the data folder's ACL (`crate::os`).
#[cfg(windows)]
fn ensure_mode(_target: &Path) -> Result<()> {
    Ok(())
}

/// 0755 regardless of the umask the temp file was created under.
#[cfg(unix)]
fn ensure_mode(target: &Path) -> Result<()> {
    let mode = fs::metadata(target)
        .map_err(|source| Error::Io {
            path: target.to_path_buf(),
            source,
        })?
        .permissions()
        .mode();
    if mode & 0o777 == 0o755 {
        return Ok(());
    }
    fs::set_permissions(target, fs::Permissions::from_mode(0o755)).map_err(|source| Error::Io {
        path: target.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::fs::PermissionsExt;
    use std::fs;

    #[test]
    fn install_self_copies_once_with_0755() {
        let t = tempfile::tempdir().expect("tmp");
        let layout = Layout::new(t.path().join("data"));
        let src = t.path().join("download").join("playergency-launcher");
        fs::create_dir_all(src.parent().expect("p")).expect("mkdir");
        fs::write(&src, b"binary v1").expect("w");
        let target = install_self(&layout, &src).expect("install");
        assert_eq!(target, layout.bin_path());
        assert_eq!(fs::read(&target).expect("r"), b"binary v1");
        crate::testing::assert_mode(&target, 0o755);
        // The data folder holds account.json: created 0700, like `Layout::lock` does.
        for d in [layout.root().to_path_buf(), layout.root().join("bin")] {
            crate::testing::assert_mode(&d, 0o700);
        }
        // Same bytes again: not rewritten.
        let ino = crate::testing::file_id(&target);
        install_self(&layout, &src).expect("again");
        assert_eq!(crate::testing::file_id(&target), ino);
        // Started from the target itself: nothing to do.
        assert_eq!(install_self(&layout, &target).expect("self"), target);
        assert_eq!(crate::testing::file_id(&target), ino);
        // A new build of the same size replaces it (sizes match, so bytes are compared).
        fs::write(&src, b"binary v2").expect("w");
        install_self(&layout, &src).expect("update");
        assert_eq!(fs::read(&target).expect("r"), b"binary v2");
        crate::testing::assert_mode(&target, 0o755);
        // A new build of another size replaces it too.
        fs::write(&src, b"binary v3, longer").expect("w");
        install_self(&layout, &src).expect("update");
        assert_eq!(fs::read(&target).expect("r"), b"binary v3, longer");
        // A missing source is an error, and the installed copy stays.
        assert!(install_self(&layout, &t.path().join("gone")).is_err());
        assert_eq!(fs::read(&target).expect("r"), b"binary v3, longer");
    }

    /// The updater's install (`install.toml` says `own`) is never written over by a copy run by hand, older or newer;
    /// it is still the copy Steam starts. Where there is no such install, or its program is gone, the copy goes in.
    #[test]
    fn the_updaters_install_is_never_written_over() {
        let t = tempfile::tempdir().expect("tmp");
        let layout = Layout::new(t.path().join("data"));
        let target = layout.bin_path();
        let src = t.path().join("download").join("playergency-launcher");
        fs::create_dir_all(src.parent().expect("p")).expect("mkdir");
        fs::write(&src, b"1.0.0, run by hand").expect("w");
        fs::create_dir_all(target.parent().expect("p")).expect("mkdir");
        fs::write(&target, b"1.0.1, the updater's").expect("w");
        let record = target.with_file_name("install.toml");
        fs::write(
            &record,
            "kind = \"own\"\nchannel = \"stable\"\ninstalled = \"1.0.1\"\n",
        )
        .expect("w");
        assert_eq!(install_self(&layout, &src).expect("kept"), target);
        assert_eq!(fs::read(&target).expect("r"), b"1.0.1, the updater's");
        // Its program gone (deleted by hand): put back, so Steam's entry starts something.
        fs::remove_file(&target).expect("rm");
        install_self(&layout, &src).expect("install");
        assert_eq!(fs::read(&target).expect("r"), b"1.0.0, run by hand");
        // No record of ours (the first install, a developer's build): a new build replaces the old one.
        for text in ["", "kind = \"package\"\n", "not toml ["] {
            fs::write(&record, text).expect("w");
            fs::write(&target, b"old").expect("w");
            install_self(&layout, &src).expect("install");
            assert_eq!(
                fs::read(&target).expect("r"),
                b"1.0.0, run by hand",
                "{text}"
            );
        }
    }

    #[cfg(unix)]
    /// A symlink at the target is replaced by a copy, whatever it points at: the running
    /// binary, a file with the same bytes (whose mode stays as it was) or nothing.
    #[test]
    fn a_symlink_at_the_target_is_replaced() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().expect("tmp");
        let layout = Layout::new(t.path().join("data"));
        let target = layout.bin_path();
        fs::create_dir_all(target.parent().expect("p")).expect("mkdir");
        let src = t.path().join("Downloads").join("playergency-launcher");
        fs::create_dir_all(src.parent().expect("p")).expect("mkdir");
        fs::write(&src, b"binary").expect("w");
        fs::set_permissions(&src, fs::Permissions::from_mode(0o700)).expect("chmod");
        let other = t.path().join("other");
        fs::write(&other, b"binary").expect("w");
        fs::set_permissions(&other, fs::Permissions::from_mode(0o600)).expect("chmod");
        for points_at in [src.clone(), other.clone(), t.path().join("gone")] {
            let _ = fs::remove_file(&target);
            symlink(&points_at, &target).expect("link");
            install_self(&layout, &src).expect("install");
            let meta = fs::symlink_metadata(&target).expect("m");
            assert!(meta.file_type().is_file(), "{}", points_at.display());
            crate::testing::assert_mode(&target, 0o755);
            assert_eq!(fs::read(&target).expect("r"), b"binary");
        }
        // The files the links pointed at are as they were.
        crate::testing::assert_mode(&src, 0o700);
        crate::testing::assert_mode(&other, 0o600);
        assert_eq!(fs::read(&other).expect("r"), b"binary");
    }
}
