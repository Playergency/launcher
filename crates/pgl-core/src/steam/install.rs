//! Finding Steam installs and accounts, and whether Steam is running or started us.

use crate::os::libc;
use crate::os::{ffi::OsStrExt, fs::MetadataExt};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    Native,
    Flatpak,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamInstall {
    pub root: PathBuf,
    pub kind: InstallKind,
}

const CANDIDATES: [(&str, InstallKind); 5] = [
    (".local/share/Steam", InstallKind::Native),
    (".steam/steam", InstallKind::Native),
    (".steam/root", InstallKind::Native),
    (
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        InstallKind::Flatpak,
    ),
    (
        ".var/app/com.valvesoftware.Steam/data/Steam",
        InstallKind::Flatpak,
    ),
];

/// Steam installs under `home`: every candidate folder that has `userdata/`, in candidate
/// order, the same folder reached twice (`~/.steam/steam` is usually a symlink) listed once.
pub fn find_installs(home: &Path) -> Vec<SteamInstall> {
    find_installs_in(CANDIDATES.iter().map(|(rel, kind)| (home.join(rel), *kind)))
}

/// Steam's folder on Windows: where the registry says (`HKCU\Software\Valve\Steam` `SteamPath`,
/// which Steam keeps with forward slashes, then the machine-wide `InstallPath`), then Steam's default folder. Pure, so
/// the order is tested on Linux; [`registry_roots`] reads the values.
pub fn windows_roots(steam_path: Option<&str>, install_path: Option<&str>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let candidates = [steam_path, install_path, Some(WINDOWS_DEFAULT_ROOT)];
    for c in candidates.into_iter().flatten() {
        let c = c.trim().replace('/', "\\");
        let c = c.trim_end_matches('\\');
        if c.is_empty() || out.iter().any(|o| o.as_os_str().eq_ignore_ascii_case(c)) {
            continue;
        }
        out.push(PathBuf::from(c));
    }
    out
}

/// Where Steam's installer puts it unless asked otherwise.
pub const WINDOWS_DEFAULT_ROOT: &str = r"C:\Program Files (x86)\Steam";

/// The registry's Steam folders, in [`windows_roots`]'s order (winsafe's safe registry calls; a missing key is
/// skipped).
#[cfg(windows)]
pub fn registry_roots() -> Vec<PathBuf> {
    use winsafe::{HKEY, RegistryValue, co};
    let read = |key: &HKEY, sub: &str, name: &str| match key.RegGetValue(
        Some(sub),
        Some(name),
        co::RRF::RT_REG_SZ,
    ) {
        Ok(RegistryValue::Sz(s)) => Some(s),
        _ => None,
    };
    let user = read(&HKEY::CURRENT_USER, r"Software\Valve\Steam", "SteamPath");
    let machine = read(
        &HKEY::LOCAL_MACHINE,
        r"SOFTWARE\WOW6432Node\Valve\Steam",
        "InstallPath",
    );
    windows_roots(user.as_deref(), machine.as_deref())
}

/// The Steam installs among `roots` (in their order): a folder with `userdata/`, the same folder reached twice listed
/// once.
pub fn find_installs_in(
    roots: impl IntoIterator<Item = (PathBuf, InstallKind)>,
) -> Vec<SteamInstall> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for (root, kind) in roots {
        if !root.join("userdata").is_dir() {
            continue;
        }
        let Ok(real) = fs::canonicalize(&root) else {
            continue;
        };
        if seen.contains(&real) {
            continue;
        }
        seen.push(real);
        out.push(SteamInstall { root, kind });
    }
    out
}

/// The account folders `userdata/<digits>`, sorted, symlinks followed (a dangling one is listed
/// so the caller reports it); `0` (no account) and anything else skipped.
pub fn user_dirs(i: &SteamInstall) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(i.root.join("userdata")) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name();
            let b = name.as_bytes();
            !b.is_empty() && b.iter().all(u8::is_ascii_digit) && b.iter().any(|&c| c != b'0')
        })
        .map(|e| e.path())
        // Symlinked account folders are followed; a dangling link is kept so that `apply`
        // reports it. Plain files are not accounts.
        .filter(|p| match fs::metadata(p) {
            Ok(m) => m.is_dir(),
            Err(_) => fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()),
        })
        .collect();
    out.sort();
    out
}

/// Our own uid without `unsafe`: the owner of `<proc_root>/self` (pass `/proc`).
pub fn current_uid(proc_root: &Path) -> Option<u32> {
    fs::metadata(proc_root.join("self")).ok().map(|m| m.uid())
}

/// Steam's command pipe, which it reads while it runs.
pub fn steam_pipe(home: &Path) -> PathBuf {
    home.join(".steam").join("steam.pipe")
}

/// Whether a Steam reads its command pipe (`<home>/.steam/steam.pipe`, the FIFO a running Steam keeps open to take
/// the arguments of a second `steam`): opened for writing without blocking, it opens only while a reader is there
/// (else ENXIO); nothing is written and it is closed at once. For a Flatpak, which sees no host process (its own
/// pid namespace) and keeps `~/.steam` read-only – opening a FIFO for writing is allowed on a read-only mount.
/// `None` when there is no pipe (no Steam ever ran) or it is not a FIFO. Checked on the AMD test machine (no Steam: ENXIO, while its
/// stale `steam.pid` named a dead pid) and on the Deck (Steam running: opens).
pub fn steam_pipe_read(home: &Path) -> Option<bool> {
    use crate::os::fs::{FileTypeExt, OpenOptionsExt};
    let pipe = steam_pipe(home);
    if !fs::metadata(&pipe).ok()?.file_type().is_fifo() {
        return None;
    }
    match fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(&pipe)
    {
        Ok(_) => Some(true),
        Err(e) if e.raw_os_error() == Some(libc::ENXIO) => Some(false),
        Err(_) => None,
    }
}

/// Whether a `steam` or `steamwebhelper` process of `uid` runs (`proc_root` is `/proc`).
/// Processes that vanish while being read are ignored.
pub fn steam_running(proc_root: &Path, uid: u32) -> bool {
    let Ok(rd) = fs::read_dir(proc_root) else {
        return false;
    };
    rd.filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name();
            let b = name.as_bytes();
            !b.is_empty() && b.iter().all(u8::is_ascii_digit)
        })
        .any(|e| {
            let dir = e.path();
            let owned = fs::metadata(&dir).is_ok_and(|m| m.uid() == uid);
            owned
                && fs::read(dir.join("comm")).is_ok_and(|c| {
                    let c = c.strip_suffix(b"\n").unwrap_or(&c);
                    c == b"steam" || c == b"steamwebhelper"
                })
        })
}

/// Whether a process's file name is Steam's client or its web helper (Windows: `steam.exe`, `steamwebhelper.exe`, any
/// case), as [`steam_running`] reads `comm` on Linux.
pub fn is_steam_exe_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "steam.exe" || n == "steamwebhelper.exe"
}

/// Whether a Steam process runs on Windows (a Toolhelp snapshot through winsafe; a snapshot that fails counts as not
/// running, as an unreadable `/proc` does).
#[cfg(windows)]
pub fn steam_running_windows() -> bool {
    use winsafe::{HPROCESSLIST, co};
    let Ok(mut list) = HPROCESSLIST::CreateToolhelp32Snapshot(co::TH32CS::SNAPPROCESS, None) else {
        return false;
    };
    list.iter_processes()
        .filter_map(|p| p.ok())
        .any(|p| is_steam_exe_name(&p.szExeFile()))
}

/// Steam's own program in an install's folder on Windows.
pub fn steam_exe(root: &Path) -> PathBuf {
    root.join("steam.exe")
}

/// Steam sets `SteamGameId` (and the overlay `SteamOverlayGameId`) for anything it starts.
pub fn launched_by_steam(env: impl Fn(&str) -> Option<String>) -> bool {
    ["SteamGameId", "SteamOverlayGameId"]
        .iter()
        .any(|k| env(k).is_some_and(|v| !v.is_empty()))
}

/// The command that starts Steam, or asks a running one to quit (`-shutdown`).
pub fn steam_command(kind: InstallKind, shutdown: bool) -> (String, Vec<String>) {
    let (program, mut args) = match kind {
        InstallKind::Native => ("steam", Vec::new()),
        InstallKind::Flatpak => (
            "flatpak",
            vec!["run".to_string(), "com.valvesoftware.Steam".to_string()],
        ),
    };
    if shutdown {
        args.push("-shutdown".to_string());
    }
    (program.to_string(), args)
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn the_command_pipe_tells_a_reader() {
        use crate::os::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(super::steam_pipe_read(tmp.path()), None, "no pipe");
        std::fs::create_dir_all(tmp.path().join(".steam")).unwrap();
        let pipe = tmp.path().join(".steam/steam.pipe");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(
            super::steam_pipe_read(tmp.path()),
            Some(false),
            "nobody reads it"
        );
        let _reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&pipe)
            .unwrap();
        assert_eq!(super::steam_pipe_read(tmp.path()), Some(true));
    }

    use super::*;
    use crate::os::fs::MetadataExt;
    use std::fs;

    fn mkdirs(p: &Path) {
        fs::create_dir_all(p).expect("mkdir");
    }

    #[cfg(unix)]
    #[test]
    fn finds_native_and_flatpak_and_dedupes_symlink() {
        let t = tempfile::tempdir().expect("tmp");
        let h = t.path();
        mkdirs(&h.join(".local/share/Steam/userdata"));
        mkdirs(&h.join(".steam"));
        std::os::unix::fs::symlink(h.join(".local/share/Steam"), h.join(".steam/steam"))
            .expect("symlink");
        std::os::unix::fs::symlink(h.join(".local/share/Steam"), h.join(".steam/root"))
            .expect("symlink");
        mkdirs(&h.join(".var/app/com.valvesoftware.Steam/data/Steam/userdata"));
        // No userdata: not an install.
        mkdirs(&h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        let found = find_installs(h);
        assert_eq!(
            found,
            [
                SteamInstall {
                    root: h.join(".local/share/Steam"),
                    kind: InstallKind::Native
                },
                SteamInstall {
                    root: h.join(".var/app/com.valvesoftware.Steam/data/Steam"),
                    kind: InstallKind::Flatpak
                },
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_only_install_is_found() {
        let t = tempfile::tempdir().expect("tmp");
        let h = t.path();
        mkdirs(&h.join("elsewhere/Steam/userdata"));
        mkdirs(&h.join(".steam"));
        std::os::unix::fs::symlink(h.join("elsewhere/Steam"), h.join(".steam/steam"))
            .expect("symlink");
        let found = find_installs(h);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].root, h.join(".steam/steam"));
        assert!(find_installs(&h.join("nothing")).is_empty());
    }

    #[test]
    fn skips_zero_and_anonymous() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        for d in ["0", "11111111", "22222222", "anonymous", "12ab"] {
            mkdirs(&root.join("userdata").join(d));
        }
        fs::write(root.join("userdata/555"), b"a file").expect("w");
        let i = SteamInstall {
            root: root.clone(),
            kind: InstallKind::Native,
        };
        assert_eq!(
            user_dirs(&i),
            [
                root.join("userdata/11111111"),
                root.join("userdata/22222222")
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn follows_symlinked_account_folders() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        mkdirs(&root.join("userdata/11111111"));
        mkdirs(&t.path().join("moved/22222222"));
        std::os::unix::fs::symlink(
            t.path().join("moved/22222222"),
            root.join("userdata/22222222"),
        )
        .expect("symlink");
        // A dangling link is listed too, so `apply` reports it instead of skipping it silently.
        std::os::unix::fs::symlink(t.path().join("gone"), root.join("userdata/33333333"))
            .expect("symlink");
        let i = SteamInstall {
            root: root.clone(),
            kind: InstallKind::Native,
        };
        assert_eq!(
            user_dirs(&i),
            [
                root.join("userdata/11111111"),
                root.join("userdata/22222222"),
                root.join("userdata/33333333")
            ]
        );
    }

    fn proc_entry(proc: &Path, pid: &str, comm: &str) {
        mkdirs(&proc.join(pid));
        fs::write(proc.join(pid).join("comm"), format!("{comm}\n")).expect("w");
    }

    #[test]
    fn steam_running_reads_proc() {
        let t = tempfile::tempdir().expect("tmp");
        let proc = t.path();
        let me = fs::metadata(proc).expect("m").uid();
        mkdirs(&proc.join("self"));
        proc_entry(proc, "1", "systemd");
        proc_entry(proc, "200", "steamos-session");
        proc_entry(proc, "abc", "steam");
        mkdirs(&proc.join("300")); // vanished: no comm
        assert!(!steam_running(proc, me));
        proc_entry(proc, "4242", "steamwebhelper");
        assert!(steam_running(proc, me));
        assert!(!steam_running(proc, me.wrapping_add(1)));
        let t2 = tempfile::tempdir().expect("tmp");
        proc_entry(t2.path(), "77", "steam");
        assert!(steam_running(t2.path(), me));
        assert_eq!(current_uid(proc), Some(me));
        assert_eq!(current_uid(&proc.join("missing")), None);
    }

    #[test]
    fn launched_by_steam_reads_env() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert!(!launched_by_steam(env(&[])));
        assert!(!launched_by_steam(env(&[("SteamGameId", "")])));
        assert!(launched_by_steam(env(&[("SteamGameId", "2999999999")])));
        assert!(launched_by_steam(env(&[("SteamOverlayGameId", "1")])));
        assert!(!launched_by_steam(env(&[("SteamAppId", "1")])));
    }

    #[test]
    fn windows_roots_registry_first_then_default() {
        assert_eq!(
            windows_roots(Some("c:/program files (x86)/steam"), None),
            [PathBuf::from(r"c:\program files (x86)\steam")],
            "the registry's folder and the default are the same folder (any case): listed once"
        );
        assert_eq!(
            windows_roots(
                Some("D:/Games/Steam/"),
                Some(r"C:\Program Files (x86)\Steam")
            ),
            [
                PathBuf::from(r"D:\Games\Steam"),
                PathBuf::from(WINDOWS_DEFAULT_ROOT)
            ]
        );
        assert_eq!(
            windows_roots(None, Some("E:\\Steam")),
            [
                PathBuf::from(r"E:\Steam"),
                PathBuf::from(WINDOWS_DEFAULT_ROOT)
            ]
        );
        assert_eq!(
            windows_roots(Some("  "), None),
            [PathBuf::from(WINDOWS_DEFAULT_ROOT)]
        );
    }

    #[test]
    fn find_installs_in_needs_userdata_and_dedupes() {
        let t = tempfile::tempdir().expect("tmp");
        let a = t.path().join("Steam");
        mkdirs(&a.join("userdata"));
        mkdirs(&t.path().join("NoUserdata"));
        let found = find_installs_in([
            (t.path().join("missing"), InstallKind::Native),
            (t.path().join("NoUserdata"), InstallKind::Native),
            (a.clone(), InstallKind::Native),
            (a.clone(), InstallKind::Native),
        ]);
        assert_eq!(
            found,
            [SteamInstall {
                root: a,
                kind: InstallKind::Native
            }]
        );
    }

    #[test]
    fn steam_exe_names() {
        assert!(is_steam_exe_name("steam.exe"));
        assert!(is_steam_exe_name("Steam.exe"));
        assert!(is_steam_exe_name("steamwebhelper.exe"));
        assert!(!is_steam_exe_name("steamservice.exe"));
        assert!(!is_steam_exe_name("steam"));
        assert_eq!(
            steam_exe(Path::new(r"C:\S")),
            Path::new(r"C:\S").join("steam.exe")
        );
    }

    #[test]
    fn steam_commands() {
        assert_eq!(
            steam_command(InstallKind::Native, false),
            ("steam".to_string(), vec![])
        );
        assert_eq!(
            steam_command(InstallKind::Native, true),
            ("steam".to_string(), vec!["-shutdown".to_string()])
        );
        let (p, a) = steam_command(InstallKind::Flatpak, true);
        assert_eq!(p, "flatpak");
        assert_eq!(a, ["run", "com.valvesoftware.Steam", "-shutdown"]);
        let (_, a) = steam_command(InstallKind::Flatpak, false);
        assert_eq!(a, ["run", "com.valvesoftware.Steam"]);
    }
}
