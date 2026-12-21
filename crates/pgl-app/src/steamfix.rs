//! The test build's Steam rename where Steam never closes (Linux). Its move (`crate::testsplit`) rewrites Steam's old
//! entry (new name, new appid, play time, pictures) only while Steam is closed, and in a gaming session (SteamOS's
//! Gaming Mode on the Deck and the Frame, Bazzite's deck builds) nothing in normal use closes it: `steam -shutdown` is
//! restarted at once. So when the rewrite has to wait, the finishing step arms a one-shot systemd user unit that runs
//! the launcher's own rename ([`FLAG`]) at the next session start, before Steam is started, and removes itself.
//!
//! Where it sits: every session's Steam starts after `graphical-session-pre.target` (SteamOS: `gamescope-session.service`
//! after it, `steam-launcher.service` after `graphical-session.target`; Bazzite: `gamescope-session-plus@.service` after
//! it, Steam inside; Plasma's Desktop Mode: `plasma-core.target` wants it, the autostarted Steam comes after
//! `graphical-session.target`). The unit is wanted by that target and ordered before it, so it runs at every session
//! start (the target stops when unneeded) and Steam waits for it, at most [`TIMEOUT_S`] seconds; a failure never stops
//! Steam (wanted, not required). Nothing to rename: it removes itself and does nothing else.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The hidden flag the unit runs (`Mode::FinishSteamRename`).
pub const FLAG: &str = "--finish-steam-rename";
/// The target whose start runs the unit.
pub const TARGET: &str = "graphical-session-pre.target";
/// The most a session start waits for the unit.
pub const TIMEOUT_S: u32 = 10;

/// The unit's file name: this build's own (`playergency-launcher-test-steamfix.service` for the test build).
pub fn unit_name() -> String {
    format!("{}-steamfix.service", crate::APP_ID)
}

/// systemd's folder of the user's own units: `$XDG_CONFIG_HOME/systemd/user`, else `~/.config/systemd/user`.
pub fn unit_dir(get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let abs = |k: &str| get(k).filter(|v| Path::new(v).is_absolute());
    abs("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| abs("HOME").map(|h| PathBuf::from(h).join(".config")))
        .map(|c| c.join("systemd").join("user"))
}

/// A path as one word of `ExecStart=` (quoted; `\` and `"` escaped, `%` and `$` doubled: no specifier, no variable).
fn exec_word(p: &Path) -> String {
    let s = p.to_string_lossy();
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' | '"' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The variables the unit passes on (each `(name, value)`): `XDG_DATA_HOME` when set at arming, so the rename finds
/// the same data folders as the launcher that armed it. A value systemd would read differently (quotes, backslashes,
/// `%`, `$`, control characters) is not passed.
pub fn passed_env(get: &dyn Fn(&str) -> Option<String>) -> Vec<(&'static str, String)> {
    ["XDG_DATA_HOME"]
        .into_iter()
        .filter_map(|k| {
            let v = get(k).filter(|v| Path::new(v).is_absolute())?;
            v.chars()
                .all(|c| !c.is_control() && !matches!(c, '"' | '\\' | '%' | '$'))
                .then_some((k, v))
        })
        .collect()
}

/// The unit for the program `exe`, with the variables `env`.
pub fn unit_text(exe: &Path, env: &[(&str, String)]) -> String {
    let env: String = env
        .iter()
        .map(|(k, v)| format!("Environment=\"{k}={v}\"\n"))
        .collect();
    format!(
        "[Unit]\n\
         Description={name}: its Steam entry renamed before Steam starts\n\
         # Written by the launcher; it removes itself once the rename is done or there is nothing to rename.\n\
         Before={TARGET}\n\
         \n\
         [Service]\n\
         Type=oneshot\n\
         {env}\
         ExecStart={exe} {FLAG}\n\
         TimeoutStartSec={TIMEOUT_S}\n\
         \n\
         [Install]\n\
         WantedBy={TARGET}\n",
        name = crate::IDENTITY.name,
        exe = exec_word(exe),
    )
}

fn wants_link(dir: &Path) -> PathBuf {
    dir.join(format!("{TARGET}.wants")).join(unit_name())
}

/// Writes the unit for `exe` into `dir` and enables it (the `.wants` link `systemctl enable` makes). Idempotent: `true`
/// when anything changed.
pub fn arm_in(dir: &Path, exe: &Path, env: &[(&str, String)]) -> std::io::Result<bool> {
    let file = dir.join(unit_name());
    let text = unit_text(exe, env);
    let mut changed = false;
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(dir)?;
        let part = dir.join(format!(".{}.part", unit_name()));
        std::fs::write(&part, &text)?;
        std::fs::rename(&part, &file)?;
        changed = true;
    }
    let link = wants_link(dir);
    if std::fs::read_link(&link).ok().as_deref() != Some(file.as_path()) {
        std::fs::create_dir_all(link.parent().unwrap_or(dir))?;
        let _ = std::fs::remove_file(&link);
        pgl_core::os::fs::symlink(&file, &link)?;
        changed = true;
    }
    Ok(changed)
}

/// Removes the unit and its link from `dir`. `true` when anything was there.
pub fn disarm_in(dir: &Path) -> std::io::Result<bool> {
    let mut removed = false;
    for p in [wants_link(dir), dir.join(unit_name())] {
        match std::fs::remove_file(&p) {
            Ok(()) => removed = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(removed)
}

/// Whether this user has a running systemd user manager (its private socket).
fn user_manager() -> bool {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .is_some_and(|d| d.is_absolute() && d.join("systemd").join("private").exists())
}

/// Set by the unit's own run ([`FLAG`] started by systemd): systemd is never asked to reload from inside the session's start. A
/// `daemon-reload` while that start is under way cancels its jobs (seen on the Deck: `gamescope-session.target`'s start
/// canceled, the session brought up again only by the next start). The removed unit stays loaded until the next reload
/// or boot; a session start before that runs it once more, finds nothing to rename and ends at once.
pub static IN_UNIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `systemctl --user daemon-reload` (never inside the unit's run, [`IN_UNIT`]), at most two seconds, its outcome ignored (the files are what counts: the next
/// session start reads them anyway).
fn daemon_reload() {
    if IN_UNIT.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Ok(mut child) = std::process::Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return;
    };
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Arms the unit for `exe` (the user's own unit folder; only with a systemd user manager). A line for the log.
pub fn arm(exe: &Path) -> String {
    let get = |k: &str| std::env::var(k).ok();
    let Some(dir) = unit_dir(&get).filter(|_| user_manager()) else {
        return "steamfix: no systemd user manager: the rename waits for a start with Steam closed"
            .into();
    };
    match arm_in(&dir, exe, &passed_env(&get)) {
        Ok(true) => {
            daemon_reload();
            format!(
                "steamfix: {} armed: Steam's entry is renamed at the next session start, before Steam",
                dir.join(unit_name()).display()
            )
        }
        Ok(false) => "steamfix: armed already".into(),
        Err(e) => format!("steamfix: arming {} failed: {e}", dir.display()),
    }
}

/// Removes the unit (the rename is done, or there is nothing to rename). A line for the log, `None` when there was
/// nothing.
pub fn disarm() -> Option<String> {
    let get = |k: &str| std::env::var(k).ok();
    let dir = unit_dir(&get)?;
    match disarm_in(&dir) {
        Ok(true) => {
            if user_manager() {
                daemon_reload();
            }
            Some(format!(
                "steamfix: {} removed",
                dir.join(unit_name()).display()
            ))
        }
        Ok(false) => None,
        Err(e) => Some(format!("steamfix: removing the unit failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_runs_the_rename_before_every_session_s_steam() {
        let t = unit_text(
            Path::new("/home/deck/.local/share/playergency-launcher-test/bin/playergency-launcher"),
            &[],
        );
        assert!(!t.contains("Environment="), "{t}");
        assert!(t.contains("\nBefore=graphical-session-pre.target\n"), "{t}");
        assert!(
            t.contains("\nWantedBy=graphical-session-pre.target\n"),
            "{t}"
        );
        assert!(
            t.contains("\nType=oneshot\n") && t.contains("\nTimeoutStartSec=10\n"),
            "{t}"
        );
        assert!(
            t.contains("\nExecStart=\"/home/deck/.local/share/playergency-launcher-test/bin/playergency-launcher\" --finish-steam-rename\n"),
            "{t}"
        );
        // Never required by Steam's units: a failure cannot hold Steam back.
        assert!(!t.contains("RequiredBy") && !t.contains("Requires"));
        assert_eq!(
            exec_word(Path::new("/a b/50%$x\"y\\z")),
            "\"/a b/50%%$$x\\\"y\\\\z\""
        );
        assert_eq!(unit_name(), format!("{}-steamfix.service", crate::APP_ID));
        // XDG_DATA_HOME of the arming launcher goes with it; one systemd would misread does not.
        let get = |k: &str| (k == "XDG_DATA_HOME").then(|| "/s/data".to_string());
        let env = passed_env(&get);
        assert_eq!(env, vec![("XDG_DATA_HOME", "/s/data".to_string())]);
        let t = unit_text(Path::new("/x/bin/playergency-launcher"), &env);
        assert!(
            t.contains("\nEnvironment=\"XDG_DATA_HOME=/s/data\"\nExecStart="),
            "{t}"
        );
        for bad in ["/s/50%", "/s/$x", "/s/\"q", "rel"] {
            let get = |k: &str| (k == "XDG_DATA_HOME").then(|| bad.to_string());
            assert!(passed_env(&get).is_empty(), "{bad}");
        }
        assert!(passed_env(&|_: &str| None).is_empty());
    }

    #[test]
    fn armed_once_removed_once() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("systemd/user");
        let exe = Path::new("/x/bin/playergency-launcher");
        assert!(arm_in(&dir, exe, &[]).unwrap());
        assert!(!arm_in(&dir, exe, &[]).unwrap(), "idempotent");
        let file = dir.join(unit_name());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), unit_text(exe, &[]));
        let link = dir
            .join("graphical-session-pre.target.wants")
            .join(unit_name());
        assert_eq!(std::fs::read_link(&link).unwrap(), file);
        // Another program path (moved again): rewritten.
        assert!(arm_in(&dir, Path::new("/y/bin/playergency-launcher"), &[]).unwrap());
        assert!(disarm_in(&dir).unwrap());
        assert!(!file.exists() && std::fs::symlink_metadata(&link).is_err());
        assert!(!disarm_in(&dir).unwrap(), "nothing left");
    }

    #[test]
    fn the_unit_folder_is_the_user_s() {
        let get = |k: &str| match k {
            "HOME" => Some("/home/deck".to_string()),
            _ => None,
        };
        assert_eq!(
            unit_dir(&get),
            Some(PathBuf::from("/home/deck/.config/systemd/user"))
        );
        let xdg = |k: &str| match k {
            "XDG_CONFIG_HOME" => Some("/c".to_string()),
            "HOME" => Some("/home/deck".to_string()),
            _ => None,
        };
        assert_eq!(unit_dir(&xdg), Some(PathBuf::from("/c/systemd/user")));
        let rel = |k: &str| (k == "HOME").then(|| "rel".to_string());
        assert_eq!(unit_dir(&rel), None);
    }
}
