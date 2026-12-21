//! Windows' side of the installer: known folders, the display language, the "Installed apps" entry (HKCU), shortcuts
//! with our AppUserModelID, starting programs. Safe APIs only: `windows-registry`, winsafe's COM shell link, std.

use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows_registry::CURRENT_USER;
use winsafe::{self as w, co, prelude::*};

use super::engine::System;
use super::plan::{self, Value};

/// CREATE_NO_WINDOW: a helper (cmd.exe) without a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP: the started launcher outlives the installer.
const DETACHED: u32 = 0x0000_0008 | 0x0000_0200;
/// CREATE_BREAKAWAY_FROM_JOB: out of the parent's job object, which may kill its processes when it ends (an ssh
/// session does: the first setupcheck's hand-over copy died with the session, W6; Steam runs games in jobs too).
const BREAKAWAY: u32 = 0x0100_0000;

/// Spawns `cmd` out of the parent's job when the job allows it, else inside it.
fn spawn_free(cmd: &mut Command, flags: u32) -> std::io::Result<()> {
    match cmd.creation_flags(flags | BREAKAWAY).spawn() {
        Ok(_) => Ok(()),
        Err(_) => cmd.creation_flags(flags).spawn().map(drop),
    }
}

fn known(id: &co::KNOWNFOLDERID) -> Option<PathBuf> {
    w::SHGetKnownFolderPath(id, co::KF::DEFAULT, None)
        .ok()
        .map(PathBuf::from)
}

/// `%LOCALAPPDATA%`.
pub fn local_app_data() -> Option<PathBuf> {
    known(&co::KNOWNFOLDERID::LocalAppData)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
}

/// The user's Start menu Programs folder.
pub fn start_menu() -> Option<PathBuf> {
    known(&co::KNOWNFOLDERID::Programs)
}

/// The user's desktop (wherever it was moved, OneDrive included).
pub fn desktop() -> Option<PathBuf> {
    known(&co::KNOWNFOLDERID::Desktop)
}

pub fn profile() -> Option<PathBuf> {
    known(&co::KNOWNFOLDERID::Profile)
}

/// Windows' display languages, the preferred first: the user's choice when set, else the machine's.
pub fn ui_languages() -> Vec<String> {
    let multi = |path: &str, name: &str| {
        CURRENT_USER
            .open(path)
            .and_then(|k| k.get_multi_string(name))
            .unwrap_or_default()
    };
    let user = multi(r"Control Panel\Desktop", "PreferredUILanguages");
    if !user.is_empty() {
        return user;
    }
    let machine = multi(
        r"Control Panel\Desktop\MuiCached",
        "MachinePreferredUILanguages",
    );
    if !machine.is_empty() {
        return machine;
    }
    CURRENT_USER
        .open(r"Control Panel\International")
        .and_then(|k| k.get_string("LocaleName"))
        .map(|l| vec![l])
        .unwrap_or_default()
}

/// What the "Installed apps" entry says is installed.
#[derive(Debug, Clone)]
pub struct Installed {
    pub dir: PathBuf,
    pub version: Option<String>,
}

/// The install the entry names, if its program is still there.
pub fn installed() -> Option<Installed> {
    let key = CURRENT_USER.open(plan::UNINSTALL_KEY).ok()?;
    let dir = PathBuf::from(key.get_string("InstallLocation").ok()?);
    dir.join(plan::EXE).is_file().then(|| Installed {
        dir,
        version: key.get_string("DisplayVersion").ok(),
    })
}

/// Whether the entry names `dir` (the uninstaller removes only its own entry).
pub fn entry_names(dir: &Path) -> bool {
    let Some(named) = CURRENT_USER
        .open(plan::UNINSTALL_KEY)
        .and_then(|k| k.get_string("InstallLocation"))
        .ok()
    else {
        return false;
    };
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    canon(Path::new(&named)) == canon(dir)
}

/// After a self-update the entry's version and size follow the program (`pgl_app::update`, at the health mark). Only
/// when the entry names this program's folder.
pub fn refresh_entry(dir: &Path, version: &str) -> Result<(), String> {
    if !entry_names(dir) {
        return Ok(());
    }
    let key = CURRENT_USER
        .create(plan::UNINSTALL_KEY)
        .map_err(|e| format!("registry: {e}"))?;
    if key.get_string("DisplayVersion").ok().as_deref() != Some(version) {
        key.set_string("DisplayVersion", version)
            .map_err(|e| format!("registry: {e}"))?;
        let size = super::engine::installed_size(dir);
        key.set_u32("EstimatedSize", plan::size_kb(size))
            .map_err(|e| format!("registry: {e}"))?;
    }
    Ok(())
}

/// The folder an "Installed apps" entry (`key` under HKCU) names, whether or not its program is there.
pub fn entry_dir(key: &str) -> Option<PathBuf> {
    CURRENT_USER
        .open(key)
        .and_then(|k| k.get_string("InstallLocation"))
        .ok()
        .map(PathBuf::from)
}

/// Writes `values` into the entry `key` under HKCU.
pub fn write_entry_at(key: &str, values: &[(&'static str, Value)]) -> Result<(), String> {
    let k = CURRENT_USER
        .create(key)
        .map_err(|e| format!("registry {key}: {e}"))?;
    for (name, value) in values {
        match value {
            Value::Str(s) => k.set_string(name, s),
            Value::Dword(d) => k.set_u32(name, *d),
        }
        .map_err(|e| format!("registry {name}: {e}"))?;
    }
    Ok(())
}

/// Removes the entry `key` under HKCU (none there: done).
pub fn remove_entry_at(key: &str) -> Result<(), String> {
    match CURRENT_USER.open(key) {
        Err(_) => Ok(()),
        Ok(_) => CURRENT_USER
            .remove_tree(key)
            .map_err(|e| format!("registry: {e}")),
    }
}

/// The real system.
pub struct Windows;

impl System for Windows {
    fn shortcut(&self, at: &Path, target: &Path) -> Result<(), String> {
        shortcut(at, target)
    }

    fn write_entry(&self, values: &[(&'static str, Value)]) -> Result<(), String> {
        write_entry_at(plan::UNINSTALL_KEY, values)
    }

    fn remove_entry(&self) -> Result<(), String> {
        remove_entry_at(plan::UNINSTALL_KEY)
    }
}

/// A shortcut to `target` at `at`: Windows' shell link (path, working folder, icon, description), saved by Windows,
/// then our AppUserModelID added to the file (`lnk`).
pub fn shortcut(at: &Path, target: &Path) -> Result<(), String> {
    if let Some(parent) = at.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let com = |what: &str, e: co::HRESULT| format!("shortcut {}: {what}: {e}", at.display());
    {
        let _com = w::CoInitializeEx(co::COINIT::APARTMENTTHREADED | co::COINIT::DISABLE_OLE1DDE)
            .map_err(|e| com("COM", e))?;
        let link = w::CoCreateInstance::<w::IShellLink>(
            &co::CLSID::ShellLink,
            None::<&w::IUnknown>,
            co::CLSCTX::INPROC_SERVER,
        )
        .map_err(|e| com("create", e))?;
        let target_s = target.display().to_string();
        link.SetPath(&target_s).map_err(|e| com("path", e))?;
        if let Some(dir) = target.parent() {
            link.SetWorkingDirectory(&dir.display().to_string())
                .map_err(|e| com("folder", e))?;
        }
        link.SetIconLocation(&target_s, 0)
            .map_err(|e| com("icon", e))?;
        link.SetDescription(plan::PRODUCT)
            .map_err(|e| com("description", e))?;
        let file = link
            .QueryInterface::<w::IPersistFile>()
            .map_err(|e| com("persist", e))?;
        file.Save(Some(&at.display().to_string()), true)
            .map_err(|e| com("save", e))?;
    }
    let bytes = std::fs::read(at).map_err(|e| format!("{}: {e}", at.display()))?;
    let with_id = super::lnk::with_app_id(&bytes, plan::APP_USER_MODEL_ID)
        .map_err(|e| format!("{}: {e}", at.display()))?;
    let part = at.with_extension("lnk.part");
    std::fs::write(&part, with_id).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, at).map_err(|e| format!("{}: {e}", at.display()))
}

/// Starts the installed launcher on its own (the installer exits after).
pub fn start_launcher(exe: &Path) -> Result<(), String> {
    let mut cmd = Command::new(exe);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    spawn_free(&mut cmd, DETACHED).map_err(|e| format!("{}: {e}", exe.display()))
}

/// Asks every running launcher (by its program name, never this process: Modify runs as the same program) to close,
/// as its window's close button does: taskkill without /F posts WM_CLOSE, and the launcher quits by itself – or
/// refuses while a game runs. Never forced.
pub fn close_launcher() -> Result<(), String> {
    let own = format!("PID ne {}", std::process::id());
    let mut cmd = Command::new("taskkill.exe");
    cmd.args(["/IM", plan::EXE, "/FI", &own])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    cmd.status().map(drop).map_err(|e| format!("taskkill: {e}"))
}

/// The uninstaller hands its work to a copy of itself in %TEMP% (a running program cannot delete its own file) and
/// exits; the copy waits for the install folder's program to be free. Returns the copy's process.
pub fn hand_over(own: &Path, dir: &Path, rest: &[String]) -> Result<(), String> {
    let temp =
        std::env::temp_dir().join(format!("playergency-uninstall-{}.exe", std::process::id()));
    std::fs::copy(own, &temp).map_err(|e| format!("{}: {e}", temp.display()))?;
    let mut cmd = Command::new(&temp);
    cmd.arg("--uninstall").arg("--handoff").arg(dir).args(rest);
    cmd.current_dir(std::env::temp_dir());
    spawn_free(&mut cmd, DETACHED).map_err(|e| format!("{}: {e}", temp.display()))
}

/// Deletes this program's own file (the %TEMP% copy) a few seconds after it exits, by a hidden cmd.exe.
pub fn delete_after_exit(own: &Path) {
    let quoted = format!("\"{}\"", own.display());
    let mut cmd = Command::new("cmd.exe");
    cmd.raw_arg(format!(
        "/d /c ping -n 4 127.0.0.1 >nul & del /f /q {quoted}"
    ))
    .current_dir(std::env::temp_dir());
    let _ = spawn_free(&mut cmd, CREATE_NO_WINDOW);
}
