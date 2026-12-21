//! The test build's own place and its move out of production's.
//!
//! The test installs up to 1.0.0-test.10 live where production lives. An old test updater swaps test.11 in
//! there (its contract is frozen), so this version moves itself, in three parts:
//!
//! 1. [`move_at_start`] / [`move_at_quit`] (`main`, no window, the old place's lock held): once this version is
//!    healthy there (its start guard's health mark: a rollback before that finds the old place as it was), and no
//!    game or other process runs from it, the data folder moves in one atomic exchange
//!    (`pgl_core::testsplit::move_root`). The old path is left holding only a link to the new program, so the old
//!    menu entry and Steam shortcut keep working until they are rewritten. The menu entry is rewritten at once and the
//!    program starts again from its new place.
//! 2. [`STEP`], a finishing step in the new place (`pgl_update::complete`, after the health mark, never under a game):
//!    the menu entry again (idempotent), Steam's entry of the old program becomes the test build's own (only while
//!    Steam is closed; until then the step fails and is tried at the next start), then the link and the empty old
//!    folders go: the production place is empty. A no-op on a fresh install and once done (marker in
//!    `bin/.update/finished.json`).
//! 3. `--move-old-test-install` (install.sh, before it installs a test build): part 1 for a test install that has not
//!    updated itself, so the script never makes a second install beside it.
//!
//! The production build never runs any of it.

use std::path::{Path, PathBuf};

use pgl_core::Layout;
use pgl_core::identity;
use pgl_core::testsplit::{self as core, Moved};
use pgl_update::complete::Step;
use pgl_update::install::{Paths, State};

/// The finishing step (part 2). Its id is never reused.
pub const STEP: Step = Step {
    id: "testsplit-old-place",
    run: finish_step,
};

/// `(old place, new place)` when this is the test build running as the old place's own test install with `layout`
/// on the old place (Linux).
fn legacy(layout: &Layout) -> Option<(PathBuf, PathBuf)> {
    if !crate::IDENTITY.is_test() || cfg!(not(target_os = "linux")) || in_flatpak() {
        return None;
    }
    let get = |k: &str| std::env::var(k).ok();
    let exe = std::env::current_exe().ok()?;
    let old = core::legacy_root(crate::IDENTITY, &get, &exe)?;
    let new = core::linux_root(crate::IDENTITY, &get)?;
    (layout.root() == old).then_some((old, new))
}

fn in_flatpak() -> bool {
    #[cfg(target_os = "linux")]
    {
        pgl_core::host::in_flatpak()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Whether the version running is healthy in the old place: the start guard's state names it healthy, or there is
/// no state (a program install.sh put there, which has no update to roll back).
fn healthy_here(old: &Path) -> bool {
    let paths = Paths::new(old.join("bin"), crate::EXE_NAME);
    if !paths.state_file().exists() {
        return true;
    }
    let state = State::load(&paths);
    let current = crate::release_version();
    state.healthy || state.installed.as_deref() != Some(current)
}

/// Part 1 at a start (after the start guard, before any window): the program to start in this process's place
/// once the install moved, else `None` (nothing to move, or deferred: the reason is logged).
pub fn move_at_start(layout: &Layout) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        return windows::move_at_start(layout);
    }
    #[allow(unreachable_code)]
    let (old, new) = legacy(layout)?;
    if !healthy_here(&old) {
        crate::diag::launcher_log_line(
            layout,
            "testsplit: the move to the test build's own place waits for this version's health mark",
        );
        return None;
    }
    move_now(layout, &old, &new).then(|| new.join("bin").join(crate::EXE_NAME))
}

/// Part 1 when the app quit normally (its window closed, no restart asked): the next start then already runs from
/// the new place. Nothing is started.
pub fn move_at_quit(layout: &Layout) {
    if let Some((old, new)) = legacy(layout)
        && healthy_here(&old)
    {
        move_now(layout, &old, &new);
    }
}

/// The move itself: the old place's lock held, nothing else running from it. True when it moved.
fn move_now(layout: &Layout, old: &Path, new: &Path) -> bool {
    let Ok(lock) = layout.lock() else {
        crate::diag::launcher_log_line(
            layout,
            "testsplit: the old place's lock is held (at the quit still by this launcher, else by another); moved at a later start",
        );
        return false;
    };
    let busy = core::users_of(old, std::process::id());
    let moved = core::move_root(old, new, &busy);
    drop(lock);
    let after = Layout::new(new);
    match moved {
        Ok(Moved::Done) => {
            crate::diag::launcher_log_line(
                &after,
                &format!(
                    "testsplit: moved {} to {} (the old path keeps a link until the menu entry and Steam are rewritten)",
                    old.display(),
                    new.display()
                ),
            );
            if let Err(e) = fix_menu(old, new) {
                crate::diag::launcher_log_line(&after, &format!("testsplit: menu entry: {e}"));
            }
            true
        }
        Ok(Moved::Deferred(why)) => {
            crate::diag::launcher_log_line(layout, &format!("testsplit: not moved yet: {why}"));
            false
        }
        Err(e) => {
            crate::diag::launcher_log_line(layout, &format!("testsplit: the move failed: {e}"));
            false
        }
    }
}

/// `--finish-steam-rename` (the `steamfix` unit, at a session start before Steam): the finishing step's Steam rename
/// and the rest of it now, then the unit removed. 0 done or nothing to do (the unit removed), 1 not now (the unit
/// stays for the next session start).
pub fn finish_steam_rename() -> (String, u8) {
    #[cfg(target_os = "linux")]
    {
        // Started by systemd (the unit; `INVOCATION_ID` is systemd's), not by hand.
        if std::env::var_os("INVOCATION_ID").is_some() {
            crate::steamfix::IN_UNIT.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let done = |line: String| {
            let mut line = line;
            if let Some(gone) = crate::steamfix::disarm() {
                line = format!("{line}; {gone}");
            }
            (line, 0)
        };
        if !crate::IDENTITY.is_test() || in_flatpak() {
            return done("steamfix: nothing to rename".into());
        }
        let Ok(layout) = Layout::from_env() else {
            return ("steamfix: no data folder".into(), 1);
        };
        if legacy_steam_programs(&layout).is_none() {
            return done("steamfix: nothing to rename (the move is finished)".into());
        }
        // A session restart: the last Steam may still be on its way out.
        let env = crate::backend::steam::SteamEnv::real(&layout);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while env.running() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        // The launcher itself running (it finishes the move at its own start): not now.
        let Ok(lock) = layout.lock() else {
            return (
                "steamfix: the launcher runs: left for the next session start".into(),
                1,
            );
        };
        let paths = Paths::new(layout.root().join("bin"), crate::EXE_NAME);
        let result = finish_step(&paths);
        drop(lock);
        let line = match result {
            Ok(()) => done(
                "steamfix: Steam's entry renamed and the move finished before Steam started".into(),
            ),
            Err(e) => (format!("steamfix: not finished: {e}"), 1),
        };
        crate::diag::launcher_log_line(&layout, &line.0);
        return line;
    }
    #[allow(unreachable_code)]
    ("steamfix: nothing to rename".into(), 0)
}

/// `--move-old-test-install` (install.sh, test build only): 0 moved or nothing to move, 1 deferred or failed (one
/// line why: the script then installs nothing).
pub fn move_old_install() -> (String, u8) {
    if !crate::IDENTITY.is_test() || cfg!(not(target_os = "linux")) {
        return ("testsplit: nothing to move".into(), 0);
    }
    let get = |k: &str| std::env::var(k).ok();
    if get("PGL_HOME").is_some_and(|v| Path::new(&v).is_absolute()) {
        return ("testsplit: PGL_HOME is set: nothing moved".into(), 0);
    }
    let (Some(old), Some(new)) = (
        core::linux_root(identity::STABLE, &get),
        core::linux_root(crate::IDENTITY, &get),
    ) else {
        return ("testsplit: no home folder".into(), 1);
    };
    if !core::is_test_install(&old.join("bin")) {
        return ("testsplit: no old test install to move".into(), 0);
    }
    let layout = Layout::new(&old);
    if move_now(&layout, &old, &new) {
        (
            format!("testsplit: moved {} to {}", old.display(), new.display()),
            0,
        )
    } else {
        (
            format!(
                "testsplit: the old test install in {} could not be moved now (a game or the launcher runs from it, or {} is taken): see its logs/launcher.log",
                old.display(),
                new.display()
            ),
            1,
        )
    }
}

/// Part 2 (the finishing step): in the new place, while the old place is our forwarding link.
fn finish_step(paths: &Paths) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        return windows::finish_step(paths);
    }
    #[allow(unreachable_code)]
    if !crate::IDENTITY.is_test() || cfg!(not(target_os = "linux")) || in_flatpak() {
        return Ok(());
    }
    let get = |k: &str| std::env::var(k).ok();
    let Some(old) = core::linux_root(identity::STABLE, &get) else {
        return Ok(());
    };
    let Some(new) = paths
        .target()
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
    else {
        return Ok(());
    };
    // Still in the production place (the move waits for the health mark, a game, the next start): not done, so it is
    // never marked here and runs again in the new place.
    if new == old {
        return Err(std::io::Error::other(
            "the test build still runs in the production launcher's place; finished after its move",
        ));
    }
    if !core::is_forward(&old, &new) {
        return Ok(());
    }
    let layout = Layout::new(&new);
    fix_menu(&old, &new)?;
    let env = crate::backend::steam::SteamEnv::real(&layout);
    // Steam's entry runs the old program, or (SteamOS's "Add to Steam") the old menu file.
    let programs = legacy_steam_programs(&layout).unwrap_or_default();
    let legacy: Vec<&Path> = programs.iter().map(PathBuf::as_path).collect();
    let exe = new.join("bin").join(crate::EXE_NAME);
    let line = match crate::backend::steam::migrate_legacy_entry(&env, &legacy, &exe) {
        Ok(line) => line,
        Err(why) => {
            // Steam open (always, in a gaming session): the rename runs at the next session start, before Steam.
            #[cfg(target_os = "linux")]
            crate::diag::launcher_log_line(&layout, &crate::steamfix::arm(&exe));
            return Err(std::io::Error::other(why));
        }
    };
    crate::diag::launcher_log_line(&layout, &line);
    // Renamed here (Steam was closed): the unit armed at an earlier start has nothing left to do.
    #[cfg(target_os = "linux")]
    if let Some(gone) = crate::steamfix::disarm() {
        crate::diag::launcher_log_line(&layout, &gone);
    }
    // Nothing in Steam names the old menu entry or program any more: the old entry, its icon and the link go.
    remove_old_menu(&old, &new)?;
    if core::retire_forward(&old, &new)? {
        crate::diag::launcher_log_line(
            &layout,
            &format!(
                "testsplit: {} is gone; the production place is empty",
                old.display()
            ),
        );
    }
    Ok(())
}

/// What Steam's entry of the test build from before its move runs (the old place's program, or the old menu file
/// SteamOS's "Add to Steam" made an entry of), while the old place is still this install's forwarding link; `None`
/// otherwise (production, Windows, a Flatpak, a fresh install, or the move finished).
/// Windows: the running program while it is a test build still in production's place (production's "Installed apps"
/// entry names it there, not the test build's own), so it is taken for the installed program and no copy of it goes
/// into the data folder.
#[cfg(windows)]
pub fn old_place_program() -> Option<PathBuf> {
    let get = |k: &str| std::env::var(k).ok();
    let exe = std::env::current_exe().ok()?;
    core::windows_legacy_data(crate::IDENTITY, &get, &exe)?;
    Some(exe)
}

pub fn legacy_steam_programs(layout: &Layout) -> Option<Vec<PathBuf>> {
    #[cfg(windows)]
    {
        let _ = layout;
        return windows::legacy_steam_programs();
    }
    #[allow(unreachable_code)]
    if !crate::IDENTITY.is_test() || cfg!(not(target_os = "linux")) || in_flatpak() {
        return None;
    }
    let get = |k: &str| std::env::var(k).ok();
    let old = core::linux_root(identity::STABLE, &get)?;
    core::is_forward(&old, layout.root()).then(|| {
        let mut v = vec![old.join("bin").join(crate::EXE_NAME)];
        v.extend(old_menu_entry());
        v
    })
}

/// `$XDG_DATA_HOME`, else `$HOME/.local/share`.
fn data_home() -> Option<PathBuf> {
    let get = |k: &str| std::env::var(k).ok().filter(|v| Path::new(v).is_absolute());
    get("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| get("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

/// The test build's violet mark (the menu's icon).
const TEST_MARK_SVG: &[u8] = include_bytes!("../assets/brand-test/logo-mark.svg");

/// The menu entry install.sh writes, for this build's identity (scripts/install.sh writes the same lines).
pub fn desktop_entry(program: &Path, steam_dir: &Path, icon: &Path) -> String {
    let mut s = format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment=Minecraft for the whole family, pad first\nExec={}\nIcon={}\nCategories=Game;\nTerminal=false\nStartupWMClass={}\n",
        crate::IDENTITY.name,
        program.display(),
        icon.display(),
        crate::APP_ID
    );
    for (key, file) in [
        ("Capsule", "portrait"),
        ("Hero", "hero"),
        ("Logo", "logo"),
        ("StoreCapsule", "wide"),
    ] {
        let f = steam_dir.join(format!("{file}.png"));
        if f.is_file() {
            s.push_str(&format!("X-Steam-Library-{key}={}\n", f.display()));
        }
    }
    s
}

/// The menu: the test build's own entry (its name, icon, window class, the new place's program and pictures). The old
/// entry stays until Steam no longer names it ([`remove_old_menu`]): it keeps working through the link. Idempotent.
fn fix_menu(_old: &Path, new: &Path) -> std::io::Result<()> {
    let Some(share) = data_home() else {
        return Ok(());
    };
    let apps = share.join("applications");
    let icons = share.join("icons");
    std::fs::create_dir_all(&apps)?;
    std::fs::create_dir_all(&icons)?;
    // The pictures beside the program (install.sh's bin/steam), the test build's own.
    let steam = new.join("bin").join("steam");
    std::fs::create_dir_all(&steam)?;
    let art = crate::steam_art::ARTWORK;
    for (name, bytes) in [
        ("portrait", art.portrait),
        ("wide", art.wide),
        ("hero", art.hero),
        ("logo", art.logo),
        ("icon", art.icon),
    ] {
        write_if_different(&steam.join(format!("{name}.png")), bytes)?;
    }
    let svg = icons.join(format!("{}.svg", crate::APP_ID));
    write_if_different(&svg, TEST_MARK_SVG)?;
    let entry = desktop_entry(
        &new.join("bin").join(crate::EXE_NAME),
        &steam,
        &steam.join("icon.png"),
    );
    write_if_different(
        &apps.join(format!("{}.desktop", crate::APP_ID)),
        entry.as_bytes(),
    )?;
    Ok(())
}

/// The production place's menu entry file (`playergency-launcher.desktop`).
fn old_menu_entry() -> Option<PathBuf> {
    data_home().map(|d| {
        d.join("applications")
            .join(format!("{}.desktop", identity::STABLE.app_id))
    })
}

/// The old place's menu entry and icon go – only while the old place is our link and the entry runs the old place's
/// program (a production install made meanwhile owns those names then), and only once Steam no longer names them.
fn remove_old_menu(old: &Path, new: &Path) -> std::io::Result<()> {
    let (Some(entry), Some(share)) = (old_menu_entry(), data_home()) else {
        return Ok(());
    };
    if !core::is_forward(old, new) {
        return Ok(());
    }
    let exec = format!("Exec={}", old.join("bin").join(crate::EXE_NAME).display());
    if std::fs::read_to_string(&entry).is_ok_and(|t| t.lines().any(|l| l == exec)) {
        std::fs::remove_file(&entry)?;
        let _ = std::fs::remove_file(
            share
                .join("icons")
                .join(format!("{}.svg", identity::STABLE.app_id)),
        );
    }
    Ok(())
}

fn write_if_different(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|b| b == bytes) {
        return Ok(());
    }
    pgl_core::write_atomic(path, bytes, 0o644).map_err(|e| std::io::Error::other(e.to_string()))
}

/// Windows: the copy, the switch and the clean-up (`crate::testsplit_win`).
#[cfg(windows)]
mod windows {
    use super::*;
    use crate::testsplit_win::{self as win, Start};

    fn sys(layout: &Layout) -> win::real::Sys {
        win::real::Sys {
            steam_env: crate::backend::steam::SteamEnv::real(layout),
        }
    }

    /// The running program's folder when it is the old place's own install of the test build.
    fn old_prog(layout: &Layout) -> Option<PathBuf> {
        if !crate::IDENTITY.is_test() {
            return None;
        }
        let get = |k: &str| std::env::var(k).ok();
        // Not canonicalized: Windows would make it a `\\?\` path, which the entry and the shortcuts must not name.
        let exe = std::env::current_exe().ok()?;
        let data = core::windows_legacy_data(crate::IDENTITY, &get, &exe)?;
        (layout.root() == data).then(|| exe.parent().map(Path::to_path_buf))?
    }

    pub fn move_at_start(layout: &Layout) -> Option<PathBuf> {
        let old = old_prog(layout)?;
        let paths = Paths::new(&old, crate::setup::plan::EXE);
        if paths.state_file().exists() {
            let state = State::load(&paths);
            if !state.healthy && state.installed.as_deref() == Some(crate::release_version()) {
                crate::diag::launcher_log_line(
                    layout,
                    "testsplit: the move to the test build's own place waits for this version's health mark",
                );
                return None;
            }
        }
        let places = win::real::places_for_old(&old)?;
        let Ok(lock) = layout.lock() else {
            crate::diag::launcher_log_line(
                layout,
                "testsplit: the old place's lock is held; moved at a later start",
            );
            return None;
        };
        let start = win::copy_out(
            &places,
            &sys(layout),
            crate::release_version(),
            &win::real::today(),
        );
        drop(lock);
        match start {
            Start::Run(exe) => {
                crate::diag::launcher_log_line(
                    &Layout::new(&places.new_data),
                    &format!(
                        "testsplit: copied {} and {} to {} and {}; starting from there",
                        places.old_prog.display(),
                        places.old_data.display(),
                        places.new_prog.display(),
                        places.new_data.display()
                    ),
                );
                // The new program must not work in the old folder (it could never be removed then).
                let _ = std::env::set_current_dir(&places.new_prog);
                Some(exe)
            }
            Start::Deferred(why) => {
                crate::diag::launcher_log_line(layout, &format!("testsplit: not moved yet: {why}"));
                None
            }
        }
    }

    pub fn finish_step(paths: &Paths) -> std::io::Result<()> {
        if !crate::IDENTITY.is_test() {
            return Ok(());
        }
        let Some(prog) = paths.target().parent().map(Path::to_path_buf) else {
            return Ok(());
        };
        let in_old = prog
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(identity::STABLE.windows_dir));
        if in_old {
            return Err(std::io::Error::other(
                "the test build still runs in the production launcher's place; finished after its move",
            ));
        }
        let Some(places) = win::real::places_for_new(&prog) else {
            return Ok(());
        };
        let layout = Layout::new(&places.new_data);
        let line = win::clean_up(
            &places,
            &sys(&layout),
            crate::release_version(),
            &win::real::today(),
        )
        .map_err(std::io::Error::other)?;
        crate::diag::launcher_log_line(&layout, &line);
        Ok(())
    }

    /// Steam's entry of the old program, while the old program folder is still there with our marker.
    pub fn legacy_steam_programs() -> Option<Vec<PathBuf>> {
        if !crate::IDENTITY.is_test() {
            return None;
        }
        let prog = crate::update::installed_program()?.parent()?.to_path_buf();
        let in_old = prog
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(identity::STABLE.windows_dir));
        if in_old {
            return None;
        }
        let places = win::real::places_for_new(&prog)?;
        places
            .old_prog
            .join(win::MOVED)
            .is_file()
            .then(|| vec![places.old_prog.join(crate::setup::plan::EXE)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_entry_names_this_builds_identity() {
        let d = tempfile::tempdir().unwrap();
        let steam = d.path().join("steam");
        std::fs::create_dir_all(&steam).unwrap();
        std::fs::write(steam.join("portrait.png"), b"p").unwrap();
        let e = desktop_entry(
            Path::new("/p/bin/playergency-launcher"),
            &steam,
            Path::new("/i.png"),
        );
        assert!(e.contains(&format!("\nName={}\n", crate::IDENTITY.name)));
        assert!(e.contains(&format!("\nStartupWMClass={}\n", crate::APP_ID)));
        assert!(e.contains("\nExec=/p/bin/playergency-launcher\n"));
        assert!(e.contains("X-Steam-Library-Capsule="));
        assert!(
            !e.contains("X-Steam-Library-Hero="),
            "only pictures that are there"
        );
    }

    #[test]
    fn the_step_is_never_marked_in_the_production_place() {
        if !crate::IDENTITY.is_test() || cfg!(not(target_os = "linux")) || in_flatpak() {
            return;
        }
        let get = |k: &str| std::env::var(k).ok();
        let Some(old) = core::linux_root(identity::STABLE, &get) else {
            return;
        };
        let paths = Paths::new(old.join("bin"), crate::EXE_NAME);
        let mut finished = pgl_update::complete::Finished::default();
        let failed = pgl_update::complete::run_steps(&paths, &mut finished, &[STEP]);
        assert_eq!(failed.len(), 1);
        assert!(!finished.steps.contains(STEP.id));
    }

    #[test]
    fn the_production_build_never_moves_anything() {
        if crate::IDENTITY.is_test() {
            return;
        }
        let paths = Paths::new("/nowhere/bin", crate::EXE_NAME);
        assert!(finish_step(&paths).is_ok());
        assert_eq!(move_old_install().1, 0);
    }
}
