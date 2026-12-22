//! The whole content of an instance as it was before a batch of changes (an install, an update, a pack, a fix):
//! everything under `mods/`, `shaderpacks/` and `resourcepacks/` (folders such as an unzipped pack, symlinks as
//! symlinks, dotfiles), the record and `.pgl-previous/`, kept in `<instance>/.pgl-snapshot/` as hard links (the
//! launcher never writes a jar in place: a change renames or moves, so the links keep the old files; a copy where
//! links do not work). „Przywróć stan sprzed aktualizacji” puts it back.
//!
//! - **Untested until proven:** until a game has reached its window on the set made after it, the snapshot is
//!   "untested" and a failed first start offers it ("if it breaks after an update, propose a
//!   fix"). While it is untested a later change (a second update, the pre-flight's Disable fix) keeps it: it is the
//!   last state known to work, and a new snapshot would hold the broken one. Only a tested snapshot is replaced.
//! - **Restore deletes nothing:** every folder is rebuilt beside the live one first, then all are swapped by
//!   renames (rolled back if one fails), the record written, and each replaced folder kept as
//!   `<folder>.pgl-old-<seconds>` beside it (a file added after the snapshot is there, never gone). A restore run
//!   again after a crash finds the old trees where they were.
//! - `.pgl-previous/` files the snapshot's record names are put back when missing (a later change removes an
//!   item's earlier previous file).
//! - A snapshot that cannot be taken removes the one before it: it would bring back a state older than the change.
//! - **A pack's update has its own way back** ([`before_update`]): when it fails, exactly what it did is undone. With an
//!   untested snapshot kept, that is a copy of its own ([`UNDO_DIR`]) beside it, never the snapshot, which is older
//!   (what the player added since would go with a failed update) and stays his.
//! - **The game's versions with it:** a change that also moves the game to another Minecraft version (a modpack's
//!   update across versions) notes the game's versions as they were in the snapshot ([`keep_game`], `game.json`):
//!   the content it holds runs on those only, so whoever restores it puts them back too ([`game_was`]). The first
//!   note of a snapshot stays (the state before the first of the changes); it goes with the snapshot.

use super::{
    Kind, Target,
    content::{PREVIOUS_DIR, RECORD_FILE},
};
use crate::{
    error::{Error, Result},
    fsutil::write_atomic,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const SNAPSHOT_DIR: &str = ".pgl-snapshot";
/// The content right before a pack's update, only while it runs and only beside an untested snapshot ([`before_update`]).
const UNDO_DIR: &str = ".pgl-update-undo";
const INFO: &str = "snapshot.json";
/// `.pgl-previous/` inside the snapshot.
const PREVIOUS: &str = "previous";
/// What a download stages in a content folder (`ops::stage`): never part of a snapshot.
const STAGING: &str = ".pgl-staging.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    /// Seconds since the Unix epoch.
    pub made: u64,
    /// What came after it (`install`, `update`, `pack`, `fix`).
    pub reason: String,
    /// A game reached its window on the set made after it.
    pub tested: bool,
}

/// `game.json` inside the snapshot.
const GAME: &str = "game.json";

/// The game's versions the snapshot's content ran on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameWas {
    pub minecraft: String,
    #[serde(default)]
    pub loader: crate::instance::LoaderKind,
    #[serde(default)]
    pub fabric_loader: Option<String>,
    #[serde(default)]
    pub neoforge: Option<String>,
    #[serde(default)]
    pub forge: Option<String>,
}

/// The pack's record (`pgl-modpack.json`: which version of which pack the content is) inside the snapshot.
const PACK: &str = "pgl-modpack.json";

/// Notes in the snapshot of the instance whose folder is `dir` the versions its content ran on, and the pack's
/// record of that content, before a change that moves the game to others. Nothing without a snapshot, and a note
/// already there stays.
pub fn keep_game(dir: &Path, was: &GameWas) -> Result<()> {
    let at = dir.join(SNAPSHOT_DIR).join(GAME);
    if info_in(dir).is_none() || at.exists() {
        return Ok(());
    }
    let record = dir.join(super::mrpack::INSTALLED_FILE);
    if record.is_file() {
        let dest = dir.join(SNAPSHOT_DIR).join(PACK);
        fs::copy(&record, &dest).map_err(io(&dest))?;
    }
    let body = serde_json::to_vec_pretty(was).map_err(|source| Error::Parse {
        what: GAME.into(),
        source,
    })?;
    write_atomic(&at, &body, 0o644)
}

/// Puts the pack's record noted with the game's versions ([`keep_game`]) back: after a restore the game is that
/// version of its pack again (and is offered the newer one again). Nothing when none was noted.
pub fn restore_pack_record(dir: &Path) -> Result<()> {
    match fs::read(dir.join(SNAPSHOT_DIR).join(PACK)) {
        Ok(bytes) => write_atomic(&dir.join(super::mrpack::INSTALLED_FILE), &bytes, 0o644),
        Err(_) => Ok(()),
    }
}

/// Removes the live `.pgl-previous/` of the instance whose folder is `dir`: after a move to another Minecraft the
/// files it holds are the old version's („Przywróć poprzednią” would put one into the moved game). The snapshot
/// keeps its own copy, which a restore puts back.
pub fn drop_previous(dir: &Path) {
    clear(&dir.join(PREVIOUS_DIR));
}

/// The versions the kept snapshot's content ran on, when a change after it moved the game ([`keep_game`]).
pub fn game_was(dir: &Path) -> Option<GameWas> {
    info_in(dir)?;
    serde_json::from_slice(&fs::read(dir.join(SNAPSHOT_DIR).join(GAME)).ok()?).ok()
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Removes a staging path of ours, a folder or a file.
fn clear(path: &Path) {
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

/// Puts one entry of a tree at `dest`: a symlink as a symlink (never followed), a folder recursively, a file as a
/// hard link (else a copy).
fn put(src: &Path, dest: &Path) -> Result<()> {
    let ty = fs::symlink_metadata(src).map_err(io(src))?.file_type();
    if ty.is_symlink() {
        let to = fs::read_link(src).map_err(io(src))?;
        crate::os::fs::symlink(&to, dest).map_err(io(dest))
    } else if ty.is_dir() {
        mirror(src, dest)
    } else if ty.is_file() {
        if fs::hard_link(src, dest).is_err() {
            fs::copy(src, dest).map_err(io(dest))?;
        }
        Ok(())
    } else {
        // A socket or a fifo has no place in a content folder.
        Ok(())
    }
}

/// Makes the new folder `to` a copy of the tree `from` (nothing when `from` is missing), downloads being staged
/// left out.
fn mirror(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).map_err(io(to))?;
    let rd = match fs::read_dir(from) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io(from)(e)),
    };
    for e in rd {
        let e = e.map_err(io(from))?;
        let name = e.file_name();
        if name.to_string_lossy().starts_with(STAGING) {
            continue;
        }
        put(&e.path(), &to.join(&name))?;
    }
    Ok(())
}

/// Takes the snapshot of `target` before a batch. An untested one is kept as it is (the state before the first
/// of the changes since a game last ran); a tested one is replaced. When the new one cannot be made the old one
/// goes too.
pub fn take(target: &Target, reason: &str) -> Result<()> {
    let dir = target.dir.join(SNAPSHOT_DIR);
    if info(target).is_some_and(|i| !i.tested) {
        return Ok(());
    }
    let tmp = target.dir.join(".pgl-snapshot.new");
    clear(&tmp);
    let made = build(target, &tmp, reason);
    if made.is_err() {
        clear(&tmp);
        clear(&dir);
        return made;
    }
    let old = target.dir.join(".pgl-snapshot.old");
    clear(&old);
    if dir.exists() {
        fs::rename(&dir, &old).map_err(io(&dir))?;
    }
    let swapped = fs::rename(&tmp, &dir).map_err(io(&dir));
    clear(&old);
    swapped
}

/// The content as it was right before a pack's update ([`before_update`]).
#[derive(Debug)]
#[must_use = "an update ends with `done` or `roll_back`"]
pub struct Undo {
    dir: PathBuf,
    /// `dir` is the update's own ([`UNDO_DIR`]), not the snapshot it took.
    own: bool,
}

/// The way back of a pack's update that is about to start: the snapshot taken now ([`take`]) or, where an untested one
/// must stay, a copy beside it. An error: there is no way back, the update must not start.
pub fn before_update(target: &Target, reason: &str) -> Result<Undo> {
    let undo = target.dir.join(UNDO_DIR);
    // Left by a launcher killed in an update.
    clear(&undo);
    if info(target).is_none_or(|i| i.tested) {
        take(target, reason)?;
        return Ok(Undo {
            dir: target.dir.join(SNAPSHOT_DIR),
            own: false,
        });
    }
    if let Err(e) = build(target, &undo, reason) {
        clear(&undo);
        return Err(e);
    }
    Ok(Undo {
        dir: undo,
        own: true,
    })
}

impl Undo {
    /// The update went in.
    pub fn done(self) {
        if self.own {
            clear(&self.dir);
        }
    }

    /// The update failed: the content as it was before it (as [`restore`] puts a snapshot back). The player's own
    /// untested snapshot stays as it was, untested.
    pub fn roll_back(self, target: &Target) -> Result<()> {
        restore_from(target, &self.dir)?;
        if self.own {
            clear(&self.dir);
        } else {
            mark_tested(&target.dir);
        }
        Ok(())
    }
}

fn build(target: &Target, tmp: &Path, reason: &str) -> Result<()> {
    for kind in Kind::ALL {
        mirror(&target.folder(kind), &tmp.join(kind.folder()))?;
    }
    mirror(&target.dir.join(PREVIOUS_DIR), &tmp.join(PREVIOUS))?;
    let record = target.record_path();
    if record.is_file() {
        let dest = tmp.join(RECORD_FILE);
        fs::copy(&record, &dest).map_err(io(&dest))?;
    }
    let info = SnapshotInfo {
        made: now(),
        reason: reason.into(),
        tested: false,
    };
    let body = serde_json::to_vec_pretty(&info).map_err(|source| Error::Parse {
        what: INFO.into(),
        source,
    })?;
    write_atomic(&tmp.join(INFO), &body, 0o644)
}

/// The snapshot of the instance whose folder (beside the record) is `dir`.
pub fn info_in(dir: &Path) -> Option<SnapshotInfo> {
    serde_json::from_slice(&fs::read(dir.join(SNAPSHOT_DIR).join(INFO)).ok()?).ok()
}

pub fn info(target: &Target) -> Option<SnapshotInfo> {
    info_in(&target.dir)
}

/// A game reached its window on the set after the snapshot: no failed start is offered it any more, and the next
/// change replaces it.
pub fn mark_tested(dir: &Path) {
    if let Some(mut i) = info_in(dir).filter(|i| !i.tested) {
        i.tested = true;
        if let Ok(body) = serde_json::to_vec_pretty(&i) {
            let _ = write_atomic(&dir.join(SNAPSHOT_DIR).join(INFO), &body, 0o644);
        }
    }
}

/// A name beside `live` no other folder has: `<folder>.pgl-old-<seconds>`, `-2`, `-3`… after it.
fn old_name(live: &Path) -> PathBuf {
    let base = format!(
        "{}.pgl-old-{}",
        live.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        now()
    );
    let mut p = live.with_file_name(&base);
    let mut n = 2;
    while fs::symlink_metadata(&p).is_ok() {
        p = live.with_file_name(format!("{base}-{n}"));
        n += 1;
    }
    p
}

/// One folder swapped: where the live one went (`None`: there was none).
struct Swapped {
    live: PathBuf,
    staged: PathBuf,
    old: Option<PathBuf>,
}

/// Undoes swaps, the last first: the restored folder back to its staging name, the old one back in place.
fn roll_back(done: &[Swapped]) {
    for s in done.iter().rev() {
        let _ = fs::rename(&s.live, &s.staged);
        if let Some(old) = &s.old {
            let _ = fs::rename(old, &s.live);
        }
    }
}

/// Puts the snapshot back: every content folder rebuilt from it beside the live one, then all swapped in by
/// renames and the record written (a failure on the way undoes the swaps); the replaced folders stay as
/// `<folder>.pgl-old-<seconds>`. The snapshot stays (tested: what it holds ran before).
pub fn restore(target: &Target) -> Result<()> {
    let dir = target.dir.join(SNAPSHOT_DIR);
    if info(target).is_none() {
        return Err(Error::Config("no snapshot of the content is kept".into()));
    }
    restore_from(target, &dir)?;
    mark_tested(&target.dir);
    Ok(())
}

/// [`restore`] from the kept content in `dir`.
fn restore_from(target: &Target, dir: &Path) -> Result<()> {
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    for kind in Kind::ALL {
        let live = target.folder(kind);
        let next = live.with_extension("pgl-restore");
        clear(&next);
        if let Err(e) = mirror(&dir.join(kind.folder()), &next) {
            clear(&next);
            for (_, n) in &staged {
                clear(n);
            }
            return Err(e);
        }
        staged.push((live, next));
    }
    let mut done: Vec<Swapped> = Vec::new();
    for (live, next) in &staged {
        let old = fs::symlink_metadata(live).is_ok().then(|| old_name(live));
        if let Some(o) = &old
            && let Err(e) = fs::rename(live, o)
        {
            roll_back(&done);
            staged.iter().for_each(|(_, n)| clear(n));
            return Err(io(o)(e));
        }
        if let Err(e) = fs::rename(next, live) {
            if let Some(o) = &old {
                let _ = fs::rename(o, live);
            }
            roll_back(&done);
            staged.iter().for_each(|(_, n)| clear(n));
            return Err(io(live)(e));
        }
        done.push(Swapped {
            live: live.clone(),
            staged: next.clone(),
            old,
        });
    }
    let rec = dir.join(RECORD_FILE);
    let written = match fs::read(&rec) {
        Ok(bytes) => write_atomic(&target.record_path(), &bytes, 0o644),
        Err(_) => match fs::remove_file(target.record_path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(&rec)(e)),
            _ => Ok(()),
        },
    };
    if let Err(e) = written {
        roll_back(&done);
        staged.iter().for_each(|(_, n)| clear(n));
        return Err(e);
    }
    // The previous files the restored record may name: only the missing ones, nothing replaced.
    let _ = fill_missing(&dir.join(PREVIOUS), &target.dir.join(PREVIOUS_DIR));
    Ok(())
}

/// Puts into `to` what of `from` is missing there.
fn fill_missing(from: &Path, to: &Path) -> Result<()> {
    let Ok(rd) = fs::read_dir(from) else {
        return Ok(());
    };
    fs::create_dir_all(to).map_err(io(to))?;
    for e in rd.flatten() {
        let dest = to.join(e.file_name());
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            fill_missing(&e.path(), &dest)?;
        } else if fs::symlink_metadata(&dest).is_err() {
            put(&e.path(), &dest)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut n: Vec<String> = fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        n.sort();
        n
    }

    fn write(p: &Path, b: &[u8]) {
        if let Some(d) = p.parent() {
            fs::create_dir_all(d).unwrap_or_else(|e| panic!("{e}"));
        }
        fs::write(p, b).unwrap_or_else(|e| panic!("{e}"));
    }

    fn inst(t0: &tempfile::TempDir) -> Target {
        Target::new(t0.path().join("inst"), "26.3", true)
    }

    #[test]
    fn a_snapshot_survives_changes_and_comes_back() {
        let t0 = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let t = inst(&t0);
        let mods = t.folder(Kind::Mod);
        write(&mods.join("a-1.jar"), b"a1");
        write(&mods.join("b.jar.disabled"), b"b");
        write(&t.record_path(), b"{\"format\":1,\"items\":[]}");
        take(&t, "update").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            info(&t).map(|i| (i.reason, i.tested)),
            Some(("update".into(), false))
        );
        // An update: the old file moved away, a new one in, the record rewritten.
        fs::rename(mods.join("a-1.jar"), t.dir.join("moved")).unwrap_or_else(|e| panic!("{e}"));
        write(&mods.join("a-2.jar"), b"a2");
        write(&t.record_path(), b"changed");
        restore(&t).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(names(&mods), ["a-1.jar", "b.jar.disabled"]);
        assert_eq!(fs::read(mods.join("a-1.jar")).unwrap_or_default(), b"a1");
        assert_eq!(
            fs::read(t.record_path()).unwrap_or_default(),
            b"{\"format\":1,\"items\":[]}"
        );
        assert!(info(&t).is_some_and(|i| i.tested));
    }

    /// A pack's update that fails after the player added a mod since the last untested snapshot: only the update is
    /// undone, his mod and his snapshot stay. With no such snapshot the update takes one, as before.
    #[test]
    fn a_failed_update_undoes_only_itself() {
        let t0 = tempfile::tempdir().unwrap();
        let t = inst(&t0);
        let mods = t.folder(Kind::Mod);
        write(&mods.join("pack.jar"), b"1");
        take(&t, "install").unwrap();
        write(&mods.join("mine.jar"), b"mine");
        write(&t.record_path(), b"with mine");
        let kept = info(&t);
        // Left by a killed one.
        write(&t.dir.join(UNDO_DIR).join("mods/old.jar"), b"old");
        let undo = before_update(&t, "pack").unwrap();
        fs::remove_file(mods.join("pack.jar")).unwrap();
        write(&mods.join("pack.jar"), b"2");
        write(&t.record_path(), b"half");
        undo.roll_back(&t).unwrap();
        assert_eq!(names(&mods), ["mine.jar", "pack.jar"]);
        assert_eq!(fs::read(mods.join("pack.jar")).unwrap(), b"1");
        assert_eq!(fs::read(t.record_path()).unwrap(), b"with mine");
        assert_eq!(info(&t), kept);
        assert!(!t.dir.join(UNDO_DIR).exists());
        // One that goes in leaves nothing behind, and the snapshot his.
        before_update(&t, "pack").unwrap().done();
        assert_eq!(info(&t), kept);
        assert!(!t.dir.join(UNDO_DIR).exists());
        // Tested: the update's own snapshot, which offers no way back after a failure it already undid.
        mark_tested(&t.dir);
        let undo = before_update(&t, "pack").unwrap();
        assert_eq!(info(&t).map(|i| i.reason), Some("pack".into()));
        write(&mods.join("half.jar"), b"2");
        undo.roll_back(&t).unwrap();
        assert_eq!(names(&mods), ["mine.jar", "pack.jar"]);
        assert!(info(&t).is_some_and(|i| i.tested));
    }

    /// The game's versions noted with a snapshot: the first note stays, a restore keeps it, a new snapshot drops it.
    #[test]
    fn the_games_versions_are_noted_once_and_go_with_the_snapshot() {
        let t0 = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let t = inst(&t0);
        let was = |mc: &str| GameWas {
            minecraft: mc.into(),
            loader: crate::instance::LoaderKind::Quilt,
            fabric_loader: Some("0.29.1".into()),
            neoforge: None,
            forge: None,
        };
        // No snapshot: nothing is noted.
        keep_game(&t.dir, &was("26.3")).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(game_was(&t.dir), None);
        write(&t.folder(Kind::Mod).join("a.jar"), b"a");
        write(&t.dir.join(PREVIOUS_DIR).join("a-0.jar"), b"a0");
        take(&t, "modpack update").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(game_was(&t.dir), None);
        let record = t.dir.join(crate::modrinth::mrpack::INSTALLED_FILE);
        write(&record, b"pack v1");
        keep_game(&t.dir, &was("26.3")).unwrap_or_else(|e| panic!("{e}"));
        write(&record, b"pack v2");
        keep_game(&t.dir, &was("26.4")).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(game_was(&t.dir), Some(was("26.3")));
        // An untested snapshot is kept by the next change, its note with it.
        take(&t, "update").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(game_was(&t.dir), Some(was("26.3")));
        // The moved game has no previous files; the restore brings back the snapshot's, and the pack's record
        // of the restored content comes back on request.
        drop_previous(&t.dir);
        assert!(!t.dir.join(PREVIOUS_DIR).exists());
        restore(&t).unwrap_or_else(|e| panic!("{e}"));
        assert!(t.dir.join(PREVIOUS_DIR).join("a-0.jar").is_file());
        restore_pack_record(&t.dir).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(fs::read(&record).unwrap_or_default(), b"pack v1");
        // The restore kept the note.
        assert_eq!(game_was(&t.dir), Some(was("26.3")));
        // Tested now: the next change makes a new snapshot, without the note.
        take(&t, "update").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(game_was(&t.dir), None);
    }

    #[cfg(unix)]
    /// An unzipped resource pack (a folder), a symlinked jar (the pad sync follows them), a dotfile: all come
    /// back as they were, and a file added after the snapshot is kept beside, in `mods.pgl-old-*`.
    #[test]
    fn a_restore_brings_back_folders_and_symlinks_and_deletes_nothing() {
        let t0 = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let t = inst(&t0);
        let mods = t.folder(Kind::Mod);
        let packs = t.folder(Kind::ResourcePack);
        write(&packs.join("Faithful/pack.mcmeta"), b"{}");
        write(&packs.join("Faithful/assets/a.png"), b"png");
        write(&t0.path().join("elsewhere/linked.jar"), b"linked");
        write(&mods.join(".keep"), b"dot");
        fs::create_dir_all(&mods).unwrap_or_else(|e| panic!("{e}"));
        std::os::unix::fs::symlink(t0.path().join("elsewhere/linked.jar"), mods.join("l.jar"))
            .unwrap_or_else(|e| panic!("{e}"));
        take(&t, "install").unwrap_or_else(|e| panic!("{e}"));
        write(&mods.join("later.jar"), b"later");
        restore(&t).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            fs::read(packs.join("Faithful/assets/a.png")).unwrap_or_default(),
            b"png"
        );
        assert!(fs::symlink_metadata(mods.join("l.jar")).is_ok_and(|m| m.is_symlink()));
        assert_eq!(fs::read(mods.join("l.jar")).unwrap_or_default(), b"linked");
        assert_eq!(fs::read(mods.join(".keep")).unwrap_or_default(), b"dot");
        assert!(!mods.join("later.jar").exists());
        let game = t.game_dir.clone();
        let old: Vec<String> = names(&game)
            .into_iter()
            .filter(|n| n.starts_with("mods.pgl-old-"))
            .collect();
        assert_eq!(old.len(), 1, "{:?}", names(&game));
        assert_eq!(
            fs::read(game.join(&old[0]).join("later.jar")).unwrap_or_default(),
            b"later"
        );
        // The linked jar's target is never touched.
        assert_eq!(
            fs::read(t0.path().join("elsewhere/linked.jar")).unwrap_or_default(),
            b"linked"
        );
        // Twice in a row: the second keeps the first's old tree too.
        restore(&t).unwrap_or_else(|e| panic!("{e}"));
        let olds = names(&game)
            .into_iter()
            .filter(|n| n.starts_with("mods.pgl-old-"))
            .count();
        assert_eq!(olds, 2, "{:?}", names(&game));
    }

    /// Update → the game fails → the pre-flight's Disable fix (which takes a snapshot of its own) → Restore: the
    /// state before the update comes back, not the broken one the fix started from. A tested snapshot is replaced.
    #[test]
    fn an_untested_snapshot_is_kept_through_later_changes() {
        let t0 = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let t = inst(&t0);
        let mods = t.folder(Kind::Mod);
        write(&mods.join("a-1.jar"), b"a1");
        take(&t, "update").unwrap_or_else(|e| panic!("{e}"));
        fs::remove_file(mods.join("a-1.jar")).unwrap_or_else(|e| panic!("{e}"));
        write(&mods.join("a-2.jar"), b"a2");
        // No game reached its window; the fix.
        take(&t, "fix").unwrap_or_else(|e| panic!("{e}"));
        fs::rename(mods.join("a-2.jar"), mods.join("a-2.jar.disabled"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(info(&t).map(|i| i.reason), Some("update".into()));
        restore(&t).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(names(&mods), ["a-1.jar"]);
        // Restored means tested: the next change takes a new one.
        write(&mods.join("c.jar"), b"c");
        take(&t, "install").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            info(&t).map(|i| (i.reason, i.tested)),
            Some(("install".into(), false))
        );
        assert!(t.dir.join(SNAPSHOT_DIR).join("mods/c.jar").exists());
    }

    #[cfg(unix)]
    /// A folder that cannot be rebuilt (here its staging name is taken by a file of ours) leaves every live folder
    /// and the record as they were, or restores all of them – never some.
    #[test]
    fn a_restore_swaps_every_folder_or_none() {
        if !crate::testing::permissions_enforced() {
            return; // root (CI) reads a 0o000 folder anyway
        }
        let t0 = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let t = inst(&t0);
        let mods = t.folder(Kind::Mod);
        write(&mods.join("a-1.jar"), b"a1");
        write(&t.folder(Kind::ResourcePack).join("p.zip"), b"p");
        write(&t.record_path(), b"before");
        take(&t, "update").unwrap_or_else(|e| panic!("{e}"));
        fs::remove_file(mods.join("a-1.jar")).unwrap_or_else(|e| panic!("{e}"));
        write(&mods.join("a-2.jar"), b"a2");
        write(&t.record_path(), b"after");
        // The last folder's staging path: a file, and a folder there that cannot be read.
        let rp = t.folder(Kind::ResourcePack);
        write(&rp.with_extension("pgl-restore"), b"stale");
        let snap_rp = t.dir.join(SNAPSHOT_DIR).join(Kind::ResourcePack.folder());
        let locked = snap_rp.join("locked");
        fs::create_dir_all(&locked).unwrap_or_else(|e| panic!("{e}"));
        use crate::os::fs::PermissionsExt;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))
            .unwrap_or_else(|e| panic!("{e}"));
        let r = restore(&t);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(r.is_err());
        assert_eq!(names(&mods), ["a-2.jar"]);
        assert_eq!(fs::read(t.record_path()).unwrap_or_default(), b"after");
        assert!(!names(&t.game_dir).iter().any(|n| n.contains(".pgl-")));
        // With the folder readable again the whole restore goes through.
        restore(&t).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(names(&mods), ["a-1.jar"]);
        assert_eq!(fs::read(t.record_path()).unwrap_or_default(), b"before");
    }

    #[cfg(unix)]
    /// A snapshot that cannot be taken (an unreadable folder in mods/) drops the tested one before it: that one
    /// would bring back a state older than the change about to be made.
    #[test]
    fn a_failed_snapshot_removes_the_old_one() {
        if !crate::testing::permissions_enforced() {
            return; // root (CI) reads a 0o000 folder anyway
        }
        let t0 = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let t = inst(&t0);
        let mods = t.folder(Kind::Mod);
        write(&mods.join("a.jar"), b"a");
        take(&t, "install").unwrap_or_else(|e| panic!("{e}"));
        mark_tested(&t.dir);
        let locked = mods.join("locked");
        fs::create_dir_all(&locked).unwrap_or_else(|e| panic!("{e}"));
        use crate::os::fs::PermissionsExt;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))
            .unwrap_or_else(|e| panic!("{e}"));
        let r = take(&t, "update");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(r.is_err());
        assert_eq!(info(&t), None);
        assert!(!t.dir.join(".pgl-snapshot.new").exists());
    }

    /// A later change removes an item's earlier previous file (`ops::commit` keeps one per item); the restored
    /// record may name it again, so the restore puts it back.
    #[test]
    fn a_restore_puts_back_the_previous_files_it_needs() {
        let t0 = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let t = inst(&t0);
        let prev = t.dir.join(PREVIOUS_DIR).join("mods");
        write(&prev.join("a-0.jar"), b"a0");
        write(&t.folder(Kind::Mod).join("a-1.jar"), b"a1");
        take(&t, "update").unwrap_or_else(|e| panic!("{e}"));
        fs::remove_file(prev.join("a-0.jar")).unwrap_or_else(|e| panic!("{e}"));
        write(&prev.join("a-1.jar"), b"a1");
        restore(&t).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(fs::read(prev.join("a-0.jar")).unwrap_or_default(), b"a0");
        assert_eq!(fs::read(prev.join("a-1.jar")).unwrap_or_default(), b"a1");
    }
}
