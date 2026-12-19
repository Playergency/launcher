//! The Playergency Launcher desktop app (GPUI).
//!
//! `app` starts everything; `state` is what is shown and what an input does to it (pure);
//! `shell` is the one GPUI view that draws it and feeds it the pad, the keyboard, the mouse
//! and the backend's events. Under them: the design tokens (`theme`), the texts (`i18n`), the
//! screen frame, brand marks and widgets (`ui`), pad input (`input`), directional focus
//! (`focus`), the bridge to pgl-core's async work (`backend`), the launcher's own settings
//! (`settings`), what a signal from outside does (`signals`), the diagnostics measurements
//! (`diag`), the hand-over probe (`probe`) and the Steam library pictures (`steam_art`). The
//! modules live in this library so that `main.rs` stays thin and every `pub` item is reachable
//! from tests.

pub mod app;
pub mod backend;
pub mod diag;
pub mod discord;
#[cfg(target_os = "linux")]
pub mod flatpak_portal;
pub mod focus;
pub mod i18n;
pub mod input;
pub mod library;
pub mod osk;
pub mod padpic;
pub mod probe;
pub mod rig_probe;
pub mod settings;
// The Windows installer: its logic is tested on every system, its window and system calls are Windows only.
#[cfg(any(windows, test))]
pub mod setup;
pub mod shell;
pub mod signals;
#[cfg(target_os = "linux")]
pub mod split_agent;
#[cfg(target_os = "linux")]
pub mod split_pick;
#[cfg(target_os = "linux")]
pub mod split_seats;
pub mod split_setup;
pub mod state;
pub mod steam_art;
pub mod stop_guard;
#[cfg(target_os = "linux")]
pub mod sway_bundle;
pub mod theme;
pub mod tuning;
pub mod ui;
pub mod update;
pub mod video;

/// Binary name, also the Wayland app id and the X11 class.
pub const APP_ID: &str = "playergency-launcher";
/// Window title.
pub const APP_TITLE: &str = "Playergency Launcher";

/// How the app itself is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Launch {
    /// `--demo`: canned answers in a throw-away data folder; no account, network or install.
    pub demo: bool,
    /// `--diagnostics`: open on the diagnostics screen (the device checks start there).
    pub diagnostics: bool,
    /// `--demo <scenario>`: the demo plays this script instead (the test rig); implies `demo`.
    pub scenario: Option<backend::demo::Scenario>,
}

/// What the command line asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The launcher.
    App(Launch),
    /// The full-screen window the hand-over test starts as a child process.
    HandoverProbe,
    /// Print the version line and exit.
    Version,
    /// Print the licence notice and every third-party part's licence ([`LICENSES`]) and exit.
    Licenses,
    /// Write the library pictures of the launcher's existing Steam entry now (`backend::steam_artwork`), print a
    /// line per account and exit (install.sh `--add-to-steam`).
    SteamArtwork,
}

/// What `--licenses` prints: the launcher's own licence line, then THIRD-PARTY-NOTICES.md (written by
/// scripts/third-party-notices), so every build carries them.
pub const LICENSES: &str = concat!(
    "Playergency Launcher is free software: GPL-3.0-or-later with the additional terms of its LICENSE file.\n",
    "Source: https://playergency.com/launcher. Author: Bogusław Witek · bwitek.dev.\n\n",
    include_str!("../../../THIRD-PARTY-NOTICES.md")
);

/// Whether a mode works in the data folder and so has to hold its lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedsLock {
    Yes,
    No,
}

/// `--version` and the hand-over probe (our own child, started while the launcher holds the
/// lock) never touch the data folder, and a demo works in a throw-away folder of its own.
/// Everything else locks: the backend takes the lock on its thread and holds it until it has
/// shut down, and a launcher that cannot get it shows only the "already running" screen.
pub fn needs_lock(mode: Mode) -> NeedsLock {
    match mode {
        Mode::Version
        | Mode::Licenses
        | Mode::SteamArtwork
        | Mode::HandoverProbe
        | Mode::App(Launch { demo: true, .. }) => NeedsLock::No,
        Mode::App(Launch { demo: false, .. }) => NeedsLock::Yes,
    }
}

/// Parses the arguments after the program name. An unknown argument is an error, so a typo
/// never opens a window the user did not ask for. `--demo` and `--diagnostics` may be given
/// together; `--demo` may be followed by a scenario's name (`--demo login-code`, see
/// [`backend::demo::Scenario`]); `--handover-probe`, `--licenses` and `--version` stand alone.
pub fn parse_args<I, S>(args: I) -> Result<Mode, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<S> = args.into_iter().collect();
    match args.as_slice() {
        [one] if one.as_ref() == "--handover-probe" => return Ok(Mode::HandoverProbe),
        [one] if one.as_ref() == "--version" => return Ok(Mode::Version),
        [one] if one.as_ref() == "--licenses" => return Ok(Mode::Licenses),
        [one] if one.as_ref() == "--steam-artwork" => return Ok(Mode::SteamArtwork),
        _ => {}
    }
    let mut launch = Launch::default();
    let mut args = args.iter().peekable();
    while let Some(arg) = args.next() {
        if arg.as_ref() == "--demo"
            && let Some(name) = args.next_if(|next| !next.as_ref().starts_with("--"))
        {
            launch.scenario = Some(name.as_ref().parse()?);
        }
        let flag = match arg.as_ref() {
            "--demo" => &mut launch.demo,
            "--diagnostics" => &mut launch.diagnostics,
            "--handover-probe" | "--version" | "--licenses" | "--steam-artwork" => {
                return Err(format!("{} takes no other argument", arg.as_ref()));
            }
            other => {
                return Err(format!(
                    "unknown argument: {other} (use --demo, --diagnostics, --handover-probe, --licenses, --steam-artwork or --version)"
                ));
            }
        };
        if std::mem::replace(flag, true) {
            return Err(format!("{} was given twice", arg.as_ref()));
        }
    }
    Ok(Mode::App(launch))
}

/// The release version: `PGL_VERSION` at build time (scripts/release.sh stamps e.g. `0.1.1-test.3`, so the
/// updater can order builds), else the crate's version.
pub fn release_version() -> &'static str {
    pgl_core::release_version()
}

/// `playergency-launcher <release version> (<git sha>)`; the sha is `PGL_GIT_SHA` at build time,
/// else the commit `build.rs` reads from git, else it is left out.
pub fn version_line() -> String {
    format_version(option_env!("PGL_GIT_SHA"), option_env!("PGL_BUILD_SHA"))
}

/// The version line from an explicit sha (`PGL_GIT_SHA`, set by CI) or the one `build.rs` read
/// from git; with neither, just the crate version.
pub fn format_version(explicit: Option<&str>, from_git: Option<&str>) -> String {
    let version = release_version();
    match [explicit, from_git]
        .into_iter()
        .flatten()
        .find(|s| !s.is_empty())
    {
        Some(sha) => format!("playergency-launcher {version} ({sha})"),
        None => format!("playergency-launcher {version}"),
    }
}

/// Display server GPUI will use: X11 when `DISPLAY` is set and `WAYLAND_DISPLAY` is empty
/// (what gamescope gives), else Wayland.
pub fn backend_name(env: impl Fn(&str) -> Option<String>) -> &'static str {
    let set = |k: &str| env(k).is_some_and(|v| !v.is_empty());
    if set("DISPLAY") && !set("WAYLAND_DISPLAY") {
        "X11"
    } else {
        "Wayland"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_pick_the_mode() {
        let none: [&str; 0] = [];
        let app = |demo, diagnostics| {
            Ok(Mode::App(Launch {
                demo,
                diagnostics,
                scenario: None,
            }))
        };
        assert_eq!(parse_args(none), app(false, false));
        assert_eq!(parse_args(["--diagnostics"]), app(false, true));
        assert_eq!(parse_args(["--demo"]), app(true, false));
        assert_eq!(parse_args(["--demo", "--diagnostics"]), app(true, true));
        assert_eq!(parse_args(["--diagnostics", "--demo"]), app(true, true));
        assert_eq!(parse_args(["--handover-probe"]), Ok(Mode::HandoverProbe));
        assert_eq!(parse_args(["--version"]), Ok(Mode::Version));
        assert_eq!(parse_args(["--licenses"]), Ok(Mode::Licenses));
        assert_eq!(parse_args(["--steam-artwork"]), Ok(Mode::SteamArtwork));
        assert!(parse_args(["--steam-artwork", "--demo"]).is_err());
        assert!(parse_args(["--licenses", "--demo"]).is_err());
        assert!(parse_args(["--versoin"]).is_err());
        assert!(parse_args(["--version", "--diagnostics"]).is_err());
        assert!(parse_args(["--demo", "--handover-probe"]).is_err());
        assert!(parse_args(["--demo", "--demo"]).is_err());
    }

    #[test]
    fn demo_takes_a_scenario() {
        use backend::demo::Scenario;
        let scripted = |diagnostics, scenario| {
            Ok(Mode::App(Launch {
                demo: true,
                diagnostics,
                scenario: Some(scenario),
            }))
        };
        assert_eq!(
            parse_args(["--demo", "login-code"]),
            scripted(false, Scenario::LoginCode)
        );
        assert_eq!(
            parse_args(["--demo", "ready", "--diagnostics"]),
            scripted(true, Scenario::Ready)
        );
        assert_eq!(
            parse_args(["--diagnostics", "--demo", "installing-assets-44"]),
            scripted(
                true,
                Scenario::Installing {
                    phase: pgl_core::Phase::Assets,
                    pct: 44
                }
            )
        );
        assert!(parse_args(["--demo", "no-such-scenario"]).is_err());
        assert!(parse_args(["ready"]).is_err());
        assert!(parse_args(["--demo", "ready", "busy"]).is_err());
    }

    #[test]
    fn probe_and_version_skip_the_lock() {
        assert_eq!(needs_lock(Mode::HandoverProbe), NeedsLock::No);
        assert_eq!(needs_lock(Mode::Version), NeedsLock::No);
        assert_eq!(needs_lock(Mode::Licenses), NeedsLock::No);
        assert_eq!(needs_lock(Mode::SteamArtwork), NeedsLock::No);
        let app = |demo, diagnostics| {
            Mode::App(Launch {
                demo,
                diagnostics,
                scenario: None,
            })
        };
        assert_eq!(needs_lock(app(false, false)), NeedsLock::Yes);
        assert_eq!(needs_lock(app(false, true)), NeedsLock::Yes);
        // A demo never works in the real data folder.
        assert_eq!(needs_lock(app(true, false)), NeedsLock::No);
        assert_eq!(needs_lock(app(true, true)), NeedsLock::No);
    }

    #[test]
    fn version_line_names_crate_version_and_sha() {
        let v = release_version();
        assert_eq!(
            format_version(Some("abc1234"), Some("def5678")),
            format!("playergency-launcher {v} (abc1234)")
        );
        assert_eq!(
            format_version(None, Some("def5678")),
            format!("playergency-launcher {v} (def5678)")
        );
        assert_eq!(
            format_version(Some(""), None),
            format!("playergency-launcher {v}")
        );
        assert_eq!(
            format_version(None, None),
            format!("playergency-launcher {v}")
        );
        assert_eq!(
            version_line(),
            format_version(option_env!("PGL_GIT_SHA"), option_env!("PGL_BUILD_SHA"))
        );
    }

    #[test]
    fn backend_follows_display_variables() {
        let env = |d: Option<&str>, w: Option<&str>| {
            let (d, w) = (d.map(String::from), w.map(String::from));
            move |k: &str| match k {
                "DISPLAY" => d.clone(),
                "WAYLAND_DISPLAY" => w.clone(),
                _ => None,
            }
        };
        assert_eq!(backend_name(env(Some(":0"), None)), "X11");
        assert_eq!(backend_name(env(Some(":0"), Some(""))), "X11");
        assert_eq!(backend_name(env(Some(":0"), Some("wayland-1"))), "Wayland");
        assert_eq!(backend_name(env(None, Some("wayland-1"))), "Wayland");
        assert_eq!(backend_name(env(Some(""), None)), "Wayland");
    }
}
