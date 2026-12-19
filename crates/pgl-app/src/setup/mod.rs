//! The Windows installer and uninstaller: our own, in the
//! launcher's look, not a stock wizard. The launcher's one program is also its installer: a download named
//! `Playergency-Launcher-Setup-<version>.exe` (the portable zip's and the updater's `playergency-launcher.exe`, plus
//! the packs' clips appended after the program: `payload`) installs itself per user into `%LOCALAPPDATA%\Programs\Playergency Launcher`, with
//! Start menu and desktop shortcuts carrying our AppUserModelID and an "Installed apps" entry; `--uninstall` and
//! `--setup` (Modify) are the installed program's own. So uninstall and modify always match the installed version,
//! even after self-updates, and there is one program to sign.
//!
//! The setup carries the packs' clips as a payload after the program (`payload`; the installed program and the
//! updater's exe are the program alone).
//!
//! `plan`, `engine`, `payload` and `lnk` are plain logic, tested on every system; `sys`, `run` and `ui` are Windows only.
#![cfg_attr(not(windows), allow(dead_code))]

pub mod engine;
pub mod lnk;
pub mod payload;
pub mod plan;
#[cfg(windows)]
pub mod run;
#[cfg(windows)]
pub mod sys;
#[cfg(windows)]
pub mod ui;
