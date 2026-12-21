//! The test build's move out of the production launcher's place.
//!
//! Until 1.0.0-test.11 the test installs lived where production lives (`~/.local/share/playergency-launcher`,
//! `%LOCALAPPDATA%\Playergency Launcher`). From test.11 on the test build has its own place
//! ([`crate::identity::TEST`]). An OLD test updater still downloads test.11 into the old place (its contract is frozen:
//! verify, download, swap at the next start), so the new program moves itself: this module is that move's file work,
//! with every root injectable for tests.
//!
//! - [`legacy_root`]: whether the running program is such an old-place test install (then the data root stays there
//!   until the move, so the start guard, the health mark and the worker run as before);
//! - [`move_root`]: one atomic step on Linux (`renameat2(RENAME_EXCHANGE)` with a prepared folder, so the old path is
//!   never missing: it becomes a folder holding only a forwarding link to the new program, which keeps the old menu
//!   entry and Steam shortcut working until they are rewritten); refused while anything runs from the old place or
//!   the new place is taken;
//! - [`retire_forward`]: once nothing names the old path any more, the forwarding link and the then empty folders go,
//!   so the production place is empty for a later production install.
//!
//! Windows cannot move the folder of a running program, so there the move is a copy ([`copy_tree`], checked by
//! [`same_tree`]) into the test build's own folders, then a start from there, then the old folders' removal
//! (`pgl_app::testsplit_win`); [`windows_legacy_data`] and [`exe_identity`] tell what is the test build's own.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::identity::{self, Identity};

/// The program's file name in an install's `bin/` (both identities).
#[cfg(not(windows))]
pub const EXE: &str = "playergency-launcher";
#[cfg(windows)]
pub const EXE: &str = "playergency-launcher.exe";

/// The data roots of both identities on Linux: `$XDG_DATA_HOME/<dir>`, else `$HOME/.local/share/<dir>`.
pub fn linux_root(id: Identity, get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let absolute = |k: &str| get(k).filter(|v| Path::new(v).is_absolute());
    if let Some(xdg) = absolute("XDG_DATA_HOME") {
        return Some(PathBuf::from(xdg).join(id.data_dir));
    }
    absolute("HOME").map(|h| PathBuf::from(h).join(".local/share").join(id.data_dir))
}

/// An install record's `key = "value"` (install.sh's and the Windows setup's `install.toml`).
pub fn record_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
    })
}

/// Whether `bin` holds an own install of the test channel (`install.toml`: `kind = "own"`, `channel = "test"`).
pub fn is_test_install(bin: &Path) -> bool {
    fs::read_to_string(bin.join("install.toml")).is_ok_and(|t| {
        record_value(&t, "kind").as_deref() == Some("own")
            && record_value(&t, "channel").as_deref() == Some("test")
    })
}

/// Windows: the old place's data root when this program is a test build running as the old place's own install: its
/// program folder is named as production's (`Programs\Playergency Launcher`, setup always names it so) and holds an
/// own install record, and `PGL_HOME` is not set. `None` otherwise, the production build above all.
pub fn windows_legacy_data(
    id: Identity,
    get: &dyn Fn(&str) -> Option<String>,
    exe: &Path,
) -> Option<PathBuf> {
    if !id.is_test() || get("PGL_HOME").is_some_and(|v| Path::new(&v).is_absolute()) {
        return None;
    }
    let dir = exe.parent()?;
    let named = dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(identity::STABLE.windows_dir));
    if !named || !is_own_install(dir) {
        return None;
    }
    get("LOCALAPPDATA")
        .filter(|v| Path::new(v).is_absolute())
        .map(|d| PathBuf::from(d).join(identity::STABLE.windows_dir))
}

/// Which identity a program file is: the channel whose mark (`identity::MARK`) it carries, `None` for neither (a
/// version from before the two identities, 1.0.0-test.10 and older). The marks are put together at run time, so this
/// code never carries the other identity's mark itself.
pub fn exe_identity(exe: &Path) -> Option<&'static str> {
    let bytes = fs::read(exe).ok()?;
    let has = |channel: &str| {
        // Neither mark is a prefix of the other, so a plain search is enough.
        let needle = format!("pgl-identity-is-{channel}").into_bytes();
        bytes.windows(needle.len()).any(|w| w == needle)
    };
    [identity::TEST.channel, identity::STABLE.channel]
        .into_iter()
        .find(|c| has(c))
}

/// Copies the folder `from` to `to` (which must not exist), every file and folder, leaving out the names in `skip`
/// at the top (a held lock file). Links are not followed (none in our folders; one is refused).
pub fn copy_tree(from: &Path, to: &Path, skip: &[&str]) -> io::Result<u64> {
    fs::create_dir_all(to)?;
    let mut bytes = 0;
    for e in fs::read_dir(from)? {
        let e = e?;
        let name = e.file_name();
        if skip.iter().any(|s| name == std::ffi::OsStr::new(s)) {
            continue;
        }
        let kind = e.file_type()?;
        let (src, dst) = (e.path(), to.join(&name));
        if kind.is_dir() {
            bytes += copy_tree(&src, &dst, &[])?;
        } else if kind.is_file() {
            bytes += fs::copy(&src, &dst)?;
        } else {
            return Err(io::Error::other(format!(
                "{}: a link, not copied",
                src.display()
            )));
        }
    }
    Ok(bytes)
}

/// Whether `copy` holds exactly `orig`'s files (names, sizes and bytes), `skip` aside at the top.
pub fn same_tree(orig: &Path, copy: &Path, skip: &[&str]) -> io::Result<bool> {
    fn list(
        root: &Path,
        at: &Path,
        skip: &[&str],
        out: &mut Vec<(PathBuf, bool)>,
    ) -> io::Result<()> {
        for e in fs::read_dir(at)? {
            let e = e?;
            if at == root
                && skip
                    .iter()
                    .any(|s| e.file_name() == std::ffi::OsStr::new(s))
            {
                continue;
            }
            let rel = e
                .path()
                .strip_prefix(root)
                .map_err(io::Error::other)?
                .to_path_buf();
            let dir = e.file_type()?.is_dir();
            out.push((rel, dir));
            if dir {
                list(root, &e.path(), skip, out)?;
            }
        }
        Ok(())
    }
    let (mut a, mut b) = (Vec::new(), Vec::new());
    list(orig, orig, skip, &mut a)?;
    list(copy, copy, skip, &mut b)?;
    a.sort();
    b.sort();
    if a != b {
        return Ok(false);
    }
    for (rel, dir) in &a {
        if *dir {
            continue;
        }
        let (x, y) = (orig.join(rel), copy.join(rel));
        if fs::metadata(&x)?.len() != fs::metadata(&y)?.len() || !same_bytes(&x, &y)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    use std::io::Read as _;
    let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
    let (mut x, mut y) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(b.read(&mut y)? == 0);
        }
        let mut got = 0;
        while got < n {
            let m = b.read(&mut y[got..n])?;
            if m == 0 {
                return Ok(false);
            }
            got += m;
        }
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

/// Whether `bin` holds an own install (`install.toml`: `kind = "own"`).
fn is_own_install(bin: &Path) -> bool {
    fs::read_to_string(bin.join("install.toml"))
        .is_ok_and(|t| record_value(&t, "kind").as_deref() == Some("own"))
}

/// Linux: the old place's root when this program is a test build running as the old place's own install (`exe` is
/// `<production root>/bin/playergency-launcher` itself, not a link to elsewhere), and `PGL_HOME` is not set (an
/// explicit data folder is never moved). The record's channel is not asked: a test build only gets there through an
/// older version following the test channel (its record's, or Ustawienia's „Testowy”), since production builds read
/// the stable channel only and install.sh puts a test build in its own place. `None` for everything else, the
/// production build above all: it never reads a test record as its own.
pub fn legacy_root(
    id: Identity,
    get: &dyn Fn(&str) -> Option<String>,
    exe: &Path,
) -> Option<PathBuf> {
    if !id.is_test() || get("PGL_HOME").is_some_and(|v| Path::new(&v).is_absolute()) {
        return None;
    }
    let legacy = linux_root(identity::STABLE, get)?;
    let bin = legacy.join("bin");
    let own = bin.join(EXE);
    let is_file = fs::symlink_metadata(&own).is_ok_and(|m| m.file_type().is_file());
    let same = own.canonicalize().ok()? == exe.canonicalize().ok()?;
    (is_file && same && is_own_install(&bin)).then_some(legacy)
}

/// What [`move_root`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moved {
    /// The data is in the new place; the old path holds the forwarding link.
    Done,
    /// Nothing changed; why (for the log). Tried again at the next start.
    Deferred(String),
}

/// The forwarding link's target in the old place: the new place's program.
fn forward_target(new_root: &Path) -> PathBuf {
    new_root.join("bin").join(EXE)
}

/// Whether `dir` is a prepared forwarding folder: only `bin/<exe>`, a link to `target`.
fn is_forward_dir(dir: &Path, target: &Path) -> bool {
    let only = |d: &Path, name: &str| {
        fs::read_dir(d).is_ok_and(|r| {
            let names: Vec<_> = r.filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
            names.len() == 1 && names[0] == name
        })
    };
    only(dir, "bin")
        && only(&dir.join("bin"), EXE)
        && fs::read_link(dir.join("bin").join(EXE)).is_ok_and(|t| t == target)
}

/// Whether `dir` is an empty folder.
fn is_empty_dir(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut r| r.next().is_none())
}

/// Processes other than `self_pid` and its ancestors whose working folder or program is under `root` (a game started
/// from an instance, its java from `runtimes/`, a launcher of the old version): their pids. The ancestors never count:
/// Steam starts a shortcut with its StartDir (`<old>/bin`) as the working folder of its reaper, a terminal may sit
/// there, and a folder that is a working folder moves with it. Linux `/proc`; elsewhere none are seen.
pub fn users_of(root: &Path, self_pid: u32) -> Vec<u32> {
    let Ok(root) = root.canonicalize() else {
        return Vec::new();
    };
    let Ok(procs) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let ancestors = ancestors(self_pid);
    procs
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|&pid| pid != self_pid && !ancestors.contains(&pid))
        .filter(|pid| {
            ["cwd", "exe"].iter().any(|f| {
                fs::read_link(format!("/proc/{pid}/{f}")).is_ok_and(|p| p.starts_with(&root))
            })
        })
        .collect()
}

/// A process's parent (`/proc/<pid>/stat`'s fourth field, after the command name in parentheses).
fn parent_of(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

/// `pid`'s parent, its parent and so on, up to (not including) pid 0.
fn ancestors(pid: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut at = pid;
    while let Some(p) = parent_of(at).filter(|&p| p != 0 && !out.contains(&p)) {
        out.push(p);
        at = p;
    }
    out
}

/// Moves the old place's test install (`old`) to the test build's own place (`new`), on one filesystem, at a start
/// before the window (the caller holds the old place's lock, whose open file moves with the folder).
///
/// Refused (nothing changed) while another process runs from the old place (a game: `busy` lists them), and while the
/// new place holds anything but an empty folder or our own prepared forwarding folder from an interrupted move. On
/// Linux the move is ONE `renameat2(RENAME_EXCHANGE)`: the new place is first made a folder holding only
/// `bin/playergency-launcher` → `<new>/bin/playergency-launcher`, then the two swap, so the old path never stops
/// resolving to a program and the data is never in two places. A filesystem without the exchange falls back to a
/// rename and then the link (a window of microseconds without the old path).
pub fn move_root(old: &Path, new: &Path, busy: &[u32]) -> io::Result<Moved> {
    if !busy.is_empty() {
        return Ok(Moved::Deferred(format!(
            "{} is in use by process(es) {busy:?}",
            old.display()
        )));
    }
    if !old.is_dir() {
        return Ok(Moved::Deferred(format!("{} is not there", old.display())));
    }
    let target = forward_target(new);
    if fs::symlink_metadata(new).is_ok() {
        if is_empty_dir(new) {
            fs::remove_dir(new)?;
        } else if is_forward_dir(new, &target) {
            // Prepared by an interrupted move, never exchanged: made again below.
            fs::remove_file(new.join("bin").join(EXE))?;
            fs::remove_dir(new.join("bin"))?;
            fs::remove_dir(new)?;
        } else {
            return Ok(Moved::Deferred(format!(
                "{} is already there; the install in {} stays where it is",
                new.display(),
                old.display()
            )));
        }
    }
    prepare_forward(new, &target)?;
    match exchange(old, new) {
        Ok(()) => {}
        Err(e) if exchange_unsupported(&e) => {
            // The plain way: the prepared folder goes, the data moves, the link is made in the old place.
            fs::remove_file(new.join("bin").join(EXE))?;
            fs::remove_dir(new.join("bin"))?;
            fs::remove_dir(new)?;
            fs::rename(old, new)?;
            prepare_forward(old, &target)?;
        }
        Err(e) => {
            let _ = fs::remove_file(new.join("bin").join(EXE));
            let _ = fs::remove_dir(new.join("bin"));
            let _ = fs::remove_dir(new);
            return Err(e);
        }
    }
    let _ = crate::os::sync_path(new.parent().unwrap_or(new));
    Ok(Moved::Done)
}

/// A folder `dir` (0700) holding only `bin/<exe>` → `target`.
fn prepare_forward(dir: &Path, target: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use crate::os::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(dir)?;
        fs::DirBuilder::new().mode(0o700).create(dir.join("bin"))?;
        std::os::unix::fs::symlink(target, dir.join("bin").join(EXE))
    }
    #[cfg(not(unix))]
    {
        let _ = (dir, target);
        Err(io::Error::other("no forwarding link on this system"))
    }
}

#[cfg(target_os = "linux")]
fn exchange(a: &Path, b: &Path) -> io::Result<()> {
    use crate::os::rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE).map_err(io::Error::from)
}

#[cfg(not(target_os = "linux"))]
fn exchange(_a: &Path, _b: &Path) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

fn exchange_unsupported(e: &io::Error) -> bool {
    // EINVAL: the filesystem has no exchange; ENOSYS: an old kernel.
    e.kind() == io::ErrorKind::Unsupported || matches!(e.raw_os_error(), Some(22) | Some(38))
}

/// Whether the old place holds only our forwarding link (to `new`'s program).
pub fn is_forward(old: &Path, new: &Path) -> bool {
    is_forward_dir(old, &forward_target(new))
}

/// The old place's forwarding link and folders go, once nothing names the old path any more (menu entry and Steam
/// shortcut rewritten). Only our own link: a folder with anything else (a production install made meanwhile) is
/// left exactly as it is. Returns whether the old place is now gone.
pub fn retire_forward(old: &Path, new: &Path) -> io::Result<bool> {
    if fs::symlink_metadata(old).is_err() {
        return Ok(true);
    }
    if !is_forward(old, new) {
        return Ok(false);
    }
    fs::remove_file(old.join("bin").join(EXE))?;
    fs::remove_dir(old.join("bin"))?;
    fs::remove_dir(old)?;
    Ok(true)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn vars(home: &Path) -> impl Fn(&str) -> Option<String> {
        let home = home.to_string_lossy().into_owned();
        move |k: &str| (k == "HOME").then(|| home.clone())
    }

    /// An old-place test install: program, record, some data.
    fn old_install(home: &Path, channel: &str) -> PathBuf {
        let root = home.join(".local/share/playergency-launcher");
        fs::create_dir_all(root.join("bin")).expect("test");
        fs::create_dir_all(root.join("instances/a")).expect("test");
        fs::write(root.join("bin").join(EXE), b"program").expect("test");
        fs::write(
            root.join("bin/install.toml"),
            format!("kind = \"own\"\nchannel = \"{channel}\"\ninstalled = \"1.0.0-test.10\"\n"),
        )
        .expect("test");
        fs::write(root.join("instances/a/world"), b"world").expect("test");
        root
    }

    fn test_root(home: &Path) -> PathBuf {
        home.join(".local/share/playergency-launcher-test")
    }

    #[test]
    fn recognises_only_the_old_place_s_own_install_running_the_test_build() {
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let exe = old.join("bin").join(EXE);
        let get = vars(d.path());
        assert_eq!(legacy_root(identity::TEST, &get, &exe), Some(old.clone()));
        // The production build never takes it as its own to move.
        assert_eq!(legacy_root(identity::STABLE, &get, &exe), None);
        // Another program (a copy elsewhere) is not that install.
        let other = d.path().join("elsewhere");
        fs::write(&other, b"program").expect("test");
        assert_eq!(legacy_root(identity::TEST, &get, &other), None);
        // PGL_HOME: never moved.
        let with_home = |k: &str| match k {
            "PGL_HOME" => Some("/somewhere".to_string()),
            k => get(k),
        };
        assert_eq!(legacy_root(identity::TEST, &with_home, &exe), None);
        // The test build running there came through the test channel, also of a record that says stable (an older
        // version switched to „Testowy” in Ustawienia): it is moved.
        fs::write(
            old.join("bin/install.toml"),
            "kind = \"own\"\nchannel = \"stable\"\n",
        )
        .expect("test");
        assert_eq!(legacy_root(identity::TEST, &get, &exe), Some(old.clone()));
        // An install of no record of ours (a hand copy) is never taken.
        fs::write(old.join("bin/install.toml"), "kind = \"unmanaged\"\n").expect("test");
        assert_eq!(legacy_root(identity::TEST, &get, &exe), None);
    }

    #[test]
    fn moves_in_one_step_and_leaves_only_a_forward() {
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let new = test_root(d.path());
        assert_eq!(move_root(&old, &new, &[]).expect("test"), Moved::Done);
        assert_eq!(
            fs::read(new.join("instances/a/world")).expect("test"),
            b"world"
        );
        assert_eq!(
            fs::read(new.join("bin").join(EXE)).expect("test"),
            b"program"
        );
        assert!(is_test_install(&new.join("bin")));
        // The old path still starts the program, through the link only.
        assert!(is_forward(&old, &new));
        assert_eq!(
            fs::read(old.join("bin").join(EXE)).expect("test"),
            b"program"
        );
        // Once nothing names it, it goes and the production place is empty.
        assert!(retire_forward(&old, &new).expect("test"));
        assert!(!old.exists());
        assert!(retire_forward(&old, &new).expect("test"), "idempotent");
    }

    #[test]
    fn a_taken_target_defers_and_changes_nothing() {
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let new = test_root(d.path());
        fs::create_dir_all(new.join("instances")).expect("test");
        assert!(matches!(
            move_root(&old, &new, &[]).expect("test"),
            Moved::Deferred(_)
        ));
        assert_eq!(
            fs::read(old.join("instances/a/world")).expect("test"),
            b"world"
        );
        assert!(new.join("instances").is_dir());
        assert!(!new.join("bin").exists());
    }

    #[test]
    fn an_empty_target_folder_is_taken() {
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let new = test_root(d.path());
        fs::create_dir_all(&new).expect("test");
        assert_eq!(move_root(&old, &new, &[]).expect("test"), Moved::Done);
        assert!(new.join("instances/a/world").is_file());
    }

    #[test]
    fn a_running_game_defers() {
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let new = test_root(d.path());
        assert!(matches!(
            move_root(&old, &new, &[4242]).expect("test"),
            Moved::Deferred(_)
        ));
        assert!(old.join("instances/a/world").is_file());
        assert!(!new.exists());
    }

    #[test]
    fn finds_a_process_working_in_the_old_place() {
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .current_dir(old.join("instances/a"))
            .spawn()
            .expect("test");
        let users = users_of(&old, std::process::id());
        child.kill().expect("test");
        let _ = child.wait();
        assert!(users.contains(&child.id()), "{users:?}");
        // Itself is never counted.
        assert!(!users.contains(&std::process::id()));
    }

    #[test]
    fn the_launcher_s_own_ancestors_working_in_the_old_place_never_count() {
        // Steam's reaper (the launcher's parent) works in the shortcut's StartDir, `<old>/bin`.
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let mut parent = std::process::Command::new("sh")
            .args(["-c", "sleep 30; true"])
            .current_dir(old.join("bin"))
            .spawn()
            .expect("test");
        let sh = parent.id();
        let mut child = None;
        for _ in 0..200 {
            child = fs::read_dir("/proc")
                .expect("test")
                .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
                .find(|&p| parent_of(p) == Some(sh));
            if child.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let child = child.expect("sleep under sh");
        assert!(ancestors(child).contains(&sh));
        // Seen from the child (the launcher), its parent working in the old place is not a user …
        let from_child = users_of(&old, child);
        // … seen from elsewhere it is.
        let from_here = users_of(&old, std::process::id());
        parent.kill().expect("test");
        let _ = parent.wait();
        let _ = std::process::Command::new("kill")
            .arg(child.to_string())
            .status();
        assert!(!from_child.contains(&sh), "{from_child:?}");
        assert!(from_here.contains(&sh), "{from_here:?}");
    }

    #[test]
    fn an_interrupted_move_is_finished_by_the_next_start() {
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let new = test_root(d.path());
        // Stopped after preparing, before the exchange: the old place is untouched, the prepared folder is redone.
        prepare_forward(&new, &forward_target(&new)).expect("test");
        assert_eq!(move_root(&old, &new, &[]).expect("test"), Moved::Done);
        assert!(new.join("instances/a/world").is_file());
        assert!(is_forward(&old, &new));
    }

    #[test]
    fn a_production_install_made_meanwhile_is_never_removed() {
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let new = test_root(d.path());
        assert_eq!(move_root(&old, &new, &[]).expect("test"), Moved::Done);
        // install.sh of production replaces the link with its own program.
        fs::remove_file(old.join("bin").join(EXE)).expect("test");
        fs::write(old.join("bin").join(EXE), b"production").expect("test");
        assert!(!retire_forward(&old, &new).expect("test"));
        assert_eq!(
            fs::read(old.join("bin").join(EXE)).expect("test"),
            b"production"
        );
    }

    #[test]
    fn the_fallback_without_exchange_ends_the_same() {
        let d = tempfile::tempdir().expect("test");
        let old = old_install(d.path(), "test");
        let new = test_root(d.path());
        let target = forward_target(&new);
        fs::rename(&old, &new).expect("test");
        prepare_forward(&old, &target).expect("test");
        assert!(is_forward(&old, &new));
        assert!(exchange_unsupported(&io::Error::from_raw_os_error(22)));
        assert!(!exchange_unsupported(&io::Error::from_raw_os_error(2)));
    }
}

#[cfg(test)]
mod windows_tests {
    use super::*;

    #[test]
    fn the_old_windows_place_is_known_by_its_folder_name_and_record() {
        let d = tempfile::tempdir().expect("test");
        let prog = d.path().join("Programs").join("Playergency Launcher");
        fs::create_dir_all(&prog).expect("test");
        fs::write(
            prog.join("install.toml"),
            "kind = \"own\"\nchannel = \"test\"\n",
        )
        .expect("test");
        let exe = prog.join("playergency-launcher.exe");
        let local = d.path().join("Local").to_string_lossy().into_owned();
        let get = |k: &str| (k == "LOCALAPPDATA").then(|| local.clone());
        assert_eq!(
            windows_legacy_data(identity::TEST, &get, &exe),
            Some(Path::new(&local).join("Playergency Launcher"))
        );
        // Production never; the test build's own folder never; PGL_HOME never.
        assert_eq!(windows_legacy_data(identity::STABLE, &get, &exe), None);
        let own = d.path().join("Programs").join("Playergency Launcher Test");
        fs::create_dir_all(&own).expect("test");
        fs::write(own.join("install.toml"), "kind = \"own\"\n").expect("test");
        assert_eq!(
            windows_legacy_data(identity::TEST, &get, &own.join("playergency-launcher.exe")),
            None
        );
        let with_home = |k: &str| match k {
            "PGL_HOME" => Some(local.clone()),
            k => get(k),
        };
        assert_eq!(windows_legacy_data(identity::TEST, &with_home, &exe), None);
        // A portable copy (no own record) never.
        fs::write(prog.join("install.toml"), "kind = \"unmanaged\"\n").expect("test");
        assert_eq!(windows_legacy_data(identity::TEST, &get, &exe), None);
    }

    #[test]
    fn a_program_s_identity_is_read_from_its_mark() {
        let d = tempfile::tempdir().expect("test");
        let f = d.path().join("p");
        let mark = |c: &str| format!("xx\x00pgl-identity-is-{c}Something else");
        fs::write(&f, mark("test")).expect("test");
        assert_eq!(exe_identity(&f), Some("test"));
        fs::write(&f, mark("stable")).expect("test");
        assert_eq!(exe_identity(&f), Some("stable"));
        fs::write(&f, "an older program").expect("test");
        assert_eq!(exe_identity(&f), None);
        assert_eq!(exe_identity(&d.path().join("missing")), None);
    }

    #[test]
    fn a_copied_tree_is_the_same_and_a_changed_one_is_not() {
        let d = tempfile::tempdir().expect("test");
        let a = d.path().join("a");
        fs::create_dir_all(a.join("instances/w")).expect("test");
        fs::write(a.join("instances/w/level.dat"), b"world").expect("test");
        fs::write(a.join(".lock"), b"").expect("test");
        fs::write(a.join("launcher.toml"), b"x = 1").expect("test");
        let b = d.path().join("b");
        assert_eq!(copy_tree(&a, &b, &[".lock"]).expect("test"), 10);
        assert!(!b.join(".lock").exists());
        assert!(same_tree(&a, &b, &[".lock"]).expect("test"));
        fs::write(b.join("instances/w/level.dat"), b"worle").expect("test");
        assert!(!same_tree(&a, &b, &[".lock"]).expect("test"));
        fs::write(b.join("instances/w/level.dat"), b"world").expect("test");
        fs::write(b.join("extra"), b"").expect("test");
        assert!(!same_tree(&a, &b, &[".lock"]).expect("test"));
    }
}
