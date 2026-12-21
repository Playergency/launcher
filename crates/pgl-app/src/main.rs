//! `playergency-launcher`: parses the arguments and hands over to the library.

// Windows release builds are GUI programs: no console window opens beside the launcher (its output goes to its log;
// a parent that hands it pipes, as the updater's `--version` preflight does, still reads them).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;

use gpui::QuitMode;
use pgl_app::{Mode, app, parse_args, probe, version_line};
use pgl_core::Layout;

fn main() -> ExitCode {
    // The split-screen session's agent and per-player exec step (pgl_app::split_agent): no display, no lock.
    #[cfg(target_os = "linux")]
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(target_os = "linux")]
    if let Some(code) = pgl_app::split_agent::split_entry(&args) {
        return code;
    }
    // Windows: the program is also its own installer and uninstaller (`pgl_app::setup`): `--setup`,
    // `--uninstall`, or a double-clicked download named Playergency-Launcher-Setup-*.exe. Any other start is the
    // launcher (the updater's `--version` preflight included).
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let exe = std::env::current_exe().unwrap_or_default();
        let record_beside = exe
            .parent()
            .is_some_and(|d| d.join(pgl_app::setup::plan::RECORD).is_file());
        match pgl_app::setup::plan::invocation(&args, &exe, record_beside) {
            Ok(Some(inv)) => return pgl_app::setup::run::main(inv),
            Ok(None) => {}
            Err(e) => {
                pgl_app::setup::run::log(&e);
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    }
    // Arguments are parsed before any display connection, so `--version` or a typo never
    // opens a window, and neither `--version` nor the hand-over probe (our own child, started
    // while the launcher holds the data folder) goes near the data folder's lock.
    let mode = match parse_args(std::env::args().skip(1)) {
        Ok(mode) => mode,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    match mode {
        Mode::Version => println!("{}", version_line()),
        Mode::Licenses => print!("{}", pgl_app::LICENSES),
        Mode::Identity => print!("{}", pgl_app::identity_lines()),
        Mode::FinishSteamRename => {
            let (line, code) = pgl_app::testsplit::finish_steam_rename();
            println!("{line}");
            if code != 0 {
                return ExitCode::from(code);
            }
        }
        Mode::MoveOldTestInstall => {
            let (line, code) = pgl_app::testsplit::move_old_install();
            println!("{line}");
            if code != 0 {
                return ExitCode::from(code);
            }
        }
        Mode::SteamArtwork => {
            let layout = match Layout::from_env() {
                Ok(layout) => layout,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            };
            let (lines, any) = pgl_app::backend::steam_artwork(&layout);
            for line in lines {
                println!("{line}");
            }
            if !any {
                return ExitCode::FAILURE;
            }
        }
        Mode::AddToSteam => {
            let layout = match Layout::from_env() {
                Ok(layout) => layout,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            };
            let (lines, code) = pgl_app::backend::steam_add(&layout);
            for line in lines {
                println!("{line}");
            }
            if code != 0 {
                return ExitCode::from(code);
            }
        }
        Mode::HandoverProbe => gpui_platform::application()
            .with_quit_mode(QuitMode::LastWindowClosed)
            .run(probe::run),
        Mode::App(launch) => {
            let layout = match Layout::from_env() {
                Ok(layout) => layout,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            };
            // Our own install after an update: a new version that never reached its shell twice is replaced by
            // the previous one, which starts in this process's place (pgl_app::update::on_start).
            if !launch.demo
                && let Some(exe) = pgl_app::update::on_start(&layout)
            {
                let e = pgl_update::install::relaunch(&exe);
                eprintln!("update: could not start the previous version: {e}");
            }
            // The test build still in the production launcher's place, healthy there: it moves to its own place and
            // starts again from there (pgl_app::testsplit).
            if !launch.demo
                && let Some(exe) = pgl_app::testsplit::move_at_start(&layout)
            {
                let e = pgl_update::install::relaunch(&exe);
                eprintln!("testsplit: could not start from the new place: {e}");
                return ExitCode::FAILURE;
            }
            // Started by Steam on a Wayland desktop: the window through X11, so Steam's virtual pads reach it
            // (pgl_app::app::window_through_x11).
            #[cfg(target_os = "linux")]
            let application = if pgl_app::app::window_through_x11(|k| std::env::var(k).ok()) {
                pgl_app::diag::launcher_log_line(
                    &layout,
                    "window: through X11 (Steam on a Wayland desktop)",
                );
                gpui_platform::linux(gpui::WindowingModes::X11 | gpui::WindowingModes::HEADLESS)
            } else {
                gpui_platform::application()
            };
            #[cfg(not(target_os = "linux"))]
            let application = gpui_platform::application();
            // The app quits only by its own decision: a closed window first shuts the
            // backend down (and is refused while a game runs).
            application.with_quit_mode(QuitMode::Explicit).run({
                let layout = layout.clone();
                move |cx| app::run(cx, launch, layout)
            });
            // Quit normally, no restart asked: the test build moves now, so its next start is in its own place.
            let restart = pgl_app::update::take_restart();
            if restart.is_none() && !launch.demo {
                pgl_app::testsplit::move_at_quit(&layout);
            }
            // „Uruchom ponownie” after an update: the new binary in this process's place (the same process
            // id, so Steam and gamescope keep it as the same game).
            if let Some(exe) = restart {
                // The Flatpak's new deploy is not under this sandbox's /app: the portal starts it, and this process
                // waits for it (pgl_app::flatpak_portal).
                #[cfg(target_os = "linux")]
                if pgl_core::host::in_flatpak() {
                    return match pgl_app::flatpak_portal::restart_latest() {
                        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
                        Err(e) => {
                            eprintln!("update: restart through the portal failed: {e}");
                            ExitCode::FAILURE
                        }
                    };
                }
                let e = pgl_update::install::relaunch(&exe);
                eprintln!("update: restart failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}
