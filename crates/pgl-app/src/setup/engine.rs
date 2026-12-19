//! The installer's and the uninstaller's work, in order, with the system behind [`System`] (Windows' shortcuts and
//! registry in `sys`; a fake in the tests). Files are plain `std::fs`, so the whole flow runs in the tests on every
//! system.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pgl_update::Channel;

use super::payload;
use super::plan::{self, Value};

/// What the installer asks of Windows.
pub trait System {
    /// Writes a shortcut at `at` that starts `target` (working folder: the target's), with our AppUserModelID.
    fn shortcut(&self, at: &Path, target: &Path) -> Result<(), String>;
    /// Writes the "Installed apps" entry.
    fn write_entry(&self, values: &[(&'static str, Value)]) -> Result<(), String>;
    /// Removes it.
    fn remove_entry(&self) -> Result<(), String>;
}

/// Where things go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// The install folder.
    pub dir: PathBuf,
    /// The Start menu's Programs folder.
    pub start_menu: PathBuf,
    pub desktop: PathBuf,
    /// The launcher's data folder (games, worlds, accounts).
    pub data: PathBuf,
}

impl Places {
    pub fn start_shortcut(&self) -> PathBuf {
        self.start_menu.join(plan::SHORTCUT)
    }
    pub fn desktop_shortcut(&self) -> PathBuf {
        self.desktop.join(plan::SHORTCUT)
    }
}

/// One install.
#[derive(Debug, Clone)]
pub struct InstallJob {
    pub places: Places,
    /// `None` keeps what is there (an upgrade: a desktop shortcut that exists is written again, none is added).
    pub desktop: Option<bool>,
    pub channel: Channel,
    pub version: String,
    /// The program to install: this running file.
    pub source: PathBuf,
    /// A previous install in another folder (a silent `--dir` over an install): its program files go after this
    /// install succeeds, so there is never a second copy.
    pub old_dir: Option<PathBuf>,
    pub date: String,
    /// The clips this version ships (file, sha256, size: its `media.toml`), checked against the setup's payload.
    pub media: Vec<(String, String, u64)>,
}

/// The steps the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Files,
    Shortcuts,
    Register,
    RemoveProgram,
    RemoveData,
}

/// The licence texts every copy carries.
const LICENCE: &str = include_str!("../../../../LICENSE");
const TRADEMARKS: &str = include_str!("../../../../TRADEMARKS.md");
const NOTICES: &str = include_str!("../../../../THIRD-PARTY-NOTICES.md");

fn err(what: &str, path: &Path, e: impl std::fmt::Display) -> String {
    format!("{what} {}: {e}", path.display())
}

/// Copies `from` (when it carries a payload: its stub, turned back into the program, signature and all, by
/// `payload::finish_program`) to `to` through a temporary name beside it, reporting the share copied; a copy onto
/// itself (Modify runs the installed program) changes nothing.
fn copy_program(
    from: &Path,
    to: &Path,
    payload: Option<&payload::Payload>,
    progress: &mut dyn FnMut(Step, f32),
) -> Result<(), String> {
    let len = payload.map(|p| p.program_len);
    if let (Ok(a), Ok(b)) = (from.canonicalize(), to.canonicalize())
        && a == b
    {
        progress(Step::Files, 1.0);
        return Ok(());
    }
    let file = fs::File::open(from).map_err(|e| err("open", from, e))?;
    let total = match len {
        Some(n) => n,
        None => file.metadata().map_err(|e| err("read", from, e))?.len(),
    };
    let mut src = file.take(total);
    let total = total.max(1);
    let part = to.with_extension("exe.part");
    let mut out = fs::File::create(&part).map_err(|e| err("create", &part, e))?;
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = src.read(&mut buf).map_err(|e| err("read", from, e))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])
            .map_err(|e| err("write", &part, e))?;
        done += n as u64;
        progress(Step::Files, (done as f64 / total as f64) as f32 * 0.9);
    }
    out.sync_all().map_err(|e| err("flush", &part, e))?;
    drop(out);
    if let Some(p) = payload {
        payload::finish_program(from, p, &part).inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })?;
    }
    // A file left by an old updater's swap must not stand in the way of the rename. The program the player (or the
    // setupcheck) just closed may still be held for a moment after its process is gone: Windows refuses the rename
    // with "access denied" until the image is released (the Windows test machine: two refusals 1 s apart after the
    // launcher's exit, then free), so a refusal is retried for a while like the uninstall's delete.
    rename_waiting(&part, to, Duration::from_secs(15)).inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })?;
    Ok(())
}

/// Renames `from` over `to`, waiting up to `patience` while `to` is in use (access denied); any other error at once.
fn rename_waiting(from: &Path, to: &Path, patience: Duration) -> Result<(), String> {
    let until = Instant::now() + patience;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e)
                if e.kind() == std::io::ErrorKind::PermissionDenied && Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(200))
            }
            Err(e) => return Err(err("replace", to, e)),
        }
    }
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    let part = path.with_extension("part");
    fs::write(&part, text).map_err(|e| err("write", &part, e))?;
    fs::rename(&part, path).map_err(|e| err("replace", path, e))
}

/// The bytes the install folder's program files take (EstimatedSize).
pub fn installed_size(dir: &Path) -> u64 {
    let media = fs::read_dir(dir.join(payload::MEDIA_DIR))
        .map(|d| {
            (d.flatten())
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0u64);
    plan::FILES
        .iter()
        .filter_map(|f| fs::metadata(dir.join(f)).ok())
        .map(|m| m.len())
        .sum::<u64>()
        + media
}

/// Installs: the program and its files, the shortcuts, the entry; then a previous folder's program files.
pub fn install(
    job: &InstallJob,
    sys: &dyn System,
    progress: &mut dyn FnMut(Step, f32),
) -> Result<(), String> {
    let dir = &job.places.dir;
    progress(Step::Files, 0.0);
    fs::create_dir_all(dir).map_err(|e| err("create", dir, e))?;
    let exe = dir.join(plan::EXE);
    // The setup's clips (a payload after the program; none when the installed program repairs itself).
    let payload = match fs::File::open(&job.source) {
        Ok(mut f) => payload::read(&mut f).map_err(|e| err("read", &job.source, e))?,
        Err(_) => None,
    };
    copy_program(&job.source, &exe, payload.as_ref(), progress)?;
    if let Some(p) = &payload {
        payload::extract(&job.source, p, dir, &job.media)?;
    }
    write_file(&dir.join(plan::LICENCE_FILE), LICENCE)?;
    write_file(&dir.join(plan::TRADEMARKS_FILE), TRADEMARKS)?;
    write_file(&dir.join(plan::NOTICES_FILE), NOTICES)?;
    write_file(
        &dir.join(plan::RECORD),
        &plan::record_text(job.channel, &job.version),
    )?;
    // What the self-updater left (a readied download, its state, the version before) belongs to the program this
    // install replaced: the installed version starts clean, with no stale "ready" offer and no rollback target.
    let prev = dir.join(plan::prev_name());
    if prev.is_file() {
        fs::remove_file(&prev).map_err(|e| err("remove", &prev, e))?;
    }
    // The old binaries the updater set aside (`.bad`, `.prev.old-…`): best effort, a held one goes later.
    for f in pgl_update::install::aside_files(dir, plan::EXE) {
        let _ = fs::remove_file(f);
    }
    remove_tree(&dir.join(plan::UPDATE_DIR))?;
    progress(Step::Files, 1.0);

    progress(Step::Shortcuts, 0.0);
    sys.shortcut(&job.places.start_shortcut(), &exe)?;
    let desk = job.places.desktop_shortcut();
    let want_desk = job.desktop.unwrap_or_else(|| desk.exists());
    if want_desk {
        sys.shortcut(&desk, &exe)?;
    } else if job.desktop == Some(false) && desk.exists() {
        fs::remove_file(&desk).map_err(|e| err("remove", &desk, e))?;
    }
    progress(Step::Shortcuts, 1.0);

    progress(Step::Register, 0.0);
    let values = plan::entry_values(dir, &job.version, installed_size(dir), &job.date);
    sys.write_entry(&values)?;
    if let Some(old) = &job.old_dir
        && !same_dir(old, dir)
    {
        remove_program(old)?;
    }
    progress(Step::Register, 1.0);
    Ok(())
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Removes a folder of ours (the updater's), never following a link or junction out of it: a link itself is removed
/// as a file. Missing is fine.
fn remove_tree(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(_) => Ok(()),
        Ok(m) if m.is_dir() => fs::remove_dir_all(path).map_err(|e| err("remove", path, e)),
        Ok(_) => fs::remove_file(path)
            .or_else(|_| fs::remove_dir(path))
            .map_err(|e| err("remove", path, e)),
    }
}

/// Deletes a file, waiting up to `patience` while it is in use (the installed program that handed the uninstall over
/// is still exiting).
fn remove_waiting(path: &Path, patience: Duration) -> Result<(), String> {
    let until = Instant::now() + patience;
    loop {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if Instant::now() >= until => return Err(err("remove", path, e)),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// The program's files in `dir`, by their list, and the folder when nothing else is left in it. Returns whether the
/// folder went too.
pub fn remove_program(dir: &Path) -> Result<bool, String> {
    let patience = Duration::from_secs(15);
    for f in plan::FILES {
        remove_waiting(&dir.join(f), patience)?;
    }
    remove_waiting(&dir.join(plan::prev_name()), patience)?;
    for f in pgl_update::install::aside_files(dir, plan::EXE) {
        remove_waiting(&f, patience)?;
    }
    remove_tree(&dir.join(plan::UPDATE_DIR))?;
    // The clips' folder is the program's as a whole (the setup and the updater write it; content-named files).
    remove_tree(&dir.join(payload::MEDIA_DIR))?;
    for part in ["exe.part", "part"] {
        let _ = fs::remove_file(dir.join(plan::EXE).with_extension(part));
    }
    for f in [
        plan::RECORD,
        plan::LICENCE_FILE,
        plan::TRADEMARKS_FILE,
        plan::NOTICES_FILE,
    ] {
        let _ = fs::remove_file(dir.join(f).with_extension("part"));
    }
    let empty = fs::read_dir(dir)
        .map(|mut d| d.next().is_none())
        .unwrap_or(false);
    if empty {
        fs::remove_dir(dir).map_err(|e| err("remove", dir, e))?;
    }
    Ok(empty)
}

/// What an uninstall did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    /// The install folder is gone (it held nothing else).
    pub folder: bool,
    pub data: bool,
}

/// Uninstalls: shortcuts, the entry (when it names this folder), the program's files, and the data folder when asked.
pub fn uninstall(
    places: &Places,
    entry_is_ours: bool,
    remove_data: bool,
    profile: Option<&Path>,
    sys: &dyn System,
    progress: &mut dyn FnMut(Step, f32),
) -> Result<Removed, String> {
    if remove_data {
        // Checked before anything is deleted, so a refusal leaves the install whole.
        plan::data_removable(&places.data, &places.dir, profile)?;
    }
    progress(Step::RemoveProgram, 0.0);
    for link in [places.start_shortcut(), places.desktop_shortcut()] {
        if link.exists() {
            fs::remove_file(&link).map_err(|e| err("remove", &link, e))?;
        }
    }
    if entry_is_ours {
        sys.remove_entry()?;
    }
    progress(Step::RemoveProgram, 0.3);
    let folder = remove_program(&places.dir)?;
    progress(Step::RemoveProgram, 1.0);
    let mut data = false;
    if remove_data {
        progress(Step::RemoveData, 0.0);
        if places.data.exists() {
            remove_tree(&places.data)?;
        }
        data = true;
        progress(Step::RemoveData, 1.0);
    }
    Ok(Removed { folder, data })
}

#[cfg(test)]
mod tests {
    /// Windows: the old program held open with no sharing (as a just-exited image can be) refuses the rename until
    /// it is let go; the replace waits for that instead of failing.
    #[cfg(windows)]
    #[test]
    fn a_replace_waits_while_the_old_program_is_held() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (part, to) = (dir.path().join("new.part"), dir.path().join("program.exe"));
        std::fs::write(&part, "new").unwrap();
        std::fs::write(&to, "old").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&to)
            .unwrap();
        assert!(
            std::fs::rename(&part, &to).is_err(),
            "the held file must refuse a plain rename"
        );
        let freer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(600));
            drop(held);
        });
        let r = super::rename_waiting(&part, &to, std::time::Duration::from_secs(5));
        freer.join().unwrap();
        assert_eq!(r, Ok(()));
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
    }

    #[test]
    fn a_replace_gives_up_after_its_patience() {
        let dir = tempfile::tempdir().unwrap();
        let r = super::rename_waiting(
            &dir.path().join("missing.part"),
            &dir.path().join("program"),
            std::time::Duration::from_millis(300),
        );
        assert!(r.unwrap_err().starts_with("replace "));
    }
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        links: RefCell<Vec<(PathBuf, PathBuf)>>,
        entry: RefCell<Option<Vec<(&'static str, Value)>>>,
    }

    impl System for Fake {
        fn shortcut(&self, at: &Path, target: &Path) -> Result<(), String> {
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, b"lnk").unwrap();
            self.links.borrow_mut().push((at.into(), target.into()));
            Ok(())
        }
        fn write_entry(&self, values: &[(&'static str, Value)]) -> Result<(), String> {
            *self.entry.borrow_mut() = Some(values.to_vec());
            Ok(())
        }
        fn remove_entry(&self) -> Result<(), String> {
            *self.entry.borrow_mut() = None;
            Ok(())
        }
    }

    fn places(root: &Path) -> Places {
        Places {
            dir: root.join("Programs/Playergency Launcher"),
            start_menu: root.join("Start"),
            desktop: root.join("Desktop"),
            data: root.join("Local/Playergency Launcher"),
        }
    }

    fn job(root: &Path, desktop: Option<bool>) -> InstallJob {
        let source = root.join("Downloads/Playergency-Launcher-Setup-0.1.2.exe");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, vec![7u8; 3 << 20]).unwrap();
        InstallJob {
            places: places(root),
            desktop,
            channel: Channel::Stable,
            version: "0.1.2".into(),
            source,
            old_dir: None,
            date: "20261204".into(),
            media: Vec::new(),
        }
    }

    #[test]
    fn a_setup_with_clips_installs_them_beside_the_program_and_uninstall_removes_them() {
        use sha2::Digest;
        let t = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let mut j = job(t.path(), Some(false));
        let program = fs::read(&j.source).unwrap();
        // The layout of scripts/windows-payload.py: files, index, lengths, magic.
        let clip = b"clip bytes".as_slice();
        let sha = hex::encode(sha2::Sha256::digest(clip));
        let index = serde_json::to_vec(&serde_json::json!({"files": [
            {"file": "a-tile.webm", "offset": 0, "size": clip.len(), "sha256": sha}]}))
        .unwrap();
        let mut setup = program.clone();
        setup.extend_from_slice(clip);
        setup.extend_from_slice(&index);
        setup.extend_from_slice(&(index.len() as u64).to_le_bytes());
        setup.extend_from_slice(&(clip.len() as u64).to_le_bytes());
        setup.extend_from_slice(payload::MAGIC);
        fs::write(&j.source, &setup).unwrap();
        j.media = vec![("a-tile.webm".into(), sha, clip.len() as u64)];
        install(&j, &fake, &mut |_, _| {}).unwrap();
        let dir = &j.places.dir;
        assert_eq!(
            fs::read(dir.join(plan::EXE)).unwrap(),
            program,
            "the program alone"
        );
        assert_eq!(fs::read(dir.join("media/a-tile.webm")).unwrap(), clip);
        assert!(installed_size(dir) >= program.len() as u64 + clip.len() as u64);
        // A repair from the installed program (no payload) keeps the clips.
        let mut repair = j.clone();
        repair.source = dir.join(plan::EXE);
        install(&repair, &fake, &mut |_, _| {}).unwrap();
        assert!(dir.join("media/a-tile.webm").is_file());
        uninstall(&j.places, true, false, None, &fake, &mut |_, _| {}).unwrap();
        assert!(!dir.exists(), "the clips' folder went with the program");
    }

    #[test]
    fn install_then_uninstall_keeping_data() {
        let t = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let j = job(t.path(), Some(true));
        let mut steps = Vec::new();
        install(&j, &fake, &mut |s, f| steps.push((s, f))).unwrap();
        let dir = &j.places.dir;
        assert_eq!(fs::read(dir.join(plan::EXE)).unwrap().len(), 3 << 20);
        assert!(plan::record_is_own(
            &fs::read_to_string(dir.join(plan::RECORD)).unwrap()
        ));
        assert!(
            fs::read_to_string(dir.join(plan::LICENCE_FILE))
                .unwrap()
                .contains("GNU GENERAL PUBLIC LICENSE")
        );
        // The third-party notices beside the program, as the repository's THIRD-PARTY-NOTICES.md.
        assert_eq!(
            fs::read_to_string(dir.join(plan::NOTICES_FILE)).unwrap(),
            include_str!("../../../../THIRD-PARTY-NOTICES.md")
        );
        assert_eq!(fake.links.borrow().len(), 2);
        assert!(fake.entry.borrow().is_some());
        assert!(
            steps
                .windows(2)
                .all(|w| w[0].0 != w[1].0 || w[0].1 <= w[1].1),
            "{steps:?}"
        );
        assert_eq!(steps.last(), Some(&(Step::Register, 1.0)));

        let data = &j.places.data;
        fs::create_dir_all(data.join("instances/w")).unwrap();
        // The updater's set-aside binaries go too, so the folder ends empty.
        fs::write(dir.join(format!("{}.bad", plan::EXE)), "bad").unwrap();
        fs::write(dir.join(format!("{}.old-1-0", plan::prev_name())), "older").unwrap();
        let removed = uninstall(&j.places, true, false, None, &fake, &mut |_, _| {}).unwrap();
        assert_eq!(
            removed,
            Removed {
                folder: true,
                data: false
            }
        );
        assert!(!dir.exists());
        assert!(!j.places.start_shortcut().exists() && !j.places.desktop_shortcut().exists());
        assert!(fake.entry.borrow().is_none());
        assert!(data.join("instances/w").is_dir(), "kept");
    }

    #[test]
    fn uninstall_leaves_what_is_not_ours_and_removes_data_when_asked() {
        let t = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let j = job(t.path(), Some(false));
        install(&j, &fake, &mut |_, _| {}).unwrap();
        let dir = &j.places.dir;
        fs::write(dir.join("notes.txt"), "mine").unwrap();
        // The updater's leftovers go with the program.
        fs::write(dir.join(plan::prev_name()), "old").unwrap();
        fs::create_dir_all(dir.join(".update/staging")).unwrap();
        fs::create_dir_all(j.places.data.join("instances")).unwrap();
        let removed = uninstall(&j.places, true, true, None, &fake, &mut |_, _| {}).unwrap();
        assert_eq!(
            removed,
            Removed {
                folder: false,
                data: true
            }
        );
        assert_eq!(
            fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect::<Vec<_>>(),
            ["notes.txt"]
        );
        assert!(!j.places.data.exists());
    }

    #[test]
    fn a_refused_data_folder_leaves_the_install_whole() {
        let t = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let mut j = job(t.path(), None);
        // The data folder holds the install folder: never deleted.
        j.places.data = j.places.dir.parent().unwrap().to_path_buf();
        install(&j, &fake, &mut |_, _| {}).unwrap();
        assert!(uninstall(&j.places, true, true, None, &fake, &mut |_, _| {}).is_err());
        assert!(j.places.dir.join(plan::EXE).is_file());
        assert!(fake.entry.borrow().is_some());
    }

    #[test]
    fn an_upgrade_keeps_the_desktop_choice_and_clears_the_updaters_state() {
        let t = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let first = job(t.path(), Some(false));
        install(&first, &fake, &mut |_, _| {}).unwrap();
        let dir = &first.places.dir;
        fs::create_dir_all(dir.join(".update/staging")).unwrap();
        fs::write(dir.join(".update/pending.json"), "{}").unwrap();
        fs::write(dir.join(plan::prev_name()), "old").unwrap();
        fs::write(dir.join(format!("{}.bad", plan::EXE)), "bad").unwrap();
        fs::write(dir.join(format!("{}.old-1-0", plan::prev_name())), "older").unwrap();
        fake.links.borrow_mut().clear();
        let mut up = job(t.path(), None);
        up.version = "0.1.3".into();
        install(&up, &fake, &mut |_, _| {}).unwrap();
        assert_eq!(fake.links.borrow().len(), 1, "no desktop shortcut added");
        assert!(!dir.join(".update").exists());
        assert!(!dir.join(plan::prev_name()).exists());
        assert!(pgl_update::install::aside_files(dir, plan::EXE).is_empty());
        let entry = fake.entry.borrow().clone().unwrap();
        assert!(entry.contains(&("DisplayVersion", Value::Str("0.1.3".into()))));
    }

    #[test]
    fn a_move_removes_the_old_folders_program() {
        let t = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let first = job(t.path(), Some(false));
        install(&first, &fake, &mut |_, _| {}).unwrap();
        let mut moved = job(t.path(), Some(false));
        moved.places.dir = t.path().join("D/Games/Playergency Launcher");
        moved.old_dir = Some(first.places.dir.clone());
        install(&moved, &fake, &mut |_, _| {}).unwrap();
        assert!(!first.places.dir.exists());
        assert!(moved.places.dir.join(plan::EXE).is_file());
    }

    #[test]
    fn repair_from_the_installed_program_copies_nothing_onto_itself() {
        let t = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let first = job(t.path(), Some(false));
        install(&first, &fake, &mut |_, _| {}).unwrap();
        let mut again = job(t.path(), Some(false));
        again.source = first.places.dir.join(plan::EXE);
        install(&again, &fake, &mut |_, _| {}).unwrap();
        assert_eq!(fs::read(again.source).unwrap().len(), 3 << 20);
    }
}
