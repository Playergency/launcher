//! The test build's move out of production's place on Windows.
//!
//! Until 1.0.0-test.10 a Windows test install was production's: `%LOCALAPPDATA%\Programs\Playergency Launcher` (or a
//! folder of that name the player picked), the data in `%LOCALAPPDATA%\Playergency Launcher`, the "Installed apps"
//! entry `PlayergencyLauncher`, the shortcut „Playergency Launcher”. An old updater swaps test.11 in there (its
//! contract is frozen). Windows cannot move the folder of a running program, so the move is a copy, a switch and a
//! clean-up, all done by this version itself:
//!
//! 1. [`copy_out`] (a start in the old place, before any window, once this version is healthy there, the old data
//!    folder's lock held): the program folder and the data folder are copied to the test build's own
//!    (`…\Programs\Playergency Launcher Test`, `%LOCALAPPDATA%\Playergency Launcher Test`), each into a `.part`
//!    folder, compared file by file with the original, then renamed into place; then a marker
//!    ([`MOVED`]) in both old folders commits the switch, the test build's own entry, Start menu shortcut (and the
//!    desktop's, when the old one was there) are written, and the program starts again from the new folder. A start
//!    of the old place after that only hands over to the new program.
//! 2. [`clean_up`] (the finishing step `testsplit-old-place` in the new place): Steam's entry of the old program
//!    becomes the test build's own (while Steam is closed; play time kept), then the old entry, the old shortcuts and
//!    both old folders go, so production's place ends empty. Only what is provably the test build's: the old program
//!    folder carries our marker and no production program; the entry and the shortcuts name that folder. A production
//!    install found there meanwhile is left alone, and so is its data folder. Anything still in use: tried again at
//!    the next start.

use std::fs;
use std::path::{Path, PathBuf};

use pgl_core::identity;
use pgl_core::testsplit as core;

use crate::setup::plan::{self, Value};

/// The marker of a committed switch, in both old folders: the new program folder and data folder, one per line.
pub const MOVED: &str = ".testsplit-moved";
/// The marker of a finished copy, in the new folders (written into the `.part` folder before its rename).
const COPIED: &str = ".testsplit-copied";
/// The data folder's lock file: held by this launcher while it copies, never copied.
const LOCK: &str = ".lock";

/// The folders the move is between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub old_prog: PathBuf,
    pub new_prog: PathBuf,
    pub old_data: PathBuf,
    pub new_data: PathBuf,
    pub start_menu: PathBuf,
    pub desktop: PathBuf,
}

impl Places {
    /// The places for an old program folder `old_prog` (its sibling is the new one) and `%LOCALAPPDATA%`.
    pub fn new(old_prog: &Path, local_app_data: &Path, start_menu: &Path, desktop: &Path) -> Self {
        let (old_prog, local_app_data) = (plain(old_prog), plain(local_app_data));
        let parent = old_prog.parent().unwrap_or(Path::new("")).to_path_buf();
        Places {
            new_prog: parent.join(identity::TEST.windows_dir),
            old_prog,
            old_data: local_app_data.join(identity::STABLE.windows_dir),
            new_data: local_app_data.join(identity::TEST.windows_dir),
            start_menu: plain(start_menu),
            desktop: plain(desktop),
        }
    }
    fn old_exe(&self) -> PathBuf {
        self.old_prog.join(plan::EXE)
    }
    pub fn new_exe(&self) -> PathBuf {
        self.new_prog.join(plan::EXE)
    }
}

/// What the move asks of Windows (the registry, shell links, Steam); a fake in the tests.
pub trait WinSys {
    /// The folder the "Installed apps" entry `key` names.
    fn entry_dir(&self, key: &str) -> Option<PathBuf>;
    fn write_entry(&self, key: &str, values: &[(&'static str, Value)]) -> Result<(), String>;
    fn remove_entry(&self, key: &str) -> Result<(), String>;
    fn shortcut(&self, at: &Path, target: &Path) -> Result<(), String>;
    /// Steam's entry of `legacy` becomes this build's own for `exe` (Err while Steam runs: tried again later).
    fn steam(&self, legacy: &Path, exe: &Path) -> Result<String, String>;
}

/// What a start in the old place does.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    /// Start this program (the new place's) instead.
    Run(PathBuf),
    /// Not now (logged): this start goes on in the old place.
    Deferred(String),
}

fn io(what: &str, p: &Path, e: impl std::fmt::Display) -> String {
    format!("{what} {}: {e}", p.display())
}

/// `p` without Windows' `\\?\` prefix (a canonical path has it): the entry and the shortcuts name plain paths, and a
/// shell link refuses the prefixed one. A `\\?\UNC\` path is left as it is.
fn plain(p: &Path) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let (a, b) = (canon(a), canon(b));
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Part 1: the copy and the switch (the old data folder's lock held by the caller). Idempotent: a copy cut short is
/// done again from the start; once switched, only the program to start is returned.
pub fn copy_out(p: &Places, sys: &dyn WinSys, version: &str, date: &str) -> Start {
    if p.old_data.join(MOVED).is_file() && p.new_exe().is_file() {
        return Start::Run(p.new_exe());
    }
    if core::exe_identity(&p.old_exe()) != Some(identity::TEST.channel) {
        return Start::Deferred(format!(
            "{} is not the test build's program",
            p.old_exe().display()
        ));
    }
    for (from, to, skip) in [
        (&p.old_prog, &p.new_prog, &[][..]),
        (&p.old_data, &p.new_data, &[LOCK][..]),
    ] {
        if let Err(why) = copy_folder(from, to, skip) {
            return Start::Deferred(why);
        }
    }
    let note = format!("{}\n{}\n", p.new_prog.display(), p.new_data.display());
    for dir in [&p.old_prog, &p.old_data] {
        if let Err(e) = fs::write(dir.join(MOVED), &note) {
            return Start::Deferred(io("write", &dir.join(MOVED), e));
        }
    }
    // The test build's own entry and shortcuts (again in part 2 if this fails).
    let _ = own_entry_and_shortcuts(p, sys, version, date);
    Start::Run(p.new_exe())
}

/// Copies `from` into `to` through `to.part`, compared with the original, then renamed. A `to` that is our own
/// finished copy from a switch never committed is made again (the old place may have changed since); a `to` that is
/// anything else is never touched (deferred).
fn copy_folder(from: &Path, to: &Path, skip: &[&str]) -> Result<(), String> {
    if fs::symlink_metadata(to).is_ok() {
        let empty = fs::read_dir(to).is_ok_and(|mut d| d.next().is_none());
        if to.join(COPIED).is_file() {
            fs::remove_dir_all(to).map_err(|e| io("remove the unfinished copy", to, e))?;
        } else if empty {
            fs::remove_dir(to).map_err(|e| io("remove", to, e))?;
        } else {
            return Err(format!("{} is taken: nothing was copied", to.display()));
        }
    }
    let part = to.with_file_name(format!(
        "{}.part",
        to.file_name().and_then(|n| n.to_str()).unwrap_or("copy")
    ));
    if fs::symlink_metadata(&part).is_ok() {
        fs::remove_dir_all(&part).map_err(|e| io("remove", &part, e))?;
    }
    core::copy_tree(from, &part, skip).map_err(|e| io("copy", from, e))?;
    match core::same_tree(from, &part, skip) {
        Ok(true) => {}
        Ok(false) => {
            let _ = fs::remove_dir_all(&part);
            return Err(format!(
                "the copy of {} differs from it (changed meanwhile?)",
                from.display()
            ));
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&part);
            return Err(io("compare", from, e));
        }
    }
    fs::write(part.join(COPIED), b"").map_err(|e| io("write", &part, e))?;
    fs::rename(&part, to).map_err(|e| io("rename", &part, e))
}

/// The test build's own "Installed apps" entry and Start menu shortcut, and the desktop's when the old one is there.
fn own_entry_and_shortcuts(
    p: &Places,
    sys: &dyn WinSys,
    version: &str,
    date: &str,
) -> Result<(), String> {
    let size = crate::setup::engine::installed_size(&p.new_prog);
    sys.write_entry(
        plan::TEST_UNINSTALL_KEY,
        &plan::entry_values(&p.new_prog, version, size, date),
    )?;
    sys.shortcut(&p.start_menu.join(plan::TEST_SHORTCUT), &p.new_exe())?;
    if p.desktop.join(plan::STABLE_SHORTCUT).is_file()
        || p.desktop.join(plan::TEST_SHORTCUT).is_file()
    {
        sys.shortcut(&p.desktop.join(plan::TEST_SHORTCUT), &p.new_exe())?;
    }
    Ok(())
}

/// Whether a shell link names `dir` (its path in the link's ANSI or UTF-16 strings, case aside).
fn link_names(link: &Path, dir: &Path) -> bool {
    let Ok(bytes) = fs::read(link) else {
        return false;
    };
    let want = dir.to_string_lossy().to_lowercase();
    let ansi: String = bytes
        .iter()
        .map(|&b| char::from(b))
        .collect::<String>()
        .to_lowercase();
    let utf16: String = String::from_utf16_lossy(
        &bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect::<Vec<u16>>(),
    )
    .to_lowercase();
    let utf16_odd: String = String::from_utf16_lossy(
        &bytes[1.min(bytes.len())..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect::<Vec<u16>>(),
    )
    .to_lowercase();
    ansi.contains(&want) || utf16.contains(&want) || utf16_odd.contains(&want)
}

/// Part 2, in the new place: `Ok` once nothing of the old place is left (or what is left is a production install's),
/// `Err` while something must wait (Steam running, a file in use): the step is tried again at the next start.
pub fn clean_up(p: &Places, sys: &dyn WinSys, version: &str, date: &str) -> Result<String, String> {
    let moved = p.old_prog.join(MOVED).is_file() || p.old_data.join(MOVED).is_file();
    if !moved {
        return Ok("testsplit: nothing of the old place to clean up".into());
    }
    own_entry_and_shortcuts(p, sys, version, date)?;
    let mut said = Vec::new();
    // Production installed meanwhile (its program in the old folder, or its entry naming a production program
    // elsewhere): its folder, entry, shortcuts and data are never touched.
    let production =
        |dir: &Path| core::exe_identity(&dir.join(plan::EXE)) == Some(identity::STABLE.channel);
    let entry = sys.entry_dir(plan::STABLE_UNINSTALL_KEY);
    let production_here = entry.as_deref().is_some_and(production) || production(&p.old_prog);
    if p.old_prog.exists() && !production(&p.old_prog) {
        said.push(sys.steam(&p.old_exe(), &p.new_exe())?);
        if entry.as_deref().is_some_and(|d| same_path(d, &p.old_prog)) {
            sys.remove_entry(plan::STABLE_UNINSTALL_KEY)?;
        }
        for at in [&p.start_menu, &p.desktop] {
            let link = at.join(plan::STABLE_SHORTCUT);
            if link_names(&link, &p.old_prog) {
                fs::remove_file(&link).map_err(|e| io("remove", &link, e))?;
            }
        }
        fs::remove_dir_all(&p.old_prog).map_err(|e| io("remove", &p.old_prog, e))?;
        said.push(format!("testsplit: {} is gone", p.old_prog.display()));
    } else if p.old_prog.exists() {
        said.push(format!(
            "testsplit: {} holds a production install now: left alone",
            p.old_prog.display()
        ));
    }
    if p.old_data.join(MOVED).is_file() {
        if production_here {
            said.push(format!(
                "testsplit: a production install uses {}: left alone",
                p.old_data.display()
            ));
        } else {
            // Nobody holds the old data folder (a launcher of the old place would): then it goes.
            match pgl_core::Layout::new(&p.old_data).lock() {
                Ok(lock) => drop(lock),
                Err(e) => return Err(format!("testsplit: {}: {e}", p.old_data.display())),
            }
            fs::remove_dir_all(&p.old_data).map_err(|e| io("remove", &p.old_data, e))?;
            said.push(format!("testsplit: {} is gone", p.old_data.display()));
        }
    }
    // The old place is done with: the copy marks go (they only told an unfinished copy from a finished one).
    for dir in [&p.new_prog, &p.new_data] {
        let _ = fs::remove_file(dir.join(COPIED));
    }
    Ok(said.join("; "))
}

/// The old place's places, seen from the new program folder `new_prog` (its sibling).
pub fn places_from_new(
    new_prog: &Path,
    local_app_data: &Path,
    start_menu: &Path,
    desktop: &Path,
) -> Places {
    let old = new_prog
        .parent()
        .unwrap_or(Path::new(""))
        .join(identity::STABLE.windows_dir);
    Places::new(&old, local_app_data, start_menu, desktop)
}

/// Windows' side.
#[cfg(windows)]
pub mod real {
    use super::*;
    use crate::setup::sys;

    pub(crate) struct Sys {
        pub(crate) steam_env: crate::backend::steam::SteamEnv,
    }

    impl WinSys for Sys {
        fn entry_dir(&self, key: &str) -> Option<PathBuf> {
            sys::entry_dir(key)
        }
        fn write_entry(&self, key: &str, values: &[(&'static str, Value)]) -> Result<(), String> {
            sys::write_entry_at(key, values)
        }
        fn remove_entry(&self, key: &str) -> Result<(), String> {
            sys::remove_entry_at(key)
        }
        fn shortcut(&self, at: &Path, target: &Path) -> Result<(), String> {
            sys::shortcut(at, target)
        }
        fn steam(&self, legacy: &Path, exe: &Path) -> Result<String, String> {
            crate::backend::steam::migrate_legacy_entry(&self.steam_env, &[legacy], exe)
        }
    }

    /// `%LOCALAPPDATA%` as the data folder reads it (the variable first, as `Layout::from_env`).
    pub fn local_app_data() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(sys::local_app_data)
    }

    pub fn places_for_old(old_prog: &Path) -> Option<Places> {
        Some(Places::new(
            old_prog,
            &local_app_data()?,
            &sys::start_menu()?,
            &sys::desktop()?,
        ))
    }

    pub fn places_for_new(new_prog: &Path) -> Option<Places> {
        Some(places_from_new(
            new_prog,
            &local_app_data()?,
            &sys::start_menu()?,
            &sys::desktop()?,
        ))
    }

    pub fn today() -> String {
        let days = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| (d.as_secs() / 86_400) as i64)
            .unwrap_or(0);
        plan::yyyymmdd(days)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[test]
    fn the_places_name_plain_paths() {
        // A canonical Windows path carries `\\?\`; the entry and the shortcuts must not (a link refuses it).
        assert_eq!(
            plain(Path::new(
                r"\\?\C:\Users\a\Programs\Playergency Launcher Test"
            )),
            PathBuf::from(r"C:\Users\a\Programs\Playergency Launcher Test")
        );
        let unc = Path::new(r"\\?\UNC\server\share\x");
        assert_eq!(plain(unc), unc.to_path_buf());
        assert_eq!(plain(Path::new("/tmp/x")), PathBuf::from("/tmp/x"));
    }

    #[derive(Default)]
    struct Fake {
        entries: RefCell<BTreeMap<String, PathBuf>>,
        steam_runs: bool,
        steam_calls: RefCell<Vec<(PathBuf, PathBuf)>>,
    }

    impl WinSys for Fake {
        fn entry_dir(&self, key: &str) -> Option<PathBuf> {
            self.entries.borrow().get(key).cloned()
        }
        fn write_entry(&self, key: &str, values: &[(&'static str, Value)]) -> Result<(), String> {
            let dir = values
                .iter()
                .find_map(|(k, v)| match (k, v) {
                    (&"InstallLocation", Value::Str(s)) => Some(PathBuf::from(s)),
                    _ => None,
                })
                .ok_or("no InstallLocation")?;
            self.entries.borrow_mut().insert(key.into(), dir);
            Ok(())
        }
        fn remove_entry(&self, key: &str) -> Result<(), String> {
            self.entries.borrow_mut().remove(key);
            Ok(())
        }
        fn shortcut(&self, at: &Path, target: &Path) -> Result<(), String> {
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, target.to_string_lossy().as_bytes()).map_err(|e| e.to_string())
        }
        fn steam(&self, legacy: &Path, exe: &Path) -> Result<String, String> {
            if self.steam_runs {
                return Err("Steam runs".into());
            }
            self.steam_calls
                .borrow_mut()
                .push((legacy.to_path_buf(), exe.to_path_buf()));
            Ok("steam: rewritten".into())
        }
    }

    fn mark(channel: &str) -> String {
        format!("MZ...pgl-identity-is-{channel}...")
    }

    /// A test.11 swapped into the old place by an old updater: program folder, entry, shortcuts, data.
    fn old_place(root: &Path, sys: &Fake) -> Places {
        let p = Places::new(
            &root.join("Local/Programs/Playergency Launcher"),
            &root.join("Local"),
            &root.join("Start"),
            &root.join("Desktop"),
        );
        fs::create_dir_all(p.old_prog.join(".update")).unwrap();
        fs::create_dir_all(p.old_prog.join("media")).unwrap();
        fs::write(p.old_exe(), mark("test")).unwrap();
        fs::write(
            p.old_prog.join(plan::RECORD),
            "kind = \"own\"\nchannel = \"test\"\n",
        )
        .unwrap();
        fs::write(p.old_prog.join("media/a-still-1.png"), b"still").unwrap();
        fs::write(p.old_prog.join(".update/state.json"), b"{}").unwrap();
        fs::create_dir_all(p.old_data.join("instances/w")).unwrap();
        fs::write(p.old_data.join("instances/w/level.dat"), b"world").unwrap();
        fs::write(p.old_data.join("accounts.toml"), b"acct").unwrap();
        fs::write(p.old_data.join(LOCK), b"").unwrap();
        sys.entries
            .borrow_mut()
            .insert(plan::STABLE_UNINSTALL_KEY.into(), p.old_prog.clone());
        for at in [&p.start_menu, &p.desktop] {
            fs::create_dir_all(at).unwrap();
            // A shell link names its target in UTF-16.
            let utf16: Vec<u8> = p
                .old_exe()
                .to_string_lossy()
                .encode_utf16()
                .flat_map(|u| u.to_le_bytes())
                .collect();
            fs::write(at.join(plan::STABLE_SHORTCUT), utf16).unwrap();
        }
        p
    }

    #[test]
    fn the_old_place_is_copied_switched_and_then_emptied() {
        let d = tempfile::tempdir().unwrap();
        let sys = Fake::default();
        let p = old_place(d.path(), &sys);
        assert_eq!(
            copy_out(&p, &sys, "1.0.0-test.11", "20261219"),
            Start::Run(p.new_exe())
        );
        // The copies are the originals, the lock file aside; the switch is committed in both old folders.
        assert_eq!(
            fs::read(p.new_data.join("instances/w/level.dat")).unwrap(),
            b"world"
        );
        assert!(!p.new_data.join(LOCK).exists());
        assert_eq!(fs::read(p.new_exe()).unwrap(), mark("test").as_bytes());
        assert!(p.new_prog.join("media/a-still-1.png").is_file());
        assert!(p.old_prog.join(MOVED).is_file() && p.old_data.join(MOVED).is_file());
        // The test build's own entry and shortcuts name the new folder.
        assert_eq!(
            sys.entry_dir(plan::TEST_UNINSTALL_KEY),
            Some(p.new_prog.clone())
        );
        assert!(p.start_menu.join(plan::TEST_SHORTCUT).is_file());
        assert!(p.desktop.join(plan::TEST_SHORTCUT).is_file());
        // A second start of the old place only hands over.
        assert_eq!(
            copy_out(&p, &sys, "1.0.0-test.11", "20261219"),
            Start::Run(p.new_exe())
        );

        // The new place's first start: Steam's entry, the old entry, shortcuts and folders go.
        let said = clean_up(&p, &sys, "1.0.0-test.11", "20261219").unwrap();
        assert!(said.contains("is gone"), "{said}");
        assert!(!p.old_prog.exists() && !p.old_data.exists());
        assert!(!p.new_prog.join(COPIED).exists() && !p.new_data.join(COPIED).exists());
        assert!(p.new_exe().is_file(), "the new place keeps everything else");
        assert_eq!(sys.entry_dir(plan::STABLE_UNINSTALL_KEY), None);
        assert!(!p.start_menu.join(plan::STABLE_SHORTCUT).exists());
        assert!(!p.desktop.join(plan::STABLE_SHORTCUT).exists());
        assert_eq!(*sys.steam_calls.borrow(), vec![(p.old_exe(), p.new_exe())]);
        assert_eq!(
            sys.entry_dir(plan::TEST_UNINSTALL_KEY),
            Some(p.new_prog.clone())
        );
        // Done: nothing more.
        assert!(clean_up(&p, &sys, "1.0.0-test.11", "20261219").is_ok());
    }

    #[test]
    fn steam_running_holds_the_clean_up_back_and_nothing_old_goes() {
        let d = tempfile::tempdir().unwrap();
        let sys = Fake {
            steam_runs: true,
            ..Fake::default()
        };
        let p = old_place(d.path(), &sys);
        assert_eq!(copy_out(&p, &sys, "v", "d"), Start::Run(p.new_exe()));
        assert!(clean_up(&p, &sys, "v", "d").is_err());
        assert!(p.old_prog.exists() && p.old_data.exists());
        assert_eq!(
            sys.entry_dir(plan::STABLE_UNINSTALL_KEY),
            Some(p.old_prog.clone())
        );
    }

    #[test]
    fn a_taken_new_folder_or_a_foreign_program_defers_and_copies_nothing() {
        let d = tempfile::tempdir().unwrap();
        let sys = Fake::default();
        let p = old_place(d.path(), &sys);
        fs::create_dir_all(&p.new_data).unwrap();
        fs::write(p.new_data.join("someone's"), b"x").unwrap();
        assert!(matches!(copy_out(&p, &sys, "v", "d"), Start::Deferred(_)));
        assert!(!p.old_prog.join(MOVED).exists() && !p.old_data.join(MOVED).exists());
        assert_eq!(fs::read(p.new_data.join("someone's")).unwrap(), b"x");
        // Production's program in the old folder: never copied as ours.
        fs::remove_dir_all(&p.new_data).unwrap();
        fs::write(p.old_exe(), mark("stable")).unwrap();
        assert!(matches!(copy_out(&p, &sys, "v", "d"), Start::Deferred(_)));
    }

    #[test]
    fn an_unfinished_copy_is_made_again() {
        let d = tempfile::tempdir().unwrap();
        let sys = Fake::default();
        let p = old_place(d.path(), &sys);
        // A copy finished but never switched (the start was cut short), and the old place changed since.
        fs::create_dir_all(&p.new_data).unwrap();
        fs::write(p.new_data.join(COPIED), b"").unwrap();
        fs::write(p.new_data.join("accounts.toml"), b"old").unwrap();
        fs::create_dir_all(p.new_prog.with_file_name("Playergency Launcher Test.part")).unwrap();
        assert_eq!(copy_out(&p, &sys, "v", "d"), Start::Run(p.new_exe()));
        assert_eq!(fs::read(p.new_data.join("accounts.toml")).unwrap(), b"acct");
        assert!(
            !p.new_prog
                .with_file_name("Playergency Launcher Test.part")
                .exists()
        );
    }

    #[test]
    fn a_production_install_made_meanwhile_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let sys = Fake::default();
        let p = old_place(d.path(), &sys);
        assert_eq!(copy_out(&p, &sys, "v", "d"), Start::Run(p.new_exe()));
        // Production's setup put its program into the old folder (its entry, its shortcut, its data folder).
        fs::write(p.old_exe(), mark("stable")).unwrap();
        let said = clean_up(&p, &sys, "v", "d").unwrap();
        assert!(said.contains("left alone"), "{said}");
        assert!(p.old_exe().is_file() && p.old_data.exists());
        assert_eq!(
            sys.entry_dir(plan::STABLE_UNINSTALL_KEY),
            Some(p.old_prog.clone())
        );
        assert!(p.start_menu.join(plan::STABLE_SHORTCUT).is_file());
        assert!(sys.steam_calls.borrow().is_empty());
    }

    #[test]
    fn a_shortcut_naming_another_folder_is_never_removed() {
        let d = tempfile::tempdir().unwrap();
        let sys = Fake::default();
        let p = old_place(d.path(), &sys);
        fs::write(
            p.desktop.join(plan::STABLE_SHORTCUT),
            b"D:\\Games\\Playergency Launcher\\x.exe",
        )
        .unwrap();
        assert_eq!(copy_out(&p, &sys, "v", "d"), Start::Run(p.new_exe()));
        clean_up(&p, &sys, "v", "d").unwrap();
        assert!(p.desktop.join(plan::STABLE_SHORTCUT).is_file());
        assert!(!p.start_menu.join(plan::STABLE_SHORTCUT).exists());
    }

    #[test]
    fn a_fresh_install_has_nothing_to_clean_up() {
        let d = tempfile::tempdir().unwrap();
        let sys = Fake::default();
        let p = places_from_new(
            &d.path().join("Programs/Playergency Launcher Test"),
            &d.path().join("Local"),
            &d.path().join("Start"),
            &d.path().join("Desktop"),
        );
        assert!(p.old_prog.ends_with("Programs/Playergency Launcher"));
        assert!(clean_up(&p, &sys, "v", "d").is_ok());
        assert!(sys.entries.borrow().is_empty());
    }
}
