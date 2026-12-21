//! Our entry in Steam's `shortcuts.vdf`: the appid, finding and updating the entry in place,
//! and writing it plus the library artwork on the Steam account signed in last (`loginusers::targets`).

use super::install::{InstallKind, SteamInstall, user_dirs};
use super::vdf::{MAX_INPUT, Shortcuts, Value, VdfError};
use crate::fsutil::write_atomic;
use crate::os::libc;
use crate::os::{
    ffi::{OsStrExt, OsStringExt},
    fs::{MetadataExt, OpenOptionsExt},
};
use std::{
    ffi::OsStr,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// The name the shortcut shows in Steam: this build's identity's („Playergency Launcher”, the test build's
/// „Playergency Launcher Test”; `crate::identity`).
pub const APP_NAME: &str = crate::identity::current().name;

/// The file name every copy of the launcher has; a hand-added entry is recognised by it.
const BIN_NAME: &str = "playergency-launcher";
/// install.sh's menu entry, which SteamOS's "Add to Steam" is given (its entry runs that file):
/// `<app id>.desktop` of this build's identity.
fn desktop_entry_name() -> String {
    format!("{}.desktop", crate::identity::current().app_id)
}

/// The Flatpak's app id, and the program its shortcut runs (stage 4b): Steam runs `flatpak run <id>` on the host,
/// as Steam's own Flatpak shortcuts do (`FlatpakAppID` set too). Passing [`FLATPAK_EXE`] as the `exe` of
/// [`find_launcher`], [`upsert_launcher`] and [`apply`] makes that entry.
pub const FLATPAK_ID: &str = crate::identity::current().flatpak_id;
/// Earlier app ids of the Flatpak (`gg.playergency.Launcher`): their entry is ours too, and
/// [`upsert_launcher`] rewrites it to [`FLATPAK_ID`] in place, so the player keeps the shortcut's appid, artwork,
/// play time and Steam Input layout.
pub const OLD_FLATPAK_IDS: &[&str] = &["gg.playergency.Launcher"];
pub const FLATPAK_EXE: &str = "/usr/bin/flatpak";

/// `LaunchOptions` of the Flatpak's shortcut.
pub fn flatpak_launch_options() -> String {
    format!("run {FLATPAK_ID}")
}

const VDF: &str = "shortcuts.vdf";
const BACKUP: &str = "shortcuts.vdf.pgl-bak";
/// Dated backups kept beside the first one.
const KEEP_DATED: usize = 3;

/// Steam's non-Steam-game appid: CRC32 of the `Exe` field (quotes included) followed by the
/// name, with the top bit set. Stored as the same four bytes in the entry's `appid`.
pub fn shortcut_appid(exe_field: &str, app_name: &str) -> u32 {
    appid_of(exe_field.as_bytes(), app_name.as_bytes())
}

fn appid_of(exe_field: &[u8], app_name: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(exe_field);
    h.update(app_name);
    h.finalize() | 0x8000_0000
}

fn quoted(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len() + 2);
    out.push(b'"');
    out.extend_from_slice(b);
    out.push(b'"');
    out
}

/// The words of a Steam command field, each either in double quotes or up to the next space (Steam's "Add a Non-Steam
/// Game" and SteamOS's "Add to Steam" write `"/usr/bin/flatpak" "run" "--branch=stable" … "<id>"` into `Exe`).
fn command_words(mut rest: &[u8]) -> Vec<&[u8]> {
    let mut words = Vec::new();
    loop {
        while let [b' ', tail @ ..] = rest {
            rest = tail;
        }
        let Some(&first) = rest.first() else {
            return words;
        };
        if first == b'"' {
            let body = &rest[1..];
            let end = body.iter().position(|c| *c == b'"').unwrap_or(body.len());
            words.push(&body[..end]);
            rest = body.get(end + 1..).unwrap_or_default();
        } else {
            let end = rest.iter().position(|c| *c == b' ').unwrap_or(rest.len());
            words.push(&rest[..end]);
            rest = &rest[end..];
        }
    }
}

/// The app a shortcut starts through Flatpak: its command (`Exe`, then `LaunchOptions`) runs a program named
/// `flatpak` with `run`, and the app is the first word after `run` that is not an option.
fn flatpak_app_of<'a>(exe: &'a [u8], launch: &'a [u8]) -> Option<&'a [u8]> {
    let mut words = command_words(exe).into_iter().chain(command_words(launch));
    let program = words.next()?;
    if !Path::new(OsStr::from_bytes(program))
        .file_name()
        .is_some_and(|f| f.as_bytes() == b"flatpak")
    {
        return None;
    }
    words.find(|w| *w == b"run")?;
    words.find(|w| !w.starts_with(b"-"))
}

fn unquoted(b: &[u8]) -> &[u8] {
    b.strip_prefix(b"\"")
        .and_then(|s| s.strip_suffix(b"\""))
        .unwrap_or(b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Upserted {
    pub appid: u32,
    pub index: usize,
    pub created: bool,
}

/// The position of our entry: the first whose `Exe` (quotes stripped) is `exe`, else the first
/// whose `Exe` file name is `playergency-launcher` wherever it lives (a copy added by hand or
/// by `steamos-add-to-steam`), or install.sh's menu entry `playergency-launcher.desktop` (SteamOS's "Add to Steam" is
/// handed that file).
/// For the Flatpak ([`FLATPAK_EXE`]): the first entry whose `FlatpakAppID` is ours, or that runs `flatpak run` with our
/// id as the app ([`flatpak_app_of`]: ours in `LaunchOptions`, or the whole command in `Exe` as SteamOS's "Add to
/// Steam" and Steam's "Add a Non-Steam Game" write it); failing that, the same for an id in [`OLD_FLATPAK_IDS`]; an
/// entry of the installed binary is another entry.
pub fn find_launcher(sc: &Shortcuts, exe: &Path) -> Option<usize> {
    let exe_of =
        |i: usize| -> Option<&[u8]> { Some(unquoted(sc.entries().get(i)?.get_str("Exe")?)) };
    let n = sc.entries().len();
    if exe == Path::new(FLATPAK_EXE) {
        let field = |i: usize, k: &str| -> &[u8] {
            sc.entries()
                .get(i)
                .and_then(|e| e.get_str(k))
                .unwrap_or_default()
        };
        let is_id = |b: &[u8]| {
            b == FLATPAK_ID.as_bytes() || OLD_FLATPAK_IDS.iter().any(|o| b == o.as_bytes())
        };
        // Our current id first: a hand-made entry of the old id beside it is left alone.
        let by = |id: &dyn Fn(&[u8]) -> bool| {
            (0..n).find(|&i| {
                id(field(i, "FlatpakAppID"))
                    || flatpak_app_of(field(i, "Exe"), field(i, "LaunchOptions")).is_some_and(id)
            })
        };
        return by(&|b: &[u8]| b == FLATPAK_ID.as_bytes()).or_else(|| by(&is_id));
    }
    let want = exe.as_os_str().as_bytes();
    (0..n).find(|&i| exe_of(i) == Some(want)).or_else(|| {
        (0..n).find(|&i| {
            !other_identitys(&sc.entries()[i])
                && exe_of(i).is_some_and(|b| {
                    Path::new(OsStr::from_bytes(b))
                        .file_name()
                        .is_some_and(|f| {
                            is_launcher_file_name(f.as_bytes())
                                || f.as_bytes() == desktop_entry_name().as_bytes()
                        })
                })
        })
    })
}

/// Whether an entry is the OTHER launcher's (production's for the test build, the test build's for production;
/// `crate::identity`): named as it is, or its program in a folder named as its data or program folder. The file-name
/// match never takes such an entry, so the two launchers' shortcuts on one Steam account never take each other's
/// place.
fn other_identitys(e: &super::vdf::Entry) -> bool {
    let me = crate::identity::current();
    let other = if me.is_test() {
        crate::identity::STABLE
    } else {
        crate::identity::TEST
    };
    if e.get_str("AppName") == Some(other.name.as_bytes()) {
        return true;
    }
    let exe = unquoted(e.get_str("Exe").unwrap_or_default());
    // The folders above the program (its own file name is the same for both).
    let dir = Path::new(OsStr::from_bytes(exe))
        .parent()
        .unwrap_or(Path::new(""));
    dir.components().any(|c| {
        let c = c.as_os_str().as_bytes();
        let is = |d: &str| {
            if cfg!(windows) {
                c.eq_ignore_ascii_case(d.as_bytes())
            } else {
                c == d.as_bytes()
            }
        };
        // On Windows the two share one place for now (`crate::identity::TEST`): its folder names nobody else.
        is(other.data_dir) || (other.windows_dir != me.windows_dir && is(other.windows_dir))
    })
}

/// Whether a program's file name is the launcher's: `playergency-launcher`, and on Windows also
/// `playergency-launcher.exe` in any case (Windows' file names are not case-sensitive).
pub fn is_launcher_file_name(name: &[u8]) -> bool {
    if name == BIN_NAME.as_bytes() {
        return true;
    }
    cfg!(windows) && name.eq_ignore_ascii_case(format!("{BIN_NAME}.exe").as_bytes())
}

/// Whether the Flatpak's entry in `sc` is still one of an id in [`OLD_FLATPAK_IDS`] (it runs an app that is gone
/// once Flatpak has rebased it to [`FLATPAK_ID`]); [`upsert_launcher`] with [`FLATPAK_EXE`] rewrites it.
pub fn has_old_flatpak_entry(sc: &Shortcuts) -> bool {
    find_launcher(sc, Path::new(FLATPAK_EXE)).is_some_and(|i| {
        let e = &sc.entries()[i];
        let id = |k: &str| e.get_str(k).unwrap_or_default();
        id("FlatpakAppID") != FLATPAK_ID.as_bytes()
            && !id("LaunchOptions")
                .split(|c| *c == b' ')
                .any(|w| w == FLATPAK_ID.as_bytes())
    })
}

/// Whether the account folder `user_dir` holds an entry [`has_old_flatpak_entry`] finds (a file that cannot be read
/// or parsed counts as not).
fn holds_old_flatpak_entry(user_dir: &Path) -> bool {
    let vdf = user_dir.join("config").join(VDF);
    fs::metadata(&vdf).is_ok_and(|m| m.is_file() && m.len() <= MAX_INPUT as u64)
        && fs::read(&vdf)
            .ok()
            .and_then(|b| Shortcuts::parse(&b).ok())
            .is_some_and(|sc| has_old_flatpak_entry(&sc))
}

/// Whether one of the account folders `accounts` has our entry for `exe` ([`find_launcher`]): read only, a
/// `shortcuts.vdf` that is missing, too large, not a regular file or cannot be parsed counts as no entry. The first
/// start asks this of the account „Dodaj do Steam” would write to (`loginusers::targets`) before it offers the step
/// (install.sh may have added the entry already).
pub fn entry_in(accounts: &[PathBuf], exe: &Path) -> bool {
    accounts.iter().any(|u| {
        super::read_file(&u.join("config").join(VDF), MAX_INPUT as u64 + 1)
            .ok()
            .and_then(|b| Shortcuts::parse(&b).ok())
            .is_some_and(|sc| find_launcher(&sc, exe).is_some())
    })
}

/// Whether any account of a native Steam in `installs` holds our entry under an old id.
pub fn old_flatpak_entry_in(installs: &[SteamInstall]) -> bool {
    installs
        .iter()
        .filter(|i| i.kind == InstallKind::Native)
        .flat_map(user_dirs)
        .any(|u| holds_old_flatpak_entry(&u))
}

/// The Flatpak's app id changed: on each account of a native Steam whose `shortcuts.vdf` still holds our entry under
/// an old id (and only there – an account without one gets nothing), the entry is rewritten in place to
/// [`FLATPAK_ID`] as [`apply`]'s `Full` does (backup first), with the artwork. Steam must not be running.
pub fn migrate_old_flatpak_id(installs: &[SteamInstall], art: &Artwork) -> Vec<UserReport> {
    installs
        .iter()
        .filter(|i| i.kind == InstallKind::Native)
        .flat_map(user_dirs)
        .filter(|u| holds_old_flatpak_entry(u))
        .map(|user_dir| {
            let mut r = UserReport {
                user_dir,
                appid: None,
                created: false,
                problem: None,
            };
            let dir = r.user_dir.clone();
            if let Err(p) = apply_user(&dir, Path::new(FLATPAK_EXE), art, Mode::Full, &mut r) {
                r.problem = Some(p);
            }
            r
        })
        .collect()
}

/// The test build moved out of the production launcher's place (`crate::testsplit`): on each account of a native
/// Steam whose `shortcuts.vdf` holds an entry running `legacy_exe` (the old place's program), that entry becomes this
/// build's own – its name, `exe`, start folder, a new appid (Steam's hash of the new program and name, so it never
/// shares its library pictures with a production entry made later) and this build's artwork; play time, Steam Input
/// and the rest of the entry are kept. The old appid's five pictures go. Where this build's own entry is there too
/// (added meanwhile), the old one is removed instead. Backup first, as [`apply`]'s `Full`. Steam must not be running.
/// Accounts without such an entry get nothing.
pub fn migrate_legacy_exe(
    installs: &[SteamInstall],
    legacy_exe: &[&Path],
    exe: &Path,
    art: &Artwork,
) -> Vec<UserReport> {
    installs
        .iter()
        .filter(|i| i.kind == InstallKind::Native)
        .flat_map(user_dirs)
        .filter_map(|user_dir| {
            let vdf = user_dir.join("config").join(VDF);
            let bytes = super::read_file(&vdf, MAX_INPUT as u64 + 1).ok()?;
            let sc = Shortcuts::parse(&bytes).ok()?;
            legacy_index(&sc, legacy_exe)?;
            let mut r = UserReport {
                user_dir,
                appid: None,
                created: false,
                problem: None,
            };
            if let Err(p) = migrate_user(
                &r.user_dir.clone(),
                &bytes,
                sc,
                legacy_exe,
                exe,
                art,
                &mut r,
            ) {
                r.problem = Some(p);
            }
            Some(r)
        })
        .collect()
}

/// The first entry whose `Exe` is exactly one of `legacy_exe` (the old place's program, or the old menu entry SteamOS's
/// "Add to Steam" made an entry of).
fn legacy_index(sc: &Shortcuts, legacy_exe: &[&Path]) -> Option<usize> {
    sc.entries().iter().position(|e| {
        let exe = unquoted(e.get_str("Exe").unwrap_or_default());
        legacy_exe.iter().any(|l| exe == l.as_os_str().as_bytes())
    })
}

/// Whether any account of a native Steam holds an entry running one of `legacy_exe` (read only).
pub fn legacy_exe_entry_in(installs: &[SteamInstall], legacy_exe: &[&Path]) -> bool {
    installs
        .iter()
        .filter(|i| i.kind == InstallKind::Native)
        .flat_map(user_dirs)
        .any(|u| {
            super::read_file(&u.join("config").join(VDF), MAX_INPUT as u64 + 1)
                .ok()
                .and_then(|b| Shortcuts::parse(&b).ok())
                .is_some_and(|sc| legacy_index(&sc, legacy_exe).is_some())
        })
}

fn migrate_user(
    user_dir: &Path,
    original: &[u8],
    mut sc: Shortcuts,
    legacy_exe: &[&Path],
    exe: &Path,
    art: &Artwork,
    r: &mut UserReport,
) -> Result<(), UserProblem> {
    let cfg = user_dir.join("config");
    let vdf = cfg.join(VDF);
    let grid = cfg.join("grid");
    let corrupt = |e: VdfError| UserProblem::CorruptVdf(e.to_string());
    let Some(i) = legacy_index(&sc, legacy_exe) else {
        return Ok(());
    };
    let old_appid = sc.entries()[i].get_u32("appid");
    let want = exe.as_os_str().as_bytes();
    let own = sc
        .entries()
        .iter()
        .position(|e| unquoted(e.get_str("Exe").unwrap_or_default()) == want);
    let appid = match own {
        Some(_) => {
            sc.remove(i).map_err(corrupt)?;
            let own = legacy_index(&sc, &[exe]).ok_or(UserProblem::NoEntry)?;
            sc.entries()[own]
                .get_u32("appid")
                .unwrap_or_else(|| shortcut_appid(&format!("\"{}\"", exe.display()), APP_NAME))
        }
        None => {
            let exe_field = quoted(want);
            let appid = appid_of(&exe_field, APP_NAME.as_bytes());
            let dir = exe
                .parent()
                .map(|d| d.as_os_str().as_bytes())
                .unwrap_or_default();
            let icon = grid
                .join(format!("{appid}_icon.png"))
                .into_os_string()
                .into_vec();
            let e = sc
                .entry_mut(i)
                .ok_or(VdfError::NotShortcuts)
                .map_err(corrupt)?;
            e.set("appid", Value::I32(appid)).map_err(corrupt)?;
            e.set("AppName", Value::Str(APP_NAME.as_bytes().to_vec()))
                .map_err(corrupt)?;
            e.set("Exe", Value::Str(exe_field)).map_err(corrupt)?;
            e.set("StartDir", Value::Str(quoted(dir)))
                .map_err(corrupt)?;
            e.set("icon", Value::Str(icon)).map_err(corrupt)?;
            appid
        }
    };
    let bytes = sc.to_bytes().map_err(corrupt)?;
    // The play time first: a failed write leaves both files as they were, and the next start tries again.
    if let Some(old) = old_appid.filter(|&o| o != appid) {
        carry_play_time(&cfg, old, appid)?;
    }
    if bytes != original {
        backup(&cfg, original)?;
        let file_mode = fs::metadata(&vdf).map_err(|e| io_problem(&vdf, e))?.mode() & 0o7777;
        let write_to = fs::canonicalize(&vdf).map_err(|e| io_problem(&vdf, e))?;
        write_atomic(&write_to, &bytes, file_mode).map_err(|e| UserProblem::Io(e.to_string()))?;
    }
    r.appid = Some(appid);
    write_art(&grid, appid, art)?;
    if let Some(old) = old_appid.filter(|&o| o != appid) {
        for name in [
            format!("{old}p.png"),
            format!("{old}.png"),
            format!("{old}_hero.png"),
            format!("{old}_logo.png"),
            format!("{old}_icon.png"),
        ] {
            let _ = fs::remove_file(grid.join(name));
        }
    }
    Ok(())
}

/// Steam keeps a shortcut's play time in `localconfig.vdf` under its appid: the old appid's entry is renamed to the
/// new one (`localconfig::with_app_renamed`; Steam closed, as for shortcuts.vdf; backup first). A file we cannot read
/// or parse is left alone: the play time then stays under the old appid, as it would without this step.
fn carry_play_time(cfg: &Path, old: u32, new: u32) -> Result<(), UserProblem> {
    let path = cfg.join(super::localconfig::FILE);
    let Ok(bytes) = super::read_file(&path, 64 << 20) else {
        return Ok(());
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Ok(());
    };
    let Ok(Some(new_text)) = super::localconfig::with_app_renamed(text, old, new) else {
        return Ok(());
    };
    backup_named(cfg, super::localconfig::BACKUP, &bytes).map_err(|(p, e)| io_problem(&p, e))?;
    let file_mode = fs::metadata(&path)
        .map_err(|e| io_problem(&path, e))?
        .mode()
        & 0o7777;
    let write_to = fs::canonicalize(&path).map_err(|e| io_problem(&path, e))?;
    write_atomic(&write_to, new_text.as_bytes(), file_mode)
        .map_err(|e| UserProblem::Io(e.to_string()))
}

/// Adds our entry, or updates the existing one in place. An existing entry keeps its `appid`
/// and every other field; only `AppName`, `Exe`, `StartDir` and `icon` are set (an equal value
/// is a no-op, so a correct entry keeps its bytes). A new entry gets Steam's own field order.
/// Never adds a second entry and leaves hand-made duplicates alone. `icon` maps the appid to
/// the icon file. Errors only on a NUL byte, which a Unix path cannot hold.
pub fn upsert_launcher(
    sc: &mut Shortcuts,
    exe: &Path,
    icon: impl Fn(u32) -> PathBuf,
) -> Result<Upserted, VdfError> {
    let exe_field = quoted(exe.as_os_str().as_bytes());
    let dir = exe
        .parent()
        .map(|d| d.as_os_str().as_bytes())
        .unwrap_or_default();
    let start_dir = quoted(dir);
    let icon_of = |appid: u32| icon(appid).into_os_string().into_vec();
    // The Flatpak's entry: `flatpak run <id>` (stage 4b).
    let flatpak = exe == Path::new(FLATPAK_EXE);
    let (launch, flatpak_id) = if flatpak {
        (
            flatpak_launch_options().into_bytes(),
            FLATPAK_ID.as_bytes().to_vec(),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let Some(index) = find_launcher(sc, exe) else {
        let appid = appid_of(&exe_field, APP_NAME.as_bytes());
        let str_ = |k: &str, v: Vec<u8>| (k.as_bytes().to_vec(), Value::Str(v));
        let int = |k: &str, v: u32| (k.as_bytes().to_vec(), Value::I32(v));
        let index = sc.push(vec![
            int("appid", appid),
            str_("AppName", APP_NAME.as_bytes().to_vec()),
            str_("Exe", exe_field),
            str_("StartDir", start_dir),
            str_("icon", icon_of(appid)),
            str_("ShortcutPath", Vec::new()),
            str_("LaunchOptions", launch),
            int("IsHidden", 0),
            int("AllowDesktopConfig", 1),
            int("AllowOverlay", 1),
            int("OpenVR", 0),
            int("Devkit", 0),
            str_("DevkitGameID", Vec::new()),
            int("DevkitOverrideAppID", 0),
            int("LastPlayTime", 0),
            str_("FlatpakAppID", flatpak_id),
            str_("sortas", Vec::new()),
            (b"tags".to_vec(), Value::Map(Vec::new())),
        ])?;
        return Ok(Upserted {
            appid,
            index,
            created: true,
        });
    };
    let e = sc.entry_mut(index).ok_or(VdfError::NotShortcuts)?;
    let appid = match e.get_u32("appid") {
        Some(a) => a,
        None => {
            let a = appid_of(&exe_field, APP_NAME.as_bytes());
            if e.get("appid").is_some() {
                e.set("appid", Value::I32(a))?;
            } else {
                e.fields_mut().insert(0, (b"appid".to_vec(), Value::I32(a)));
            }
            a
        }
    };
    e.set("AppName", Value::Str(APP_NAME.as_bytes().to_vec()))?;
    e.set("Exe", Value::Str(exe_field))?;
    e.set("StartDir", Value::Str(start_dir))?;
    e.set("icon", Value::Str(icon_of(appid)))?;
    if flatpak {
        e.set("LaunchOptions", Value::Str(launch))?;
        e.set("FlatpakAppID", Value::Str(flatpak_id))?;
    }
    Ok(Upserted {
        appid,
        index,
        created: false,
    })
}

/// The five library images (PNG bytes).
#[derive(Debug, Clone, Copy)]
pub struct Artwork {
    pub portrait: &'static [u8],
    pub wide: &'static [u8],
    pub hero: &'static [u8],
    pub logo: &'static [u8],
    pub icon: &'static [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Add or update the entry, then write the artwork.
    Full,
    /// Only refresh the artwork of an existing entry; the VDF is never written.
    ArtworkOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserReport {
    pub user_dir: PathBuf,
    pub appid: Option<u32>,
    pub created: bool,
    pub problem: Option<UserProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserProblem {
    /// `shortcuts.vdf` cannot be parsed; it was left untouched.
    CorruptVdf(String),
    /// `ArtworkOnly` and the account has no entry of ours.
    NoEntry,
    Io(String),
}

/// Writes our shortcut and artwork on each account folder of `accounts`. `Full` makes an entry, so its caller passes
/// only the account signed in last (`loginusers::targets`), never every account of the install: on a shared PC the
/// others are other people's. `ArtworkOnly` touches only an account that has our entry, so it may be given every
/// account (`loginusers::all_accounts`; an older launcher wrote to all of them). A Flatpak Steam's folders are never
/// passed. The caller must make sure Steam is not running for `Full`
/// (`steam_running`): Steam rewrites `shortcuts.vdf` on exit and would drop our change.
///
/// Per account: a missing `config/shortcuts.vdf` starts empty; an unparsable one is reported
/// and nothing of that account is touched. `Full` upserts the entry and, only when the bytes
/// change, backs up the old file (the first backup is `shortcuts.vdf.pgl-bak` and is never
/// replaced; later ones are `shortcuts.vdf.pgl-bak.<unix>`, the newest three kept), then
/// writes the new one atomically with the old file's mode. Both modes write the five grid
/// images into `config/grid/` only where their content differs. `ArtworkOnly` reports
/// `NoEntry` when our entry is missing.
pub fn apply(accounts: &[PathBuf], exe: &Path, art: &Artwork, mode: Mode) -> Vec<UserReport> {
    accounts
        .iter()
        .cloned()
        .map(|user_dir| {
            let mut r = UserReport {
                user_dir,
                appid: None,
                created: false,
                problem: None,
            };
            let dir = r.user_dir.clone();
            if let Err(p) = apply_user(&dir, exe, art, mode, &mut r) {
                r.problem = Some(p);
            }
            r
        })
        .collect()
}

fn io_problem(path: &Path, e: impl std::fmt::Display) -> UserProblem {
    UserProblem::Io(format!("{}: {e}", path.display()))
}

fn apply_user(
    user_dir: &Path,
    exe: &Path,
    art: &Artwork,
    mode: Mode,
    r: &mut UserReport,
) -> Result<(), UserProblem> {
    let cfg = user_dir.join("config");
    let vdf = cfg.join(VDF);
    let grid = cfg.join("grid");
    // A symlinked `shortcuts.vdf` is written at its target, so the link stays a link; a
    // dangling one is reported and nothing of the account is touched.
    let write_to = match fs::symlink_metadata(&vdf) {
        Ok(m) if m.file_type().is_symlink() => {
            fs::canonicalize(&vdf).map_err(|e| io_problem(&vdf, e))?
        }
        _ => vdf.clone(),
    };
    // Only a regular file, read without waiting and only up to what the parser takes (one
    // byte more makes a larger file "too large", not a whole read).
    let original = match super::read_file(&vdf, MAX_INPUT as u64 + 1) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(io_problem(&vdf, e)),
    };
    let corrupt = |e: VdfError| UserProblem::CorruptVdf(e.to_string());
    let mut sc = match &original {
        Some(b) => Shortcuts::parse(b).map_err(corrupt)?,
        None => Shortcuts::empty(),
    };
    let appid = match mode {
        Mode::Full => {
            let up = upsert_launcher(&mut sc, exe, |a| grid.join(format!("{a}_icon.png")))
                .map_err(corrupt)?;
            let bytes = sc.to_bytes().map_err(corrupt)?;
            if original.as_deref() != Some(bytes.as_slice()) {
                let file_mode = match &original {
                    Some(old) => {
                        backup(&cfg, old)?;
                        fs::metadata(&vdf).map_err(|e| io_problem(&vdf, e))?.mode() & 0o7777
                    }
                    None => {
                        fs::create_dir_all(&cfg).map_err(|e| io_problem(&cfg, e))?;
                        0o644
                    }
                };
                write_atomic(&write_to, &bytes, file_mode)
                    .map_err(|e| UserProblem::Io(e.to_string()))?;
            }
            r.created = up.created;
            up.appid
        }
        Mode::ArtworkOnly => {
            let e = find_launcher(&sc, exe)
                .and_then(|i| sc.entries().get(i))
                .ok_or(UserProblem::NoEntry)?;
            e.get_u32("appid").unwrap_or_else(|| {
                appid_of(
                    e.get_str("Exe").unwrap_or_default(),
                    e.get_str("AppName").unwrap_or_default(),
                )
            })
        }
    };
    r.appid = Some(appid);
    write_art(&grid, appid, art)
}

fn write_art(grid: &Path, appid: u32, art: &Artwork) -> Result<(), UserProblem> {
    fs::create_dir_all(grid).map_err(|e| io_problem(grid, e))?;
    let files: [(&str, &[u8]); 5] = [
        ("p.png", art.portrait),
        (".png", art.wide),
        ("_hero.png", art.hero),
        ("_logo.png", art.logo),
        ("_icon.png", art.icon),
    ];
    for (suffix, bytes) in files {
        let p = grid.join(format!("{appid}{suffix}"));
        // Anything but a regular file with these bytes (also a FIFO, never waited on) is
        // replaced; a symlinked file is replaced too, never written through.
        if super::read_file(&p, bytes.len() as u64 + 1).ok().as_deref() != Some(bytes) {
            write_atomic(&p, bytes, 0o644).map_err(|e| UserProblem::Io(e.to_string()))?;
        }
    }
    Ok(())
}

/// Writes `bytes` to a file that must not exist yet (never following a planted symlink).
fn create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    let res = f.write_all(bytes).and_then(|()| f.sync_all());
    if res.is_err() {
        let _ = fs::remove_file(path);
    }
    res
}

/// Keeps the pristine original as `shortcuts.vdf.pgl-bak` (written once), later versions as
/// `shortcuts.vdf.pgl-bak.<unix>[.<n>]`, the newest `KEEP_DATED` of them.
fn backup(cfg: &Path, old: &[u8]) -> Result<(), UserProblem> {
    backup_named(cfg, BACKUP, old).map_err(|(p, e)| io_problem(&p, e))
}

/// The backup rule for any Steam file we rewrite (shortcuts.vdf, Steam Input's configset): the pristine original
/// as `<dir>/<name>` (written once, never replaced), later versions as `<name>.<unix>[.<n>]`, the newest
/// `KEEP_DATED` of them. On failure, the path that could not be written and why.
pub(super) fn backup_named(dir: &Path, name: &str, old: &[u8]) -> Result<(), (PathBuf, io::Error)> {
    let first = dir.join(name);
    match create_new(&first, old) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err((first, e)),
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut n = 0u32;
    loop {
        let file = match n {
            0 => format!("{name}.{secs}"),
            n => format!("{name}.{secs}.{n}"),
        };
        let p = dir.join(file);
        match create_new(&p, old) {
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err((p, e)),
        }
    }
    prune_backups(dir, name);
    Ok(())
}

/// Removes dated backups of `name` beyond the newest `KEEP_DATED` (best effort).
fn prune_backups(cfg: &Path, name: &str) {
    let Ok(rd) = fs::read_dir(cfg) else {
        return;
    };
    let prefix = format!("{name}.");
    let mut dated: Vec<((u64, u64), PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name();
            let rest = name.to_str()?.strip_prefix(&prefix)?.to_string();
            let mut parts = rest.split('.');
            let secs = parts.next()?.parse().ok()?;
            let n = match parts.next() {
                Some(n) => n.parse().ok()?,
                None => 0,
            };
            parts.next().is_none().then(|| ((secs, n), e.path()))
        })
        .collect();
    dated.sort_by_key(|d| std::cmp::Reverse(d.0));
    for (_, p) in dated.into_iter().skip(KEEP_DATED) {
        let _ = fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::vdf::Value;
    use std::fs;

    /// `apply` and `entry_in` over every account of `installs` (the folders the steps over an existing entry get;
    /// which account a new entry goes to is `loginusers`' and the backend's test).
    fn apply(installs: &[SteamInstall], exe: &Path, art: &Artwork, mode: Mode) -> Vec<UserReport> {
        super::apply(
            &crate::steam::loginusers::all_accounts(installs),
            exe,
            art,
            mode,
        )
    }

    fn entry_in(installs: &[SteamInstall], exe: &Path) -> bool {
        super::entry_in(&crate::steam::loginusers::all_accounts(installs), exe)
    }

    /// This build's installed program (its identity's data folder).
    const EXE: &str = if crate::identity::current().is_test() {
        "/home/deck/.local/share/playergency-launcher-test/bin/playergency-launcher"
    } else {
        "/home/deck/.local/share/playergency-launcher/bin/playergency-launcher"
    };

    fn s(v: &str) -> Value {
        Value::Str(v.as_bytes().to_vec())
    }

    fn icon_in(dir: &str) -> impl Fn(u32) -> PathBuf {
        let dir = PathBuf::from(dir);
        move |appid| dir.join(format!("{appid}_icon.png"))
    }

    fn names(sc: &Shortcuts, i: usize) -> Vec<String> {
        sc.entries()[i]
            .fields()
            .iter()
            .map(|(k, _)| String::from_utf8_lossy(k).into_owned())
            .collect()
    }

    /// An entry as Steam's "add a non-Steam game" writes it.
    fn steam_entry(appid: u32, name: &str, exe: &str, last_play: u32) -> Vec<(Vec<u8>, Value)> {
        let f = |k: &str, v: Value| (k.as_bytes().to_vec(), v);
        vec![
            f("appid", Value::I32(appid)),
            f("AppName", s(name)),
            f("Exe", s(exe)),
            f("StartDir", s("/home/deck/")),
            f("icon", s("")),
            f("ShortcutPath", s("")),
            f("LaunchOptions", s("")),
            f("IsHidden", Value::I32(0)),
            f("AllowDesktopConfig", Value::I32(1)),
            f("AllowOverlay", Value::I32(1)),
            f("OpenVR", Value::I32(0)),
            f("Devkit", Value::I32(0)),
            f("DevkitGameID", s("")),
            f("DevkitOverrideAppID", Value::I32(0)),
            f("LastPlayTime", Value::I32(last_play)),
            f("FlatpakAppID", s("")),
            f("sortas", s("")),
            f("tags", Value::Map(vec![])),
        ]
    }

    /// `entry` with field `k` set to the string `v` (in its place).
    fn with(mut entry: Vec<(Vec<u8>, Value)>, k: &str, v: &str) -> Vec<(Vec<u8>, Value)> {
        for (key, val) in &mut entry {
            if key.as_slice() == k.as_bytes() {
                *val = s(v);
            }
        }
        entry
    }

    fn reparse(sc: &Shortcuts) -> Shortcuts {
        let bytes = sc.to_bytes().expect("serialise");
        Shortcuts::parse(&bytes).expect("parse")
    }

    #[test]
    fn appid_known_vectors() {
        assert_eq!(shortcut_appid("\"/a\"", "B"), 4077384602);
        assert_eq!(
            shortcut_appid(
                "\"/home/deck/.local/share/playergency-launcher/bin/playergency-launcher\"",
                "Playergency Launcher"
            ),
            0xE3CF0B0D
        );
    }

    #[test]
    fn the_flatpak_entry_runs_flatpak_with_our_id() {
        let mut sc = Shortcuts::empty();
        // The installed binary's entry is another one and stays.
        upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("binary");
        let up = upsert_launcher(&mut sc, Path::new(FLATPAK_EXE), icon_in("/g")).expect("flatpak");
        assert!(up.created && up.index == 1);
        let sc = reparse(&sc);
        let e = &sc.entries()[1];
        assert_eq!(e.get_str("Exe"), Some(&b"\"/usr/bin/flatpak\""[..]));
        assert_eq!(
            e.get_str("LaunchOptions"),
            Some(format!("run {FLATPAK_ID}").as_bytes())
        );
        assert_eq!(e.get_str("FlatpakAppID"), Some(FLATPAK_ID.as_bytes()));
        assert_eq!(find_launcher(&sc, Path::new(FLATPAK_EXE)), Some(1));
        assert_eq!(find_launcher(&sc, Path::new(EXE)), Some(0));
        // Another app's Flatpak entry is not ours; ours is found again by its id and updated in place.
        let mut sc2 = Shortcuts::empty();
        let mut other = steam_entry(7, "Other", "\"/usr/bin/flatpak\"", 0);
        other.push((b"LaunchOptions".to_vec(), s("run org.other.App")));
        sc2.push(other).unwrap();
        assert_eq!(find_launcher(&sc2, Path::new(FLATPAK_EXE)), None);
        let up = upsert_launcher(&mut sc2, Path::new(FLATPAK_EXE), icon_in("/g")).unwrap();
        assert!(up.created);
        let again = upsert_launcher(&mut sc2, Path::new(FLATPAK_EXE), icon_in("/g")).unwrap();
        assert!(!again.created && again.index == up.index);
    }

    /// SteamOS's "Add to Steam" (and Steam's "Add a Non-Steam Game") on the Flatpak's menu entry: the whole command in
    /// `Exe`, no `LaunchOptions`, no `FlatpakAppID`. It is ours, kept in place with its appid, never a second entry.
    #[test]
    fn steamoss_own_flatpak_entry_is_ours() {
        let mut sc = Shortcuts::empty();
        let exe = format!(
            "\"/usr/bin/flatpak\" \"run\" \"--branch=stable\" \"--arch=x86_64\" \"--command=playergency-launcher\" \"{FLATPAK_ID}\""
        );
        sc.push(steam_entry(0x8000_4321, APP_NAME, &exe, 0))
            .unwrap();
        let moonlight = "\"/usr/bin/flatpak\" \"run\" \"--branch=stable\" \"--command=moonlight\" \"com.moonlight_stream.Moonlight\"";
        sc.push(steam_entry(7, "Moonlight", moonlight, 0)).unwrap();
        assert_eq!(find_launcher(&sc, Path::new(FLATPAK_EXE)), Some(0));
        let up = upsert_launcher(&mut sc, Path::new(FLATPAK_EXE), icon_in("/g")).unwrap();
        assert!(!up.created && up.index == 0 && up.appid == 0x8000_4321);
        assert_eq!(reparse(&sc).entries().len(), 2);
        // The same command split over Exe and LaunchOptions, and the words this reads.
        assert_eq!(
            flatpak_app_of(
                b"\"/usr/bin/flatpak\"",
                format!("run --branch=stable {FLATPAK_ID}").as_bytes()
            ),
            Some(FLATPAK_ID.as_bytes())
        );
        assert_eq!(
            flatpak_app_of(b"flatpak", b"run --no-gui com.other.App"),
            Some(&b"com.other.App"[..])
        );
        assert_eq!(flatpak_app_of(b"\"/usr/bin/notflatpak\"", b"run x"), None);
        assert_eq!(flatpak_app_of(b"\"/usr/bin/flatpak\"", b"info x"), None);
        assert_eq!(
            command_words(b" \"a b\" c  \"d"),
            vec![&b"a b"[..], b"c", b"d"]
        );
    }

    #[test]
    fn the_old_app_ids_entry_is_rewritten_in_place() {
        let mut sc = Shortcuts::empty();
        let old = steam_entry(0x8000_1234, APP_NAME, "\"/usr/bin/flatpak\"", 77);
        let old = with(old, "LaunchOptions", "run gg.playergency.Launcher");
        sc.push(with(old, "FlatpakAppID", "gg.playergency.Launcher"))
            .unwrap();
        assert_eq!(find_launcher(&sc, Path::new(FLATPAK_EXE)), Some(0));
        assert!(has_old_flatpak_entry(&sc));
        let up = upsert_launcher(&mut sc, Path::new(FLATPAK_EXE), icon_in("/g")).unwrap();
        assert!(!up.created && up.index == 0 && up.appid == 0x8000_1234);
        assert!(!has_old_flatpak_entry(&sc));
        let sc = reparse(&sc);
        assert_eq!(sc.entries().len(), 1);
        let e = &sc.entries()[0];
        assert_eq!(
            e.get_str("LaunchOptions"),
            Some(format!("run {FLATPAK_ID}").as_bytes())
        );
        assert_eq!(e.get_str("FlatpakAppID"), Some(FLATPAK_ID.as_bytes()));
        assert_eq!(e.get_u32("LastPlayTime"), Some(77));
        // An entry of the current id wins over an old one beside it.
        let mut sc2 = Shortcuts::empty();
        let old = steam_entry(1, APP_NAME, "\"/usr/bin/flatpak\"", 0);
        sc2.push(with(old, "LaunchOptions", "run gg.playergency.Launcher"))
            .unwrap();
        let new = steam_entry(2, APP_NAME, "\"/usr/bin/flatpak\"", 0);
        sc2.push(with(new, "FlatpakAppID", FLATPAK_ID)).unwrap();
        assert_eq!(find_launcher(&sc2, Path::new(FLATPAK_EXE)), Some(1));
    }

    #[test]
    fn new_entry_has_steam_field_order() {
        let mut sc = Shortcuts::empty();
        let up = upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("upsert");
        assert!(up.created);
        assert_eq!(up.index, 0);
        let exe_field = format!("\"{EXE}\"");
        assert_eq!(up.appid, shortcut_appid(&exe_field, APP_NAME));
        let sc = reparse(&sc);
        assert_eq!(
            names(&sc, 0),
            [
                "appid",
                "AppName",
                "Exe",
                "StartDir",
                "icon",
                "ShortcutPath",
                "LaunchOptions",
                "IsHidden",
                "AllowDesktopConfig",
                "AllowOverlay",
                "OpenVR",
                "Devkit",
                "DevkitGameID",
                "DevkitOverrideAppID",
                "LastPlayTime",
                "FlatpakAppID",
                "sortas",
                "tags"
            ]
        );
        let e = &sc.entries()[0];
        assert_eq!(e.get_u32("appid"), Some(up.appid));
        assert_eq!(e.get_str("AppName"), Some(APP_NAME.as_bytes()));
        assert_eq!(e.get_str("Exe"), Some(exe_field.as_bytes()));
        assert_eq!(
            e.get_str("StartDir"),
            Some(format!("\"{}\"", Path::new(EXE).parent().expect("bin").display()).as_bytes())
        );
        let icon = Path::new("/g")
            .join(format!("{}_icon.png", up.appid))
            .display()
            .to_string();
        assert_eq!(e.get_str("icon"), Some(icon.as_bytes()));
        assert_eq!(e.get_u32("AllowDesktopConfig"), Some(1));
        assert_eq!(e.get_u32("AllowOverlay"), Some(1));
        for k in [
            "IsHidden",
            "OpenVR",
            "Devkit",
            "DevkitOverrideAppID",
            "LastPlayTime",
        ] {
            assert_eq!(e.get_u32(k), Some(0), "{k}");
        }
        for k in [
            "ShortcutPath",
            "LaunchOptions",
            "DevkitGameID",
            "FlatpakAppID",
            "sortas",
        ] {
            assert_eq!(e.get_str(k), Some(b"".as_slice()), "{k}");
        }
        assert_eq!(e.get("tags"), Some(&Value::Map(vec![])));
    }

    #[test]
    fn existing_entry_keeps_its_appid() {
        let mut sc = Shortcuts::empty();
        let exe_field = format!("\"{EXE}\"");
        sc.push(steam_entry(0xBCE0FD7C, "old name", &exe_field, 1700000000))
            .expect("push");
        let mut sc = reparse(&sc);
        let up = upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("upsert");
        assert_eq!(
            up,
            Upserted {
                appid: 0xBCE0FD7C,
                index: 0,
                created: false
            }
        );
        let sc = reparse(&sc);
        assert_eq!(sc.entries().len(), 1);
        let e = &sc.entries()[0];
        assert_eq!(e.get_u32("appid"), Some(0xBCE0FD7C));
        assert_eq!(e.get_u32("LastPlayTime"), Some(1700000000));
        assert_eq!(e.get_str("AppName"), Some(APP_NAME.as_bytes()));
        let icon = Path::new("/g")
            .join(format!("{}_icon.png", 0xBCE0FD7Cu32))
            .display()
            .to_string();
        assert_eq!(e.get_str("icon"), Some(icon.as_bytes()));
        assert!(icon.contains("3168861564"));
    }

    #[test]
    fn upsert_is_idempotent() {
        let mut sc = Shortcuts::empty();
        upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("first");
        let once = sc.to_bytes().expect("bytes");
        let mut again = Shortcuts::parse(&once).expect("parse");
        let up = upsert_launcher(&mut again, Path::new(EXE), icon_in("/g")).expect("second");
        assert!(!up.created);
        assert_eq!(again.to_bytes().expect("bytes"), once);
    }

    #[test]
    fn upsert_on_correct_entry_keeps_bytes() {
        // An entry that already says exactly what we would write, in an unusual spelling:
        // nothing may be re-serialised.
        let exe_field = format!("\"{EXE}\"");
        let mut sc = Shortcuts::empty();
        sc.push(vec![
            (b"AppID".to_vec(), Value::I32(7)),
            (b"appname".to_vec(), s(APP_NAME)),
            (b"exe".to_vec(), s(&exe_field)),
            (
                b"startdir".to_vec(),
                s(&format!(
                    "\"{}\"",
                    Path::new(EXE).parent().expect("bin").display()
                )),
            ),
            (
                b"ICON".to_vec(),
                s(&Path::new("/g").join("7_icon.png").display().to_string()),
            ),
            (b"Extra".to_vec(), Value::F32(0x3FC0_0000)),
        ])
        .expect("push");
        let raw = sc.to_bytes().expect("bytes");
        let mut sc = Shortcuts::parse(&raw).expect("parse");
        upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("upsert");
        assert_eq!(sc.to_bytes().expect("bytes"), raw);
    }

    #[test]
    fn finds_entry_case_insensitive() {
        let exe_field = format!("\"{EXE}\"");
        let mut sc = Shortcuts::empty();
        sc.push(vec![
            (b"appid".to_vec(), Value::I32(42)),
            (b"appname".to_vec(), s("whatever")),
            (b"exe".to_vec(), s(&exe_field)),
        ])
        .expect("push");
        let mut sc = reparse(&sc);
        assert_eq!(find_launcher(&sc, Path::new(EXE)), Some(0));
        let up = upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("upsert");
        assert_eq!((up.appid, up.created), (42, false));
        let sc = reparse(&sc);
        assert_eq!(sc.entries().len(), 1);
        let n = names(&sc, 0);
        assert!(n.contains(&"appname".to_string()) && n.contains(&"exe".to_string()));
        assert!(!n.contains(&"AppName".to_string()) && !n.contains(&"Exe".to_string()));
        assert_eq!(
            sc.entries()[0].get_str("AppName"),
            Some(APP_NAME.as_bytes())
        );
    }

    #[test]
    fn finds_an_entry_of_the_menu_file() {
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(
            1,
            "Other Game",
            "\"/usr/bin/other.desktop\"",
            5,
        ))
        .expect("push");
        sc.push(steam_entry(
            2999999998,
            APP_NAME,
            &format!(
                "\"/home/steamos/.local/share/applications/{}\"",
                desktop_entry_name()
            ),
            0,
        ))
        .expect("push");
        let sc = reparse(&sc);
        assert_eq!(find_launcher(&sc, Path::new(EXE)), Some(1));
    }

    #[test]
    fn finds_hand_added_entry_by_file_name() {
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(1, "Other Game", "\"/usr/bin/flatpak\"", 5))
            .expect("push");
        sc.push(steam_entry(
            2999999999,
            "playergency-launcher",
            "\"/home/deck/playergency-launcher\"",
            1700000000,
        ))
        .expect("push");
        let mut sc = reparse(&sc);
        let foreign = sc.to_bytes().expect("bytes");
        let up = upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("upsert");
        assert_eq!(
            up,
            Upserted {
                appid: 2999999999,
                index: 1,
                created: false
            }
        );
        let sc2 = reparse(&sc);
        assert_eq!(sc2.entries().len(), 2);
        let e = &sc2.entries()[1];
        assert_eq!(e.get_str("Exe"), Some(format!("\"{EXE}\"").as_bytes()));
        assert_eq!(e.get_str("AppName"), Some(APP_NAME.as_bytes()));
        assert_eq!(e.get_u32("LastPlayTime"), Some(1700000000));
        assert_eq!(e.get_str("sortas"), Some(b"".as_slice()));
        // The foreign entry is untouched: the bytes up to our entry are identical.
        let ours_at = foreign
            .windows(4)
            .position(|w| w == b"\x001\x00\x02")
            .expect("entry 1");
        assert_eq!(sc.to_bytes().expect("b")[..ours_at], foreign[..ours_at]);
    }

    #[test]
    fn exact_exe_wins_over_file_name() {
        let exe_field = format!("\"{EXE}\"");
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(
            11,
            "playergency-launcher",
            "\"/home/deck/playergency-launcher\"",
            0,
        ))
        .expect("push");
        sc.push(steam_entry(22, APP_NAME, &exe_field, 0))
            .expect("push");
        let mut sc = reparse(&sc);
        let up = upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("upsert");
        assert_eq!((up.appid, up.index), (22, 1));
        // The hand-made copy is left alone.
        let sc = reparse(&sc);
        assert_eq!(
            sc.entries()[0].get_str("Exe"),
            Some(b"\"/home/deck/playergency-launcher\"".as_slice())
        );
    }

    #[test]
    fn entry_without_appid_gets_one() {
        let exe_field = format!("\"{EXE}\"");
        let mut sc = Shortcuts::empty();
        sc.push(vec![
            (b"AppName".to_vec(), s("x")),
            (b"Exe".to_vec(), s(&exe_field)),
        ])
        .expect("push");
        let mut sc = reparse(&sc);
        let up = upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("upsert");
        assert_eq!(up.appid, shortcut_appid(&exe_field, APP_NAME));
        let sc = reparse(&sc);
        assert_eq!(names(&sc, 0)[0], "appid");
        assert_eq!(sc.entries()[0].get_u32("appid"), Some(up.appid));
    }

    // ---- apply ----

    fn art() -> Artwork {
        Artwork {
            portrait: b"portrait",
            wide: b"wide",
            hero: b"hero",
            logo: b"logo",
            icon: b"icon",
        }
    }

    fn native(root: &Path) -> SteamInstall {
        SteamInstall {
            root: root.to_path_buf(),
            kind: InstallKind::Native,
        }
    }

    fn user(root: &Path, id: &str) -> PathBuf {
        let u = root.join("userdata").join(id);
        fs::create_dir_all(u.join("config")).expect("mkdir");
        u
    }

    fn vdf_of(u: &Path) -> PathBuf {
        u.join("config").join("shortcuts.vdf")
    }

    fn foreign_file() -> Vec<u8> {
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(1, "Other Game", "\"/usr/bin/flatpak\"", 5))
            .expect("push");
        sc.to_bytes().expect("bytes")
    }

    fn grid_names(appid: u32) -> [String; 5] {
        [
            format!("{appid}p.png"),
            format!("{appid}.png"),
            format!("{appid}_hero.png"),
            format!("{appid}_logo.png"),
            format!("{appid}_icon.png"),
        ]
    }

    #[test]
    fn writes_entry_and_art_for_every_user() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let a = user(&root, "111");
        let b = user(&root, "222");
        let foreign = foreign_file();
        fs::write(vdf_of(&b), &foreign).expect("write");
        let reports = apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        assert_eq!(reports.len(), 2);
        for r in &reports {
            assert_eq!(r.problem, None, "{r:?}");
            assert!(r.created);
            let appid = r.appid.expect("appid");
            let sc = Shortcuts::parse(&fs::read(vdf_of(&r.user_dir)).expect("read")).expect("p");
            let i = find_launcher(&sc, Path::new(EXE)).expect("ours");
            assert_eq!(sc.entries()[i].get_u32("appid"), Some(appid));
            let grid = r.user_dir.join("config").join("grid");
            let icon = grid.join(format!("{appid}_icon.png"));
            assert_eq!(
                sc.entries()[i].get_str("icon"),
                Some(icon.to_string_lossy().as_bytes())
            );
            let want: [&[u8]; 5] = [b"portrait", b"wide", b"hero", b"logo", b"icon"];
            for (name, bytes) in grid_names(appid).iter().zip(want) {
                assert_eq!(fs::read(grid.join(name)).expect(name), bytes);
            }
        }
        let after = fs::read(vdf_of(&b)).expect("read");
        assert_eq!(after[..foreign.len() - 2], foreign[..foreign.len() - 2]);
        let sc = Shortcuts::parse(&after).expect("p");
        assert_eq!(sc.entries().len(), 2);
        assert!(fs::read(vdf_of(&a)).is_ok());
        // A second run changes nothing and makes no further backup.
        let again = apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        assert!(again.iter().all(|r| !r.created && r.problem.is_none()));
        assert_eq!(fs::read(vdf_of(&b)).expect("read"), after);
        let baks = fs::read_dir(b.join("config"))
            .expect("ls")
            .filter(|e| {
                e.as_ref()
                    .is_ok_and(|e| e.file_name().to_string_lossy().contains("pgl-bak"))
            })
            .count();
        assert_eq!(baks, 1);
    }

    #[test]
    fn backup_written_before_change() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "111");
        let foreign = foreign_file();
        fs::write(vdf_of(&u), &foreign).expect("write");
        apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        let cfg = u.join("config");
        assert_eq!(
            fs::read(cfg.join("shortcuts.vdf.pgl-bak")).expect("bak"),
            foreign
        );
        // Later changes keep the first backup and add dated ones, at most three.
        for n in 0..5 {
            let other = format!("/opt/pgl{n}/playergency-launcher");
            let r = apply(&[native(&root)], Path::new(&other), &art(), Mode::Full);
            assert_eq!(r[0].problem, None);
        }
        assert_eq!(
            fs::read(cfg.join("shortcuts.vdf.pgl-bak")).expect("bak"),
            foreign
        );
        let dated = fs::read_dir(&cfg)
            .expect("ls")
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("shortcuts.vdf.pgl-bak.")
            })
            .count();
        assert_eq!(dated, 3);
    }

    #[test]
    fn no_backup_for_a_new_file() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "111");
        apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        assert!(vdf_of(&u).exists());
        assert!(!u.join("config").join("shortcuts.vdf.pgl-bak").exists());
    }

    #[test]
    fn corrupt_vdf_left_untouched_and_reported() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "111");
        fs::write(vdf_of(&u), b"\0shortcuts\0\x00garbage").expect("write");
        let r = apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        assert_eq!(r.len(), 1);
        assert!(matches!(r[0].problem, Some(UserProblem::CorruptVdf(_))));
        assert_eq!(r[0].appid, None);
        assert_eq!(
            fs::read(vdf_of(&u)).expect("read"),
            b"\0shortcuts\0\x00garbage"
        );
        let names: Vec<_> = fs::read_dir(u.join("config"))
            .expect("ls")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names, ["shortcuts.vdf"]);
    }

    #[test]
    fn artwork_only_does_not_touch_vdf() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let with = user(&root, "111");
        let without = user(&root, "222");
        // Ours exists for 111, with a stale name: the VDF must stay as it is anyway.
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(77, "stale", &format!("\"{EXE}\""), 0))
            .expect("push");
        let raw = sc.to_bytes().expect("b");
        fs::write(vdf_of(&with), &raw).expect("w");
        let foreign = foreign_file();
        fs::write(vdf_of(&without), &foreign).expect("w");
        let r = apply(&[native(&root)], Path::new(EXE), &art(), Mode::ArtworkOnly);
        assert_eq!(r.len(), 2);
        let r1 = r.iter().find(|r| r.user_dir == with).expect("111");
        assert_eq!(
            (r1.appid, r1.created, &r1.problem),
            (Some(77), false, &None)
        );
        let r2 = r.iter().find(|r| r.user_dir == without).expect("222");
        assert_eq!(r2.problem, Some(UserProblem::NoEntry));
        assert_eq!(fs::read(vdf_of(&with)).expect("r"), raw);
        assert_eq!(fs::read(vdf_of(&without)).expect("r"), foreign);
        assert!(with.join("config/grid/77_hero.png").exists());
        assert!(!without.join("config/grid").exists());
        assert!(!with.join("config/shortcuts.vdf.pgl-bak").exists());
    }

    #[test]
    fn grid_files_rewritten_only_when_different() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "111");
        let r = apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        let appid = r[0].appid.expect("appid");
        let grid = u.join("config/grid");
        let hero = grid.join(format!("{appid}_hero.png"));
        let ino = |p: &Path| crate::testing::file_id(p);
        let before = ino(&hero);
        let logo = grid.join(format!("{appid}_logo.png"));
        fs::write(&logo, b"changed by hand").expect("w");
        apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        assert_eq!(ino(&hero), before);
        assert_eq!(fs::read(&logo).expect("r"), b"logo");
    }

    /// Security M2: a `shortcuts.vdf` that is not a regular file (a FIFO nobody writes to)
    /// is reported at once instead of blocking the thread, and a huge one is refused after
    /// reading one byte more than the parser takes; neither account is touched.
    #[cfg(unix)]
    #[test]
    fn a_fifo_or_huge_vdf_is_reported_without_waiting() {
        use crate::os::fs::FileTypeExt as _;
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let fifo = user(&root, "111");
        let made = std::process::Command::new("mkfifo")
            .arg(vdf_of(&fifo))
            .status();
        assert!(made.is_ok_and(|s| s.success()), "mkfifo");
        let huge = user(&root, "222");
        fs::write(vdf_of(&huge), vec![0u8; 3 * MAX_INPUT]).expect("w");
        let started = std::time::Instant::now();
        let r = apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(r.len(), 2);
        for report in &r {
            let problem = report.problem.as_ref().expect("a problem");
            if report.user_dir == fifo {
                assert!(matches!(problem, UserProblem::Io(_)), "{problem:?}");
            } else {
                assert!(matches!(problem, UserProblem::CorruptVdf(_)), "{problem:?}");
            }
            assert_eq!(report.appid, None);
        }
        assert!(
            fs::symlink_metadata(vdf_of(&fifo))
                .expect("m")
                .file_type()
                .is_fifo()
        );
        assert!(!fifo.join("config/grid").exists() && !huge.join("config/grid").exists());
        assert_eq!(
            fs::metadata(vdf_of(&huge)).expect("m").len(),
            3 * MAX_INPUT as u64
        );
    }

    /// Security M1, pinned as it stands: a symlinked picture is replaced by a file of ours
    /// (the link's target is never written), a symlinked `grid` folder is followed (it is
    /// the user's own folder, as Steam follows it), and a FIFO in its place is replaced
    /// without being read.
    #[cfg(unix)]
    #[test]
    fn grid_links_files_replaced_folder_followed() {
        use crate::os::fs::{FileTypeExt as _, symlink};
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "111");
        let appid = apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full)[0]
            .appid
            .expect("appid");
        let grid = u.join("config/grid");
        let hero = grid.join(format!("{appid}_hero.png"));
        let logo = grid.join(format!("{appid}_logo.png"));
        let elsewhere = t.path().join("elsewhere.png");
        fs::write(&elsewhere, b"not ours").expect("w");
        fs::remove_file(&hero).expect("rm");
        symlink(&elsewhere, &hero).expect("ln");
        fs::remove_file(&logo).expect("rm");
        let made = std::process::Command::new("mkfifo").arg(&logo).status();
        assert!(made.is_ok_and(|s| s.success()), "mkfifo");
        let r = apply(&[native(&root)], Path::new(EXE), &art(), Mode::ArtworkOnly);
        assert_eq!(r[0].problem, None);
        let meta = fs::symlink_metadata(&hero).expect("m");
        assert!(meta.file_type().is_file() && !meta.file_type().is_fifo());
        assert_eq!(fs::read(&hero).expect("r"), b"hero");
        assert_eq!(fs::read(&elsewhere).expect("r"), b"not ours");
        assert!(
            fs::symlink_metadata(&logo)
                .expect("m")
                .file_type()
                .is_file()
        );
        assert_eq!(fs::read(&logo).expect("r"), b"logo");

        // The folder itself a link: the pictures land in its target.
        let target = t.path().join("grid-elsewhere");
        fs::create_dir(&target).expect("mkdir");
        fs::remove_dir_all(&grid).expect("rm");
        symlink(&target, &grid).expect("ln");
        let r = apply(&[native(&root)], Path::new(EXE), &art(), Mode::ArtworkOnly);
        assert_eq!(r[0].problem, None);
        assert!(
            fs::symlink_metadata(&grid)
                .expect("m")
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read(target.join(format!("{appid}_hero.png"))).expect("r"),
            b"hero"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_vdf_is_written_through_the_link() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "11111111");
        let real = t.path().join("real-shortcuts.vdf");
        let foreign = foreign_file();
        fs::write(&real, &foreign).expect("w");
        std::os::unix::fs::symlink(&real, vdf_of(&u)).expect("symlink");
        let r = apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        assert_eq!(r[0].problem, None);
        let meta = fs::symlink_metadata(vdf_of(&u)).expect("m");
        assert!(meta.file_type().is_symlink(), "the link must stay a link");
        let sc = Shortcuts::parse(&fs::read(&real).expect("r")).expect("p");
        assert_eq!(sc.entries().len(), 2);
        assert_eq!(
            fs::read(u.join("config/shortcuts.vdf.pgl-bak")).expect("bak"),
            foreign
        );
    }

    #[cfg(unix)]
    #[test]
    fn dangling_vdf_link_is_reported_and_kept() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "11111111");
        std::os::unix::fs::symlink(t.path().join("gone"), vdf_of(&u)).expect("symlink");
        let r = apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        assert!(matches!(r[0].problem, Some(UserProblem::Io(_))), "{r:?}");
        assert!(
            fs::symlink_metadata(vdf_of(&u))
                .expect("m")
                .file_type()
                .is_symlink()
        );
        assert!(!t.path().join("gone").exists());
        assert!(!u.join("config/grid").exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_account_folder_is_written() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        fs::create_dir_all(root.join("userdata")).expect("mkdir");
        let moved = t.path().join("moved/22222222");
        fs::create_dir_all(moved.join("config")).expect("mkdir");
        std::os::unix::fs::symlink(&moved, root.join("userdata/22222222")).expect("symlink");
        let r = apply(&[native(&root)], Path::new(EXE), &art(), Mode::Full);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].problem, None);
        assert!(vdf_of(&moved).exists());
    }

    #[test]
    fn the_old_id_migration_touches_only_accounts_that_hold_it() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let with_old = user(&root, "111");
        let without = user(&root, "222");
        let mut sc = Shortcuts::empty();
        let old = steam_entry(0x8000_0042, APP_NAME, "\"/usr/bin/flatpak\"", 5);
        sc.push(with(old, "LaunchOptions", "run gg.playergency.Launcher"))
            .unwrap();
        fs::create_dir_all(vdf_of(&with_old).parent().unwrap()).unwrap();
        fs::write(vdf_of(&with_old), sc.to_bytes().unwrap()).unwrap();
        assert!(old_flatpak_entry_in(&[native(&root)]));
        let reports = migrate_old_flatpak_id(&[native(&root)], &art());
        assert_eq!(reports.len(), 1);
        assert!(reports[0].problem.is_none() && !reports[0].created);
        assert_eq!(reports[0].appid, Some(0x8000_0042));
        let sc = Shortcuts::parse(&fs::read(vdf_of(&with_old)).unwrap()).unwrap();
        assert!(!has_old_flatpak_entry(&sc));
        assert_eq!(sc.entries().len(), 1);
        assert!(
            !vdf_of(&without).exists(),
            "an account without the old entry gets nothing"
        );
        assert!(!old_flatpak_entry_in(&[native(&root)]));
        assert!(migrate_old_flatpak_id(&[native(&root)], &art()).is_empty());
    }

    /// The first start's question „is the launcher in Steam already?” (install.sh's add): read only, our entry on any
    /// account of a native Steam; nothing, another game only, a broken file or a Flatpak Steam's entry is no.
    #[test]
    fn entry_in_finds_our_entry_and_writes_nothing() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let none = user(&root, "111");
        let other = user(&root, "222");
        assert!(!entry_in(&[native(&root)], Path::new(EXE)));
        fs::write(vdf_of(&other), foreign_file()).unwrap();
        fs::write(vdf_of(&none), b"not a vdf").unwrap();
        assert!(!entry_in(&[native(&root)], Path::new(EXE)));
        let flatpak = SteamInstall {
            root: root.clone(),
            kind: InstallKind::Flatpak,
        };
        let ours = user(&root, "333");
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(0x8000_0007, APP_NAME, &format!("\"{EXE}\""), 5))
            .unwrap();
        let bytes = sc.to_bytes().unwrap();
        fs::write(vdf_of(&ours), &bytes).unwrap();
        assert!(!entry_in(std::slice::from_ref(&flatpak), Path::new(EXE)));
        assert!(entry_in(&[native(&root)], Path::new(EXE)));
        // install.sh's copy elsewhere (found by its file name) counts too.
        assert!(entry_in(
            &[native(&root)],
            Path::new("/opt/x/playergency-launcher")
        ));
        // Read only: the files are as they were, no grid, no backup.
        assert_eq!(fs::read(vdf_of(&ours)).unwrap(), bytes);
        assert_eq!(fs::read(vdf_of(&none)).unwrap(), b"not a vdf");
        for u in [&none, &other, &ours] {
            assert!(!u.join("config/grid").exists());
            assert!(!u.join("config").join(BACKUP).exists());
        }
    }

    #[test]
    fn flatpak_install_is_not_written() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "111");
        let i = SteamInstall {
            root: root.clone(),
            kind: InstallKind::Flatpak,
        };
        let r = apply(&[i], Path::new(EXE), &art(), Mode::Full);
        assert!(r.is_empty());
        assert!(!vdf_of(&u).exists());
        assert!(!u.join("config/grid").exists());
    }

    /// Runs the upsert on a copy of a real file: `PGL_REAL_SHORTCUTS=<copy> cargo test -p pgl-core
    /// real_file_upsert -- --ignored`. Expects the Deck's file (four entries, ours added by hand last).
    #[test]
    #[ignore = "needs a copy of a real shortcuts.vdf"]
    fn real_file_upsert() {
        let path = std::env::var("PGL_REAL_SHORTCUTS").expect("PGL_REAL_SHORTCUTS");
        let raw = fs::read(path).expect("read");
        let before = Shortcuts::parse(&raw).expect("parse");
        let n = before.entries().len();
        let mut sc = before.clone();
        let up = upsert_launcher(&mut sc, Path::new(EXE), icon_in("/g")).expect("upsert");
        assert!(!up.created);
        let once = sc.to_bytes().expect("bytes");
        let after = Shortcuts::parse(&once).expect("reparse");
        assert_eq!(after.entries().len(), n);
        for i in (0..n).filter(|&i| i != up.index) {
            let (a, b) = (&after.entries()[i], &before.entries()[i]);
            assert_eq!((a.key(), a.fields()), (b.key(), b.fields()), "entry {i}");
        }
        // Every byte before our entry is unchanged: `0x00 <key> 0x00 0x02 appid`.
        let mut pat = vec![0u8];
        pat.extend_from_slice(before.entries()[up.index].key());
        pat.extend_from_slice(b"\0\x02appid\0");
        let cut = raw
            .windows(pat.len())
            .position(|w| w == pat.as_slice())
            .expect("ours in raw");
        assert_eq!(once[..cut], raw[..cut]);
        let e = &after.entries()[up.index];
        let old = &before.entries()[up.index];
        assert_eq!(e.get_u32("appid"), old.get_u32("appid"));
        assert_eq!(e.get_u32("LastPlayTime"), old.get_u32("LastPlayTime"));
        assert_eq!(e.get("sortas"), old.get("sortas"));
        assert_eq!(e.get_str("AppName"), Some(APP_NAME.as_bytes()));
        let mut again = after.clone();
        upsert_launcher(&mut again, Path::new(EXE), icon_in("/g")).expect("again");
        assert_eq!(again.to_bytes().expect("b"), once);
        eprintln!("appid kept: {}", up.appid);
    }

    // ---- the test build's move (crate::testsplit) ----

    const LEGACY: &str = "/home/deck/.local/share/playergency-launcher/bin/playergency-launcher";
    const MOVED: &str =
        "/home/deck/.local/share/playergency-launcher-test/bin/playergency-launcher";

    #[test]
    fn the_legacy_entry_becomes_this_builds_own_with_a_new_appid() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "111");
        let old_appid = shortcut_appid(&format!("\"{LEGACY}\""), "Playergency Launcher");
        let mut sc = Shortcuts::parse(&foreign_file()).expect("p");
        sc.push(steam_entry(
            old_appid,
            "Playergency Launcher",
            &format!("\"{LEGACY}\""),
            77,
        ))
        .expect("push");
        fs::write(vdf_of(&u), sc.to_bytes().expect("b")).expect("write");
        let grid = u.join("config").join("grid");
        fs::create_dir_all(&grid).expect("grid");
        for n in grid_names(old_appid) {
            fs::write(grid.join(n), b"red").expect("art");
        }
        // Steam's play time of the entry, under its appid (a shortcut's minutes live there, not in the entry).
        let key = |id: u32| crate::steam::localconfig::app_key(id);
        let local = |id: u32| {
            format!(
                "\"UserLocalConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\t\t\t{{\n\t\t\t\t\"apps\"\n\t\t\t\t{{\n\t\t\t\t\t\"{}\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"Playtime\"\t\t\"2\"\n\t\t\t\t\t}}\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n",
                key(id)
            )
        };
        let localconfig = u.join("config").join("localconfig.vdf");
        fs::write(&localconfig, local(old_appid)).expect("localconfig");
        let installs = [native(&root)];
        assert!(legacy_exe_entry_in(&installs, &[Path::new(LEGACY)]));
        let reports = migrate_legacy_exe(&installs, &[Path::new(LEGACY)], Path::new(MOVED), &art());
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].problem, None);
        let appid = reports[0].appid.expect("appid");
        assert_eq!(appid, shortcut_appid(&format!("\"{MOVED}\""), APP_NAME));
        assert_ne!(appid, old_appid);
        let sc = Shortcuts::parse(&fs::read(vdf_of(&u)).expect("read")).expect("p");
        assert_eq!(
            sc.entries().len(),
            2,
            "rewritten in place, never a second entry"
        );
        let e = &sc.entries()[1];
        assert_eq!(e.get_str("AppName"), Some(APP_NAME.as_bytes()));
        assert_eq!(e.get_str("Exe"), Some(format!("\"{MOVED}\"").as_bytes()));
        assert_eq!(e.get_u32("LastPlayTime"), Some(77), "play time kept");
        assert_eq!(
            fs::read_to_string(&localconfig).expect("read"),
            local(appid),
            "Steam's play time follows the new appid"
        );
        assert_eq!(
            fs::read_to_string(u.join("config").join("localconfig.vdf.pgl-bak")).expect("bak"),
            local(old_appid)
        );
        for n in grid_names(appid) {
            assert!(grid.join(&n).is_file(), "{n}");
        }
        for n in grid_names(old_appid) {
            assert!(!grid.join(&n).exists(), "{n}");
        }
        assert!(!legacy_exe_entry_in(&installs, &[Path::new(LEGACY)]));
        // Again: nothing to do.
        assert!(
            migrate_legacy_exe(&installs, &[Path::new(LEGACY)], Path::new(MOVED), &art())
                .is_empty()
        );
    }

    #[test]
    fn the_legacy_entry_goes_when_this_builds_own_is_there() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "111");
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(
            1,
            "Playergency Launcher",
            &format!("\"{LEGACY}\""),
            0,
        ))
        .expect("push");
        sc.push(steam_entry(2, "Other Game", "\"/usr/bin/x\"", 0))
            .expect("push");
        sc.push(steam_entry(3, APP_NAME, &format!("\"{MOVED}\""), 0))
            .expect("push");
        fs::write(vdf_of(&u), sc.to_bytes().expect("b")).expect("write");
        let reports = migrate_legacy_exe(
            &[native(&root)],
            &[Path::new(LEGACY)],
            Path::new(MOVED),
            &art(),
        );
        assert_eq!(reports[0].problem, None);
        assert_eq!(reports[0].appid, Some(3));
        let sc = Shortcuts::parse(&fs::read(vdf_of(&u)).expect("read")).expect("p");
        let keys: Vec<&[u8]> = sc.entries().iter().map(|e| e.key()).collect();
        assert_eq!(keys, [b"0".as_slice(), b"1".as_slice()], "renumbered");
        assert_eq!(
            sc.entries()[0].get_str("AppName"),
            Some(b"Other Game".as_slice())
        );
    }

    #[test]
    fn the_other_launchers_entry_is_never_taken_by_its_file_name() {
        let other = if crate::identity::current().is_test() {
            crate::identity::STABLE
        } else {
            crate::identity::TEST
        };
        let theirs = format!(
            "\"/home/u/.local/share/{}/bin/playergency-launcher\"",
            other.data_dir
        );
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(1, other.name, &theirs, 0))
            .expect("push");
        assert_eq!(
            find_launcher(&sc, Path::new("/elsewhere/playergency-launcher")),
            None
        );
        // Named as ours but in the other's folder: still theirs.
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(1, "playergency-launcher", &theirs, 0))
            .expect("push");
        assert_eq!(
            find_launcher(&sc, Path::new("/elsewhere/playergency-launcher")),
            None
        );
        // A hand-added entry of no one in particular is still found.
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(
            1,
            "playergency-launcher",
            "\"/opt/pgl/playergency-launcher\"",
            0,
        ))
        .expect("push");
        assert_eq!(
            find_launcher(&sc, Path::new("/elsewhere/playergency-launcher")),
            Some(0)
        );
    }

    #[test]
    fn steamos_s_entry_of_the_old_menu_file_is_migrated_too() {
        // SteamOS's "Add to Steam" makes an entry that runs the menu file itself.
        let desk = "/home/deck/.local/share/applications/playergency-launcher.desktop";
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path().join("Steam");
        let u = user(&root, "111");
        let mut sc = Shortcuts::empty();
        sc.push(steam_entry(
            9,
            "Playergency Launcher",
            &format!("\"{desk}\""),
            3,
        ))
        .expect("push");
        fs::write(vdf_of(&u), sc.to_bytes().expect("b")).expect("write");
        let legacy = [Path::new(LEGACY), Path::new(desk)];
        let reports = migrate_legacy_exe(&[native(&root)], &legacy, Path::new(MOVED), &art());
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].problem, None);
        let sc = Shortcuts::parse(&fs::read(vdf_of(&u)).expect("read")).expect("p");
        assert_eq!(
            sc.entries()[0].get_str("Exe"),
            Some(format!("\"{MOVED}\"").as_bytes())
        );
        assert!(!legacy_exe_entry_in(&[native(&root)], &legacy));
    }
}
