//! Adding the launcher to Steam: the order of core's steps, and closing and starting Steam
//! around them.
//!
//! Steam rewrites `shortcuts.vdf` when it exits, so the shortcut is written only while Steam
//! is not running. Everything the flow reads from the machine (the home folder, `/proc`, the
//! environment, the `steam` program) comes in through [`SteamEnv`], so a test never touches
//! the real Steam.

use pgl_core::os::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use pgl_core::selfinstall::install_self;
use pgl_core::steam::install::{
    InstallKind, SteamInstall, current_uid, find_installs, find_installs_in, launched_by_steam,
    steam_command, steam_exe, steam_running,
};
use pgl_core::steam::shortcut::{Artwork, Mode, UserProblem, UserReport, apply};
use pgl_core::steam::vdf::Shortcuts;
use pgl_core::{Error, Layout, Result};

use super::{SteamAccount, SteamOutcome};
use pgl_core::steam::loginusers::{AccountHints, Hints, all_accounts, persona_name};

/// How often a closing Steam is looked at, and how long it gets to close.
const CLOSE_POLL: Duration = Duration::from_millis(500);
const CLOSE_BOUND: Duration = Duration::from_secs(60);

/// What the flow reads from the machine.
#[derive(Debug, Clone)]
pub(crate) struct SteamEnv {
    /// The user's home folder, where Steam's installs are looked for.
    pub home: Option<PathBuf>,
    /// Windows: Steam's folders from the registry and Steam's default one (`registry_roots`), looked at
    /// instead of `home`'s; empty elsewhere.
    pub roots: Vec<PathBuf>,
    /// `/proc`.
    pub proc_root: PathBuf,
    /// Steam started this launcher (`SteamGameId`): its files are not ours to change now.
    pub launched_by_steam: bool,
    /// The running launcher, which is copied to its fixed place.
    pub current_exe: PathBuf,
    /// Runs instead of `steam` (tests: a script); the arguments stay the same.
    pub program: Option<PathBuf>,
    /// Inside the Flatpak (stage 4b): the shortcut runs `flatpak run com.playergency.Launcher` and nothing is copied;
    /// host processes are out of sight, so a running Steam is told by its command pipe and asked through the
    /// desktop's `steam://` handler (`xdg-open`, the OpenURI portal).
    pub flatpak: bool,
    pub close_poll: Duration,
    pub close_bound: Duration,
    /// Where this OS user's own Steam account comes from, ahead of `loginusers.vdf`'s `MostRecent`
    /// (`pgl_core::steam::loginusers::choose`): the registry (Windows; nothing elsewhere) or fixed values (tests).
    pub hints: HintSource,
}

/// [`SteamEnv::hints`].
#[derive(Debug, Clone)]
pub(crate) enum HintSource {
    /// Read when asked: `HKCU\Software\Valve\Steam` on Windows, none elsewhere.
    Registry,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "fixed values are the tests' only")
    )]
    Fixed(Hints),
}

impl SteamEnv {
    /// The real machine.
    pub fn real(layout: &Layout) -> SteamEnv {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute());
        #[cfg(windows)]
        let roots = pgl_core::steam::install::registry_roots();
        #[cfg(not(windows))]
        let roots = Vec::new();
        SteamEnv {
            home,
            roots,
            proc_root: PathBuf::from("/proc"),
            launched_by_steam: launched_by_steam(|k| std::env::var(k).ok()),
            current_exe: std::env::current_exe().unwrap_or_else(|_| layout.bin_path()),
            program: None,
            flatpak: pgl_core::host::in_flatpak(),
            close_poll: CLOSE_POLL,
            close_bound: CLOSE_BOUND,
            hints: HintSource::Registry,
        }
    }

    /// This OS user's Steam account hints, read now (`ActiveUser` counts only while Steam runs).
    fn account_hints(&self) -> Box<dyn AccountHints> {
        match &self.hints {
            HintSource::Fixed(h) => Box::new(h.clone()),
            HintSource::Registry if cfg!(windows) => {
                pgl_core::steam::loginusers::registry_hints(self.running())
            }
            HintSource::Registry => Box::new(Hints::default()),
        }
    }

    /// The accounts a new entry of ours goes to (`loginusers::targets` with this user's hints).
    pub(crate) fn targets(
        &self,
        installs: &[SteamInstall],
    ) -> pgl_core::steam::loginusers::Targets {
        pgl_core::steam::loginusers::targets(installs, &*self.account_hints())
    }

    pub(crate) fn installs(&self) -> Vec<SteamInstall> {
        if !self.roots.is_empty() {
            return find_installs_in(self.roots.iter().map(|r| (r.clone(), InstallKind::Native)));
        }
        self.home.as_deref().map(find_installs).unwrap_or_default()
    }

    /// The program that starts Steam or asks it to quit: the test's stand-in, `steam.exe` in the first install's
    /// folder on Windows (Steam is not on its PATH), else `steam` (core's [`steam_command`]).
    fn steam_program(&self) -> PathBuf {
        if let Some(p) = &self.program {
            return p.clone();
        }
        if cfg!(windows)
            && let Some(i) = self.installs().first()
        {
            return steam_exe(&i.root);
        }
        steam_command(InstallKind::Native, false).0.into()
    }

    /// Whether a Steam of this user runs. When that cannot be told (no `/proc`), it counts
    /// as not running: the worst case is a shortcut Steam drops again at its exit.
    pub(crate) fn running(&self) -> bool {
        #[cfg(windows)]
        if self.program.is_none() {
            return pgl_core::steam::install::steam_running_windows();
        }
        if self.flatpak {
            return self
                .home
                .as_deref()
                .and_then(pgl_core::steam::install::steam_pipe_read)
                .unwrap_or(false);
        }
        current_uid(&self.proc_root).is_some_and(|uid| steam_running(&self.proc_root, uid))
    }

    /// `steam`, started by a waiter of its own once no Steam process of ours is left (polled
    /// as the flow polls, at most as long): a process group of its own, saying nothing, so it
    /// outlives the launcher. Without a known uid Steam is started at once.
    fn steam_when_gone(&self) -> std::io::Result<Child> {
        if cfg!(windows) && self.program.is_none() {
            return self.steam_when_gone_windows();
        }
        let Some(uid) = current_uid(&self.proc_root) else {
            return self.steam(false);
        };
        let (_, args) = steam_command(InstallKind::Native, false);
        let program = self.steam_program();
        let poll = self.close_poll.max(Duration::from_millis(10));
        let tries = (self.close_bound.as_millis() / poll.as_millis()).max(1);
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(WAIT_THEN_START)
            .arg("pgl-steam-restart")
            .arg(&self.proc_root)
            .arg(uid.to_string())
            .arg(tries.to_string())
            .arg(format!("{:.3}", poll.as_secs_f64()))
            .arg(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        pgl_core::spawn_retrying_busy(|| cmd.spawn())
    }

    /// `steam` (or `steam -shutdown`) in a process group of its own, saying nothing: it
    /// outlives the launcher and must not write into its terminal.
    fn steam(&self, shutdown: bool) -> std::io::Result<Child> {
        if self.flatpak && self.program.is_none() {
            // No `steam` in the sandbox: the host's Steam takes the URL through the desktop's handler.
            let url = if shutdown {
                "steam://exit"
            } else {
                "steam://open/main"
            };
            let mut cmd = Command::new("xdg-open");
            cmd.arg(url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0);
            return pgl_core::spawn_retrying_busy(|| cmd.spawn());
        }
        let (_, args) = steam_command(InstallKind::Native, shutdown);
        let mut cmd = Command::new(self.steam_program());
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        pgl_core::spawn_retrying_busy(|| cmd.spawn())
    }
}

impl SteamEnv {
    /// Windows' [`SteamEnv::steam_when_gone`]: the same waiter as a hidden PowerShell (no `sh` there), polling for
    /// `steam` and `steamwebhelper` processes as long as the flow would, then starting `steam.exe`. Only for a flow
    /// aborted while Steam was closing (the launcher quitting): the usual restart starts Steam at once.
    fn steam_when_gone_windows(&self) -> std::io::Result<Child> {
        let poll = self.close_poll.max(Duration::from_millis(10));
        let tries = (self.close_bound.as_millis() / poll.as_millis()).max(1);
        let exe = self.steam_program();
        let script = windows_wait_then_start(&exe, tries, poll.as_millis());
        let mut cmd = Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
        ])
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
        pgl_core::spawn_retrying_busy(|| cmd.spawn())
    }
}

/// The PowerShell of [`SteamEnv::steam_when_gone_windows`]: the path in single quotes (a quote in it doubled).
fn windows_wait_then_start(exe: &Path, tries: u128, poll_ms: u128) -> String {
    let exe = exe.display().to_string().replace('\'', "''");
    format!(
        "$i=0; while ($i -lt {tries} -and (Get-Process steam,steamwebhelper -ErrorAction SilentlyContinue)) \
         {{ Start-Sleep -Milliseconds {poll_ms}; $i++ }}; Start-Process -FilePath '{exe}'"
    )
}

/// Waits for a child we do not otherwise care about, so that it never stays behind as a
/// zombie: a dead `steam` in `/proc` would read as a Steam that still runs.
fn reap(mut child: Child) {
    let waiter = std::thread::Builder::new()
        .name("steam-child".into())
        .spawn(move || {
            let _ = child.wait();
        });
    // No thread: the child is left to init when the launcher exits.
    drop(waiter);
}

/// Where the flow writes its log lines; shared with the restart guard, which may outlive the
/// flow's own task.
pub(crate) type Log = std::sync::Arc<dyn Fn(&str) + Send + Sync>;

/// Starts Steam again when dropped, unless disarmed: made as soon as Steam was asked to close,
/// it goes wherever the flow goes. A flow that ends normally, panics in the middle or is
/// aborted (the launcher quits while Steam is closing or closed) drops it, so a Steam we
/// closed is never left closed. Only a Steam that did not close in time disarms it: that
/// one still runs.
pub(crate) struct RestartSteam {
    env: Option<SteamEnv>,
    log: Log,
}

impl RestartSteam {
    pub(crate) fn new(env: &SteamEnv, log: Log) -> RestartSteam {
        RestartSteam {
            env: Some(env.clone()),
            log,
        }
    }

    pub(crate) fn disarm(mut self) {
        self.env = None;
    }
}

impl Drop for RestartSteam {
    /// Starts Steam at once when it has exited (the usual case: the writing came after it).
    /// When it is still closing (the flow was aborted: the launcher is quitting), a detached
    /// waiter process waits for its exit and starts it then. It is not a thread: the launcher
    /// may exit a moment later, and a `steam` sent to a Steam that is still exiting can be
    /// lost, either of which would leave Steam closed.
    fn drop(&mut self) {
        let Some(env) = self.env.take() else {
            return;
        };
        let started = if env.running() {
            env.steam_when_gone()
        } else {
            env.steam(false)
        };
        match started {
            Ok(child) => reap(child),
            Err(e) => (self.log)(&format!("steam: cannot start Steam again: {e}")),
        }
    }
}

/// The waiter [`SteamEnv::steam_when_gone`] runs (`sh -c`): it looks for a `steam` or
/// `steamwebhelper` process of the uid in the `/proc` given, as core's `steam_running` does,
/// at most `$3` times `$4` seconds apart, then starts Steam with the rest of its arguments.
const WAIT_THEN_START: &str = r#"P=$1 U=$2 N=$3 D=$4
shift 4
running() {
  for d in "$P"/[0-9]*; do
    [ "$(stat -c %u "$d" 2>/dev/null)" = "$U" ] || continue
    c=$(cat "$d/comm" 2>/dev/null) || continue
    case "$c" in steam|steamwebhelper) return 0 ;; esac
  done
  return 1
}
i=0
while [ "$i" -lt "$N" ] && running; do
  sleep "$D"
  i=$((i + 1))
done
exec "$@"
"#;

/// The entries of ours on an account after the write: the one `apply` keeps up to date, and
/// any other whose `Exe` is a `playergency-launcher` (an older copy added by hand). Those
/// others are left alone; their number is returned.
fn duplicates(user_dir: &Path) -> usize {
    let Ok(bytes) = pgl_core::steam::read_file(
        &user_dir.join("config/shortcuts.vdf"),
        pgl_core::steam::vdf::MAX_INPUT as u64 + 1,
    ) else {
        return 0;
    };
    let Ok(sc) = Shortcuts::parse(&bytes) else {
        return 0;
    };
    let ours = sc
        .entries()
        .iter()
        .filter(|e| {
            e.get_str("Exe").is_some_and(|exe| {
                let exe = exe.strip_prefix(b"\"").unwrap_or(exe);
                let exe = exe.strip_suffix(b"\"").unwrap_or(exe);
                pgl_core::steam::shortcut::is_launcher_file_name(
                    exe.rsplit(|b| *b == b'/' || *b == b'\\')
                        .next()
                        .unwrap_or_default(),
                )
            })
        })
        .count();
    ours.saturating_sub(1)
}

/// Core's reports with what the screen shows beside each: the account's name and the other
/// entries of ours there.
fn accounts(reports: Vec<UserReport>) -> Vec<SteamAccount> {
    reports
        .into_iter()
        .map(|report| SteamAccount {
            name: persona_name(&report.user_dir),
            duplicates: if report.problem.is_none() {
                duplicates(&report.user_dir)
            } else {
                0
            },
            report,
        })
        .collect()
}

/// File work off the async threads; a panic there is a failure like any other.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Error::Io {
            path: PathBuf::from("steam task"),
            source: std::io::Error::other(e),
        })
}

/// One line per account that could not be done, in core's words, for the log: the UI shows
/// only what kind of problem it was.
fn log_problems<'a>(reports: impl IntoIterator<Item = &'a UserReport>, log: &dyn Fn(&str)) {
    for report in reports {
        match &report.problem {
            Some(UserProblem::CorruptVdf(why)) => log(&format!(
                "steam: {}: shortcuts.vdf cannot be read ({why}); left untouched",
                report.user_dir.display()
            )),
            Some(UserProblem::Io(why)) => log(&format!("steam: {why}")),
            Some(UserProblem::NoEntry) => log(&format!(
                "steam: {}: no entry of ours, artwork not written",
                report.user_dir.display()
            )),
            None => {}
        }
    }
}

/// Asks Steam to close and waits until it has: `true` once no Steam process is left. The
/// `-shutdown` child is reaped on the way (a zombie named `steam` would look like Steam).
async fn close_steam(env: &SteamEnv, log: &(dyn Fn(&str) + Sync)) -> Option<bool> {
    let mut asked = match env.steam(true) {
        Ok(child) => Some(child),
        Err(e) => {
            // Nobody was asked: waiting a minute would be waiting for nothing.
            log(&format!("steam: cannot ask Steam to close: {e}"));
            return None;
        }
    };
    let started = tokio::time::Instant::now();
    let closed = loop {
        tokio::time::sleep(env.close_poll).await;
        if let Some(child) = &mut asked
            && !matches!(child.try_wait(), Ok(None))
        {
            asked = None;
        }
        if !env.running() {
            break true;
        }
        if started.elapsed() >= env.close_bound {
            break false;
        }
    };
    if let Some(child) = asked {
        reap(child);
    }
    Some(closed)
}

/// Adds the launcher to Steam on the account signed in last (`loginusers::targets`; never every account: on a shared
/// PC the others are other people's): the launcher is copied to its fixed place, then the shortcut and the artwork are
/// written, with Steam closed first (and started again afterwards) when `restart` allows it. Several accounts and none
/// known to be the last one: nothing is written and Steam is left alone ([`SteamOutcome::AccountUnknown`]). A Flatpak
/// Steam is not supported: nothing is written under it.
pub(crate) async fn add(
    env: &SteamEnv,
    layout: &Layout,
    art: Artwork,
    restart: bool,
    log: Log,
) -> Result<SteamOutcome> {
    // The Flatpak's shortcut runs `flatpak run <id>`; the binary is never copied out of it (Flathub forbids it, and
    // the copy could not run outside the sandbox).
    let exe = if env.flatpak {
        PathBuf::from(pgl_core::steam::shortcut::FLATPAK_EXE)
    } else if let Some(installed) = crate::update::installed_program() {
        // Windows with the installer's program: the entry names it, no copy into the data folder (the
        // first steamcheck found the entry naming `<data>\bin\playergency-launcher.exe`, a copy the updater never
        // updates). Always `None` on Linux.
        installed
    } else {
        let (layout, current) = (layout.clone(), env.current_exe.clone());
        blocking(move || install_self(&layout, &current)).await??
    };
    if env.launched_by_steam {
        return Ok(SteamOutcome::DesktopOnly);
    }
    let installs = env.installs();
    if installs.is_empty() {
        return Ok(SteamOutcome::NoSteam);
    }
    let flatpak = installs.iter().any(|i| i.kind == InstallKind::Flatpak);
    let native = installs.iter().any(|i| i.kind == InstallKind::Native);
    if !native {
        return Ok(SteamOutcome::FlatpakOnly { exe });
    }
    // The account first: Steam is never closed for an add that would write nowhere.
    let to = env.targets(&installs);
    if to.accounts.is_empty() {
        if to.undetermined {
            log("steam: several Steam accounts and none signed in last; nothing written");
            return Ok(SteamOutcome::AccountUnknown);
        }
        return Ok(SteamOutcome::Applied {
            accounts: Vec::new(),
            flatpak,
            restarted: false,
            exe,
        });
    }
    // Nothing is written under a Flatpak install, so only a native one needs Steam closed.
    let guard = if env.running() {
        if !restart {
            return Ok(SteamOutcome::NeedsRestart);
        }
        // Armed before Steam is asked: from here on, whatever happens, Steam is started again.
        let guard = RestartSteam::new(env, log.clone());
        match close_steam(env, &*log).await {
            Some(true) => Some(guard),
            Some(false) => {
                guard.disarm();
                log("steam: Steam did not close in time; nothing was written");
                return Ok(SteamOutcome::ShutdownTimedOut);
            }
            None => {
                guard.disarm();
                return Ok(SteamOutcome::ShutdownTimedOut);
            }
        }
    } else {
        None
    };
    let restarted = guard.is_some();
    let target = exe.clone();
    // The guard goes into the file work: Steam is started again when the writing is over,
    // also when the flow's own task was aborted meanwhile or the writing panicked.
    let legacy = crate::testsplit::legacy_steam_programs(layout);
    let (accounts, layouts) = blocking(move || {
        // The test build moved out of production's place: the old place's entry becomes this one first (Steam is
        // closed now), so the add below finds it and never makes a second entry.
        // That rewrites only entries of ours that are there, on whichever account an older launcher put them.
        let mut layout_accounts = to.accounts.clone();
        if let Some(legacy) = legacy {
            let legacy: Vec<&Path> = legacy.iter().map(PathBuf::as_path).collect();
            let moved =
                pgl_core::steam::shortcut::migrate_legacy_exe(&installs, &legacy, &target, &art);
            for r in moved.into_iter().filter(|r| r.problem.is_none()) {
                if !layout_accounts.contains(&r.user_dir) {
                    layout_accounts.push(r.user_dir);
                }
            }
        }
        let reports = apply(&to.accounts, &target, &art, Mode::Full);
        // Steam Input's "Gamepad with Gyro" layout for the shortcut, while Steam is still stopped (the account written
        // to, and those whose renamed entry is keyed by the new name now); the file is the Deck controller's, so only
        // on a Deck.
        let deck = pgl_core::host::HostInfo::detect().is_steam_deck;
        let layouts = pgl_core::steam::input::apply(&layout_accounts, deck);
        drop(guard);
        (accounts(reports), layouts)
    })
    .await?;
    log_problems(accounts.iter().map(|a| &a.report), &*log);
    // Counts only: the configset path holds the account id, which the diagnostics report must never carry.
    let written = layouts
        .iter()
        .filter(|l| matches!(l, Ok(pgl_core::steam::input::Outcome::Written(_))))
        .count();
    let failed = layouts.iter().filter(|l| l.is_err()).count();
    if written > 0 || failed > 0 {
        log(&format!(
            "steam: Steam Input \"Gamepad\" layout set for {written} account(s), not set for {failed}"
        ));
    }
    Ok(SteamOutcome::Applied {
        accounts,
        flatpak,
        restarted,
        exe,
    })
}

/// The Flatpak's first starts after its app id changed (`gg.playergency.Launcher` → `com.playergency.Launcher`): a shortcut still running the old id is rewritten in place (appid, artwork, play time and the Steam
/// Input layout kept), as „Dodaj do Steam” would – only while Steam is closed, since a running Steam writes its
/// own copy of the file back. With Steam open it waits for a start with Steam closed or for „Dodaj do Steam”.
pub(crate) async fn migrate_old_flatpak_id(env: &SteamEnv, log: &(dyn Fn(&str) + Sync)) {
    if !env.flatpak || env.launched_by_steam {
        return;
    }
    let installs = env.installs();
    let found = {
        let installs = installs.clone();
        blocking(move || pgl_core::steam::shortcut::old_flatpak_entry_in(&installs)).await
    };
    if !matches!(found, Ok(true)) {
        return;
    }
    if env.running() {
        log(
            "steam: the shortcut still runs the old app id; rewritten when Steam is closed or by „Dodaj do Steam”",
        );
        return;
    }
    let art = crate::steam_art::ARTWORK;
    match blocking(move || pgl_core::steam::shortcut::migrate_old_flatpak_id(&installs, &art)).await
    {
        Ok(reports) => {
            log_problems(&reports, log);
            log(&format!(
                "steam: the old app id's shortcut now runs com.playergency.Launcher on {} account(s)",
                reports.iter().filter(|r| r.problem.is_none()).count()
            ));
        }
        Err(e) => log(&format!("steam: old app id shortcut: {e}")),
    }
}

/// The program our shortcut names: `flatpak` inside the Flatpak (its entry is found by the app id), else the
/// installed copy in the data folder.
pub(crate) fn shortcut_exe(env: &SteamEnv, layout: &Layout) -> PathBuf {
    if env.flatpak {
        PathBuf::from(pgl_core::steam::shortcut::FLATPAK_EXE)
    } else if let Some(installed) = crate::update::installed_program() {
        // Windows with the installer's program: Steam starts that one, never a copy in the data folder.
        installed
    } else {
        layout.bin_path()
    }
}

/// The accounts whose entry of ours counts as "the launcher is in Steam": the account „Dodaj do Steam” writes to, or,
/// when that is not known, every account. Another person's account holding an entry an older launcher wrote there
/// never stands for this one's.
fn entry_accounts(env: &SteamEnv, installs: &[SteamInstall]) -> Vec<PathBuf> {
    let to = env.targets(installs);
    if to.accounts.is_empty() {
        all_accounts(installs)
    } else {
        to.accounts
    }
}

/// The name Steam shows for the account „Dodaj do Steam” would write to, only when this device has several accounts
/// (one account needs no name) and Steam has one for it. For the screen only: never logged.
pub(crate) fn target_name(env: &SteamEnv) -> Option<String> {
    let installs = env.installs();
    if all_accounts(&installs).len() < 2 {
        return None;
    }
    match env.targets(&installs).accounts.as_slice() {
        [one] => persona_name(one),
        _ => None,
    }
}

/// Whether the Steam account „Dodaj do Steam” writes to already has the launcher's entry (install.sh added it, or an
/// earlier add; [`entry_accounts`]): read only, nothing is written (`pgl_core::steam::shortcut::entry_in`).
pub(crate) fn entry_exists(env: &SteamEnv, layout: &Layout) -> bool {
    let installs = env.installs();
    pgl_core::steam::shortcut::entry_in(&entry_accounts(env, &installs), &shortcut_exe(env, layout))
        // The test build's entry from before its move (rewritten as soon as Steam is closed): it is there.
        || crate::testsplit::legacy_steam_programs(layout).is_some_and(|legacy| {
            let legacy: Vec<&Path> = legacy.iter().map(PathBuf::as_path).collect();
            pgl_core::steam::shortcut::legacy_exe_entry_in(&installs, &legacy)
        })
}

/// `playergency-launcher --steam-artwork` (install.sh: whether an entry of ours is there, and after SteamOS's "Add to Steam"):
/// what a start by Steam does ([`Mode::ArtworkOnly`]: the library pictures of an entry that exists, `shortcuts.vdf`
/// never written, so safe while Steam runs), at once. One line per account; `true` when at least one account has our
/// entry, read before any picture is written ([`entry_exists`]'s check): pictures that cannot be written never make
/// install.sh hand the menu entry to SteamOS's "Add to Steam" a second time. The pictures go to every account with our
/// entry (an older launcher's entries included); "found" is the target account's ([`entry_accounts`]).
pub(crate) fn artwork_now(env: &SteamEnv, exe: &Path, art: &Artwork) -> (Vec<String>, bool) {
    let installs = env.installs();
    let found = pgl_core::steam::shortcut::entry_in(&entry_accounts(env, &installs), exe);
    let reports = apply(&all_accounts(&installs), exe, art, Mode::ArtworkOnly);
    let mut lines: Vec<String> = reports
        .iter()
        .map(|r| {
            let dir = r.user_dir.display();
            match (&r.problem, r.appid) {
                (None, Some(appid)) => {
                    format!("steam: {dir}: library pictures of shortcut {appid} in config/grid")
                }
                (None, None) => format!("steam: {dir}: library pictures written"),
                (Some(UserProblem::NoEntry), _) => format!("steam: {dir}: no entry of ours (yet)"),
                (Some(UserProblem::CorruptVdf(why)), _) => {
                    format!("steam: {dir}: shortcuts.vdf cannot be read ({why}); left untouched")
                }
                (Some(UserProblem::Io(why)), _) => format!("steam: {why}"),
            }
        })
        .collect();
    if reports.is_empty() {
        lines.push("steam: no Steam account found".to_string());
    }
    (lines, found)
}

/// Writes the library pictures of an entry that exists; `shortcuts.vdf` is never touched, so
/// this is safe while Steam runs. Nothing is reported to the UI: the log says what happened.
pub(crate) async fn refresh_artwork(
    env: &SteamEnv,
    exe: &Path,
    art: Artwork,
    log: &(dyn Fn(&str) + Sync),
) {
    // Every account with an entry of ours (also one an older launcher wrote): only our own pictures are written.
    let (accounts, exe) = (all_accounts(&env.installs()), exe.to_path_buf());
    match blocking(move || apply(&accounts, &exe, &art, Mode::ArtworkOnly)).await {
        Ok(reports) => {
            log_problems(&reports, log);
            let done = reports.iter().filter(|r| r.problem.is_none()).count();
            log(&format!(
                "steam: artwork checked on {done} of {} accounts",
                reports.len()
            ));
        }
        Err(e) => log(&format!("steam: artwork: {e}")),
    }
}

/// The test build moved out of the production launcher's place (`crate::testsplit`): Steam's entry of the old place's
/// program (`legacy_exe`) becomes this build's own (`exe`: its name, a new appid, its artwork). Steam closed: done,
/// `Ok(line)`. Steam running (its copy of `shortcuts.vdf` would be written back): only the old entry's library
/// pictures become this build's (safe while it runs), and `Err` says why, so the step is tried again at the next
/// start. No such entry: `Ok`.
pub(crate) fn migrate_legacy_entry(
    env: &SteamEnv,
    legacy_exe: &[&Path],
    exe: &Path,
) -> std::result::Result<String, String> {
    let installs = env.installs();
    if !pgl_core::steam::shortcut::legacy_exe_entry_in(&installs, legacy_exe) {
        return Ok("steam: no entry of the old place".into());
    }
    let art = crate::steam_art::ARTWORK;
    if env.running() {
        for legacy in legacy_exe {
            let _ = apply(&all_accounts(&installs), legacy, &art, Mode::ArtworkOnly);
        }
        return Err(
            "steam: the old place's entry is rewritten once Steam is closed (its pictures are this build's now)"
                .into(),
        );
    }
    let reports = pgl_core::steam::shortcut::migrate_legacy_exe(&installs, legacy_exe, exe, &art);
    // Steam Input's layout is kept by the shortcut's name: the new name gets ours (Steam closed; the Deck only), as
    // „Dodaj do Steam” does – on the accounts whose entry was renamed, no other.
    let deck = pgl_core::host::HostInfo::detect().is_steam_deck;
    let moved: Vec<PathBuf> = (reports.iter())
        .filter(|r| r.problem.is_none())
        .map(|r| r.user_dir.clone())
        .collect();
    let _ = pgl_core::steam::input::apply(&moved, deck);
    match reports.iter().find_map(|r| r.problem.as_ref()) {
        Some(p) => Err(format!("steam: the old place's entry: {p:?}")),
        None => Ok(format!(
            "steam: the old place's entry is now {} on {} account(s)",
            crate::APP_TITLE,
            reports.len()
        )),
    }
}
