//! The installer's and the uninstaller's start: what is installed, where things go, then the window or, with
//! `--silent`, the work straight away. A GUI-subsystem program has no console: the result is the exit code and a line
//! in `%TEMP%\playergency-setup.log` (removed again by an uninstall that leaves nothing else behind).
//!
//! Exit codes: 0 done, 1 failed, 2 bad arguments, 3 the launcher is running, 4 a newer version is installed, 5 not an
//! install folder.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pgl_core::{Error, Layout};
use pgl_update::{Channel, Version};

use super::engine::{self, InstallJob, Places, Removed, Step};
use super::plan::{self, Action, Invocation, SetupArgs, UninstallArgs};
use super::sys;
use super::ui::{self, Kind, Screen};
use crate::i18n::Lang;

fn log_path() -> PathBuf {
    std::env::temp_dir().join("playergency-setup.log")
}

/// The installer's log, beside the other temporary files.
pub fn log(line: &str) {
    let path = log_path();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "{secs} [{}] {line}", std::process::id());
    }
}

/// What the installer knows when it starts.
#[derive(Debug, Clone)]
pub struct SetupCtx {
    pub lang: Lang,
    pub action: Action,
    pub default_dir: PathBuf,
    pub places: Places,
    /// This program's size (the "where" screen's estimate).
    pub size: u64,
    pub source: PathBuf,
    pub channel: Channel,
    /// The install the entry names, when this install goes elsewhere.
    pub old_dir: Option<PathBuf>,
    pub desktop: Option<bool>,
}

impl SetupCtx {
    pub fn job(&self, desktop: Option<bool>) -> InstallJob {
        // Over an install the desktop shortcut is kept as it is; a fresh install takes the player's choice.
        let desktop = match self.action {
            Action::Install => desktop,
            _ => self.desktop,
        };
        let old_dir = self
            .old_dir
            .clone()
            .filter(|old| !same(old, &self.places.dir));
        InstallJob {
            places: self.places.clone(),
            desktop,
            channel: self.channel,
            version: crate::release_version().to_string(),
            source: self.source.clone(),
            old_dir,
            date: today(),
            media: super::payload::shipped(),
        }
    }
}

/// What the uninstaller knows when it starts.
#[derive(Debug, Clone)]
pub struct UninstCtx {
    pub lang: Lang,
    pub places: Places,
    pub entry_is_ours: bool,
    pub profile: Option<PathBuf>,
}

/// The work a window or a silent run hands to `do_job`.
pub enum Job {
    Install(InstallJob),
    /// The context and whether the data folder goes too.
    Uninstall(UninstCtx, bool),
}

pub enum Outcome {
    Installed,
    Removed(Removed),
}

pub fn do_job(job: Job, progress: &mut dyn FnMut(Step, f32)) -> Result<Outcome, String> {
    match job {
        Job::Install(j) => {
            log(&format!(
                "install {} into {} (desktop {:?}, channel {})",
                j.version,
                j.places.dir.display(),
                j.desktop,
                j.channel.code()
            ));
            engine::install(&j, &sys::Windows, progress)?;
            log("install done");
            Ok(Outcome::Installed)
        }
        Job::Uninstall(c, remove_data) => {
            log(&format!(
                "uninstall {} (remove data {remove_data})",
                c.places.dir.display()
            ));
            let r = engine::uninstall(
                &c.places,
                c.entry_is_ours,
                remove_data,
                c.profile.as_deref(),
                &sys::Windows,
                progress,
            )?;
            log(&format!("uninstall done: {r:?}"));
            // The player asked for everything to go: the log goes too (a first-time player found it left in %TEMP%).
            if removes_log(&r) {
                let _ = std::fs::remove_file(log_path());
            }
            Ok(Outcome::Removed(r))
        }
    }
}

/// Whether an uninstall left nothing of ours, so its log goes too: the program's folder and the data are gone. A kept
/// data folder (the default) or a folder that could not go keeps the log for whoever looks into why.
fn removes_log(r: &Removed) -> bool {
    r.folder && r.data
}

fn same(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs() / 86_400) as i64)
        .unwrap_or(0);
    plan::yyyymmdd(days)
}

/// The data folder (`PGL_HOME` or `%LOCALAPPDATA%\Playergency Launcher`).
fn data_dir() -> PathBuf {
    Layout::from_env()
        .map(|l| l.root().to_path_buf())
        .unwrap_or_else(|_| PathBuf::from(plan::PRODUCT))
}

/// Whether a launcher holds its data folder (it does from its start to its exit, games included).
pub fn launcher_running() -> bool {
    matches!(
        Layout::from_env().map(|l| l.lock()),
        Ok(Err(Error::Locked(_)))
    )
}

/// Starts the installed launcher.
pub fn launch(exe: &Path) -> Result<(), String> {
    log(&format!("launch {}", exe.display()));
    sys::start_launcher(exe)
}

fn places(dir: PathBuf) -> Places {
    let local = sys::local_app_data().unwrap_or_default();
    Places {
        dir,
        start_menu: sys::start_menu()
            .unwrap_or_else(|| local.join(r"..\Roaming\Microsoft\Windows\Start Menu\Programs")),
        desktop: sys::desktop().unwrap_or_default(),
        data: data_dir(),
    }
}

fn lang(asked: Option<Lang>) -> Lang {
    asked
        .or_else(|| {
            std::env::var(crate::settings::LANG_ENV)
                .ok()
                .and_then(|v| crate::settings::lang_from_code(&v))
        })
        .unwrap_or_else(|| plan::lang_of(&sys::ui_languages()))
}

/// The entry point for a start that `plan::invocation` says is the installer or the uninstaller.
pub fn main(inv: Invocation) -> ExitCode {
    match inv {
        Invocation::Setup(a) => setup(a),
        Invocation::Uninstall(a) => uninstall(a),
    }
}

fn setup_ctx(a: &SetupArgs) -> SetupCtx {
    let source = std::env::current_exe().unwrap_or_default();
    let installed = sys::installed();
    let ours: Option<Version> = crate::release_version().parse().ok();
    let theirs: Option<Version> = installed
        .as_ref()
        .and_then(|i| i.version.as_deref())
        .and_then(|v| v.parse().ok());
    let action = match &ours {
        Some(ours) => plan::decide(ours, theirs.as_ref()),
        None => Action::Install,
    };
    let local = sys::local_app_data().unwrap_or_default();
    let default_dir = plan::default_dir(&local);
    // An install stays where it is; a fresh one goes to the default (or where --dir says).
    let dir = match (&a.dir, &installed) {
        (Some(d), _) => d.clone(),
        (None, Some(i)) => i.dir.clone(),
        (None, None) => default_dir.clone(),
    };
    let record_channel = installed
        .as_ref()
        .and_then(|i| std::fs::read_to_string(i.dir.join(plan::RECORD)).ok())
        .and_then(|t| plan::record_channel(&t));
    let size = std::fs::metadata(&source).map(|m| m.len()).unwrap_or(0);
    SetupCtx {
        lang: lang(a.lang),
        action,
        default_dir,
        places: places(dir),
        size,
        source,
        channel: a.channel.or(record_channel).unwrap_or_default(),
        old_dir: installed.map(|i| i.dir),
        desktop: a.desktop,
    }
}

fn setup(a: SetupArgs) -> ExitCode {
    let mut ctx = setup_ctx(&a);
    log(&format!(
        "setup {} ({:?}) from {}",
        crate::release_version(),
        ctx.action,
        ctx.source.display()
    ));
    if let Some(name) = a.preview.as_deref() {
        return preview(Kind::Setup(ctx), name);
    }
    // An older test install still in production's place: it moves itself at its next start; until then neither
    // build installs (production would take its data over, the test build would make a second install).
    if let Some(dir) =
        sys::entry_dir(plan::STABLE_UNINSTALL_KEY).filter(|d| plan::is_old_test_install(d))
    {
        let why = format!("{}: {}", plan::OLD_TEST_INSTALL, dir.display());
        log(&format!("refused: {why}"));
        if !a.silent {
            ui::run(Kind::Setup(ctx), Screen::Failed(why), false, None);
            return ExitCode::SUCCESS;
        }
        return ExitCode::from(6);
    }
    if !a.silent {
        ui::run(Kind::Setup(ctx), Screen::Welcome, false, None);
        return ExitCode::SUCCESS;
    }
    if let Action::Newer { installed } = &ctx.action {
        log(&format!("refused: {installed} is installed"));
        return ExitCode::from(4);
    }
    if launcher_running() {
        log("refused: the launcher is running");
        return ExitCode::from(3);
    }
    // A silent fresh install gets the desktop shortcut unless told otherwise.
    if matches!(ctx.action, Action::Install) && ctx.desktop.is_none() {
        ctx.desktop = Some(true);
    }
    let job = ctx.job(ctx.desktop);
    match do_job(Job::Install(job), &mut |_, _| {}) {
        Ok(_) => {
            if a.launch
                && let Err(e) = launch(&ctx.places.dir.join(plan::EXE))
            {
                log(&format!("launch: {e}"));
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            log(&format!("failed: {e}"));
            ExitCode::FAILURE
        }
    }
}

fn uninstall(a: UninstallArgs) -> ExitCode {
    let own = std::env::current_exe().unwrap_or_default();
    let lang_v = lang(a.lang);
    if let Some(name) = a.preview.as_deref() {
        let ctx = UninstCtx {
            lang: lang_v,
            places: places(ui::sample_dir()),
            entry_is_ours: false,
            profile: None,
        };
        return preview(Kind::Uninstall(ctx), name);
    }
    let Some(dir) = a.handoff.clone() else {
        // The installed program: the work goes to a copy in %TEMP%, which can delete this file.
        let Some(dir) = own.parent().map(Path::to_path_buf) else {
            return ExitCode::from(5);
        };
        if !is_install(&dir) {
            log(&format!(
                "refused: {} is not an install folder",
                dir.display()
            ));
            return ExitCode::from(5);
        }
        let mut rest = Vec::new();
        if a.silent {
            rest.push("--silent".to_string());
        }
        if a.remove_data {
            rest.push("--remove-data".to_string());
        }
        if let Some(l) = a.lang {
            rest.extend([
                "--lang".to_string(),
                crate::settings::lang_code(l).to_string(),
            ]);
        }
        return match sys::hand_over(&own, &dir, &rest) {
            Ok(()) => {
                log(&format!("uninstall of {} handed over", dir.display()));
                ExitCode::SUCCESS
            }
            Err(e) => {
                log(&format!("hand over: {e}"));
                ExitCode::FAILURE
            }
        };
    };
    let code = uninstall_here(&a, lang_v, &dir);
    // The copy in %TEMP% goes when it exits.
    let temp = std::env::temp_dir();
    if own.parent().is_some_and(|p| same(p, &temp))
        && own
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("playergency-uninstall-"))
    {
        sys::delete_after_exit(&own);
    }
    code
}

fn is_install(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(plan::RECORD)).is_ok_and(|t| plan::record_is_own(&t))
        && dir.join(plan::EXE).is_file()
}

fn uninstall_here(a: &UninstallArgs, lang_v: Lang, dir: &Path) -> ExitCode {
    if !is_install(dir) {
        log(&format!(
            "refused: {} is not an install folder",
            dir.display()
        ));
        return ExitCode::from(5);
    }
    let ctx = UninstCtx {
        lang: lang_v,
        places: places(dir.to_path_buf()),
        entry_is_ours: sys::entry_names(dir),
        profile: sys::profile(),
    };
    if !a.silent {
        ui::run(Kind::Uninstall(ctx), Screen::UninstConfirm, false, None);
        return ExitCode::SUCCESS;
    }
    if launcher_running() {
        log("refused: the launcher is running");
        return ExitCode::from(3);
    }
    match do_job(Job::Uninstall(ctx, a.remove_data), &mut |_, _| {}) {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            log(&format!("failed: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// One screen with sample state, nothing done (the Windows test machine check's screenshots).
fn preview(kind: Kind, name: &str) -> ExitCode {
    let mut kind = kind;
    if let Kind::Setup(c) = &mut kind {
        c.places.dir = ui::sample_dir();
        c.default_dir = ui::sample_dir();
        c.action = match (
            name,
            "0.0.1-check.1".parse::<Version>(),
            "9.0.0".parse::<Version>(),
        ) {
            ("upgrade", Ok(from), _) => Action::Upgrade { from },
            ("newer", _, Ok(installed)) => Action::Newer { installed },
            _ => Action::Install,
        };
    }
    let (screen, progress) = match name {
        "welcome" | "upgrade" | "newer" => (Screen::Welcome, None),
        "where" => (Screen::Where, None),
        "working" => (Screen::Working, Some((Step::Shortcuts, 0.5))),
        "done" => (Screen::Done, None),
        "running" => (Screen::Running { refused: false }, None),
        "running-refused" => (Screen::Running { refused: true }, None),
        "closing" => (Screen::Closing, None),
        "failed" => (
            Screen::Failed(format!(
                r"copy {}\playergency-launcher.exe: Odmowa dostępu. (os error 5)",
                ui::sample_dir().display()
            )),
            None,
        ),
        "failed-busy" => (
            Screen::Failed(format!(
                r"copy {}\playergency-launcher.exe: Proces nie może uzyskać dostępu do pliku, ponieważ jest on używany przez inny proces. (os error 32)",
                ui::sample_dir().display()
            )),
            None,
        ),
        "uninstall" => (Screen::UninstConfirm, None),
        "uninstalling" => (Screen::UninstWorking, Some((Step::RemoveProgram, 0.6))),
        "uninstalled" => (
            Screen::UninstDone(Removed {
                folder: true,
                data: false,
            }),
            None,
        ),
        other => {
            log(&format!("preview: no screen {other}"));
            return ExitCode::from(2);
        }
    };
    ui::run(kind, screen, true, progress);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The log goes only with everything else: a kept data folder or a folder that stayed keeps it.
    #[test]
    fn only_a_full_uninstall_removes_the_log() {
        let r = |folder, data| Removed { folder, data };
        assert!(removes_log(&r(true, true)));
        assert!(!removes_log(&r(true, false)));
        assert!(!removes_log(&r(false, true)));
        assert!(!removes_log(&r(false, false)));
    }
}
