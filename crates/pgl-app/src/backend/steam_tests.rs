//! The Steam flow against a temp home, a made-up `/proc` and a script in place of `steam`:
//! no test here can see or touch the machine's own Steam.

use pgl_core::os::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pgl_core::Layout;
use pgl_core::steam::shortcut::{APP_NAME, UserProblem};
use pgl_core::steam::vdf::{Shortcuts, Value};

use super::SteamOutcome;
use super::steam::{self, SteamEnv};
use crate::steam_art::ARTWORK;

/// A machine without Steam, for tests that are not about it: no home folder, no `/proc`,
/// and `false` in place of the `steam` program.
pub(super) fn nowhere() -> SteamEnv {
    SteamEnv {
        home: None,
        roots: Vec::new(),
        proc_root: PathBuf::from("/nonexistent/proc"),
        launched_by_steam: false,
        current_exe: super::tests::sh_exe(),
        program: Some(PathBuf::from("/bin/false")),
        flatpak: false,
        close_poll: Duration::from_millis(10),
        close_bound: Duration::from_millis(300),
        hints: steam::HintSource::Fixed(Default::default()),
    }
}

/// The appid Steam itself gave a hand-added entry (it is not the CRC formula's).
const OLD_APPID: u32 = 3_982_058_717;
/// The made-up Steam process.
const STEAM_PID: &str = "4242";

/// Stands in for `steam`: writes what it was asked into `calls`, and on `-shutdown` "closes
/// Steam" (removes its made-up process) unless a file `stubborn` says not to. With a file
/// `slow` (seconds) Steam takes that long to exit, and just before it does, writes into
/// `at-exit` whether the file named in `watch` exists then. Saved as `fake-steam`, never `steam`: a running
/// script's process name is its file name, and a process named `steam` on the host makes every rig session there
/// destroy its pads (pgl-rig steam::refusals; CL2's rd-132211 lost its pads to this test, reds).
const STEAM_SCRIPT: &str = r#"#!/bin/sh
here=$(dirname "$0")
if [ "$1" = "-shutdown" ]; then
  echo shutdown >> "$here/calls"
  if [ -e "$here/slow" ]; then
    (
      sleep "$(cat "$here/slow")"
      if [ -e "$(cat "$here/watch")" ]; then echo written; else echo untouched; fi > "$here/at-exit"
      rm -rf "$here/proc/4242"
    ) &
  elif [ ! -e "$here/stubborn" ]; then
    rm -rf "$here/proc/4242"
  fi
else
  echo start >> "$here/calls"
fi
"#;

/// A home folder, a data folder, a `/proc` and a `steam`, all under one temp folder.
pub(super) struct World {
    dir: tempfile::TempDir,
    pub layout: Layout,
    pub env: SteamEnv,
    log: Arc<Mutex<Vec<String>>>,
}

impl World {
    pub fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        std::fs::create_dir_all(at("home")).unwrap();
        // `self` is ours, which is where the uid comes from.
        std::fs::create_dir_all(at("proc/self")).unwrap();
        std::fs::write(at("launcher-build"), b"launcher build 1").unwrap();
        std::fs::write(at("fake-steam"), STEAM_SCRIPT).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(at("fake-steam"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let env = SteamEnv {
            home: Some(at("home")),
            roots: Vec::new(),
            proc_root: at("proc"),
            launched_by_steam: false,
            current_exe: at("launcher-build"),
            program: Some(at("fake-steam")),
            flatpak: false,
            close_poll: Duration::from_millis(10),
            close_bound: Duration::from_millis(300),
            hints: steam::HintSource::Fixed(Default::default()),
        };
        World {
            layout: Layout::new(at("data")),
            env,
            log: Arc::new(Mutex::new(Vec::new())),
            dir,
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// An account of the native Steam (the install is made with it).
    pub fn native(&self, id: &str) -> PathBuf {
        let user = self.at("home/.local/share/Steam/userdata").join(id);
        std::fs::create_dir_all(user.join("config")).unwrap();
        user
    }

    /// An account of a Flatpak Steam.
    fn flatpak(&self, id: &str) -> PathBuf {
        let user = self
            .at("home/.var/app/com.valvesoftware.Steam/data/Steam/userdata")
            .join(id);
        std::fs::create_dir_all(user.join("config")).unwrap();
        user
    }

    /// Steam's own `loginusers.vdf` of the native install, naming `accounts` (folder, name); `last` is the folder
    /// Steam marks `MostRecent` (the account signed in last), if any.
    pub fn name_accounts(&self, accounts: &[(&str, &str)], last: Option<&str>) {
        let config = self.at("home/.local/share/Steam/config");
        std::fs::create_dir_all(&config).unwrap();
        let mut text = String::from("\"users\"\n{\n");
        for (folder, name) in accounts {
            let id: u64 = folder.parse().unwrap();
            let recent = if last == Some(*folder) { "1" } else { "0" };
            text.push_str(&format!(
                "\t\"{}\"\n\t{{\n\t\t\"PersonaName\"\t\t\"{name}\"\n\t\t\"MostRecent\"\t\t\"{recent}\"\n\t}}\n",
                id + pgl_core::steam::loginusers::STEAMID64_BASE
            ));
        }
        text.push_str("}\n");
        std::fs::write(config.join("loginusers.vdf"), text).unwrap();
    }

    /// A Steam process of ours "runs".
    pub fn steam_runs(&self) {
        let process = self.at("proc").join(STEAM_PID);
        std::fs::create_dir_all(&process).unwrap();
        std::fs::write(process.join("comm"), "steam\n").unwrap();
    }

    /// Steam ignores `-shutdown`.
    pub fn steam_is_stubborn(&self) {
        std::fs::write(self.at("stubborn"), "").unwrap();
    }

    /// Steam takes `seconds` to exit after `-shutdown`, and notes then whether `watch` exists.
    fn steam_is_slow(&self, seconds: &str, watch: &Path) {
        std::fs::write(self.at("slow"), seconds).unwrap();
        std::fs::write(self.at("watch"), watch.as_os_str().as_encoded_bytes()).unwrap();
    }

    /// Waits until `steam` was asked for `calls` (in order), at most 20 s.
    async fn wait_for_calls(&self, calls: &str) {
        let started = Instant::now();
        while self.calls() != calls {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "calls: {:?}",
                self.calls()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// What `steam` was asked, in order.
    pub fn calls(&self) -> String {
        std::fs::read_to_string(self.at("calls")).unwrap_or_default()
    }

    pub fn log(&self) -> String {
        self.log.lock().unwrap().join("\n")
    }

    /// The flow's log, as the backend gives it (it may outlive the call: the restart guard).
    fn logger(&self) -> steam::Log {
        let lines = self.log.clone();
        Arc::new(move |line: &str| lines.lock().unwrap().push(line.to_string()))
    }

    async fn add(&self, restart: bool) -> pgl_core::Result<SteamOutcome> {
        steam::add(&self.env, &self.layout, ARTWORK, restart, self.logger()).await
    }

    async fn refresh_artwork(&self) {
        let log = |line: &str| self.log.lock().unwrap().push(line.to_string());
        steam::refresh_artwork(&self.env, &self.layout.bin_path(), ARTWORK, &log).await;
    }
}

pub(super) fn vdf_of(user: &Path) -> PathBuf {
    user.join("config/shortcuts.vdf")
}

fn shortcuts(user: &Path) -> Shortcuts {
    Shortcuts::parse(&std::fs::read(vdf_of(user)).unwrap()).unwrap()
}

/// The five library pictures of `appid` in an account's grid folder, with what they hold.
fn pictures(appid: u32) -> [(String, &'static [u8]); 5] {
    [
        (format!("{appid}p.png"), ARTWORK.portrait),
        (format!("{appid}.png"), ARTWORK.wide),
        (format!("{appid}_hero.png"), ARTWORK.hero),
        (format!("{appid}_logo.png"), ARTWORK.logo),
        (format!("{appid}_icon.png"), ARTWORK.icon),
    ]
}

fn assert_pictures(user: &Path, appid: u32) {
    let grid = user.join("config/grid");
    for (name, bytes) in pictures(appid) {
        assert_eq!(std::fs::read(grid.join(&name)).unwrap(), bytes, "{name}");
    }
    assert_eq!(
        std::fs::read_dir(&grid).unwrap().count(),
        5,
        "five, no more"
    );
}

fn text(key: &str, value: &str) -> (Vec<u8>, Value) {
    (
        key.as_bytes().to_vec(),
        Value::Str(value.as_bytes().to_vec()),
    )
}

fn number(key: &str, value: u32) -> (Vec<u8>, Value) {
    (key.as_bytes().to_vec(), Value::I32(value))
}

/// Somebody else's shortcut.
fn foreign(name: &str) -> Vec<(Vec<u8>, Value)> {
    vec![
        number("appid", 2_900_000_001),
        text("AppName", name),
        text("Exe", "\"/usr/bin/other-game\""),
        text("StartDir", "\"/usr/bin/\""),
        text("LaunchOptions", "--fast"),
        number("LastPlayTime", 1_700_000_000),
    ]
}

fn applied(outcome: SteamOutcome) -> (Vec<pgl_core::steam::shortcut::UserReport>, bool) {
    match outcome {
        SteamOutcome::Applied {
            accounts, flatpak, ..
        } => (accounts.into_iter().map(|a| a.report).collect(), flatpak),
        other => panic!("not applied: {other:?}"),
    }
}

#[cfg(unix)]
#[tokio::test]
async fn adds_the_shortcut_and_five_pictures_on_the_account_signed_in_last_only() {
    let world = World::new();
    // Two accounts on the device (a shared PC, a family's Deck): only the one signed in last is ours to write to.
    let other = world.native("11111111");
    let users = [world.native("22222222")];
    world.name_accounts(
        &[("11111111", "Ania_MC"), ("22222222", "Blokowy Kuba")],
        Some("22222222"),
    );
    let (reports, flatpak) = applied(world.add(false).await.unwrap());
    assert!(!flatpak);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].user_dir, users[0]);
    assert!(reports.iter().all(|r| r.problem.is_none() && r.created));
    assert_untouched(&other);

    // The launcher was copied to its fixed place, which is what Steam starts.
    let bin = world.layout.bin_path();
    assert_eq!(std::fs::read(&bin).unwrap(), b"launcher build 1");
    pgl_core::testing::assert_mode(&bin, 0o755);
    for (user, report) in users.iter().zip(&reports) {
        let sc = shortcuts(user);
        assert_eq!(sc.entries().len(), 1);
        let entry = &sc.entries()[0];
        assert_eq!(entry.get_str("AppName"), Some(APP_NAME.as_bytes()));
        assert_eq!(APP_NAME, crate::IDENTITY.name);
        assert_eq!(
            entry.get_str("Exe"),
            Some(format!("\"{}\"", bin.display()).as_bytes())
        );
        let appid = entry.get_u32("appid").unwrap();
        assert_eq!(report.appid, Some(appid));
        // The icon is a file of the grid folder, named in the entry.
        let icon = user.join(format!("config/grid/{appid}_icon.png"));
        assert_eq!(
            entry.get_str("icon"),
            Some(icon.as_os_str().as_encoded_bytes())
        );
        assert_pictures(user, appid);
    }
    // Steam was not running: it is neither asked to close nor started.
    assert_eq!(world.calls(), "");

    // A second run changes nothing: one entry, the same bytes, no backup of an equal file.
    let before: Vec<Vec<u8>> = (users.iter())
        .map(|u| std::fs::read(vdf_of(u)).unwrap())
        .collect();
    let (again, _) = applied(world.add(false).await.unwrap());
    assert!(again.iter().all(|r| r.problem.is_none() && !r.created));
    for (user, bytes) in users.iter().zip(&before) {
        assert_eq!(&std::fs::read(vdf_of(user)).unwrap(), bytes);
        assert!(!user.join("config/shortcuts.vdf.pgl-bak").exists());
    }
    assert_untouched(&other);
}

/// Nothing of ours under another account's folder: its `config/` as `World::native` made it (empty), and no Steam
/// Input layout under `Steam Controller Configs/<id>`.
fn assert_untouched(user: &Path) {
    let config: Vec<_> = std::fs::read_dir(user.join("config"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(config.is_empty(), "{} got {config:?}", user.display());
    let id = user.file_name().unwrap();
    let root = user.parent().unwrap().parent().unwrap();
    assert!(
        !root
            .join("steamapps/common/Steam Controller Configs")
            .join(id)
            .exists()
    );
}

/// Several accounts and none signed in last (no `loginusers.vdf`, or one without `MostRecent`): nothing is written
/// anywhere and a running Steam is not even asked to close. One account needs no file.
#[cfg(unix)]
#[tokio::test]
async fn several_accounts_and_none_signed_in_last_write_nothing() {
    let world = World::new();
    let users = [world.native("11111111"), world.native("22222222")];
    world.steam_runs();
    assert_eq!(world.add(true).await.unwrap(), SteamOutcome::AccountUnknown);
    world.name_accounts(
        &[("11111111", "Ania_MC"), ("22222222", "Blokowy Kuba")],
        None,
    );
    assert_eq!(world.add(true).await.unwrap(), SteamOutcome::AccountUnknown);
    // MostRecent names an account with no folder here: someone else's, not one of these.
    world.name_accounts(&[("33333333", "Gość")], Some("33333333"));
    assert_eq!(world.add(true).await.unwrap(), SteamOutcome::AccountUnknown);
    assert_eq!(world.calls(), "", "Steam left alone");
    for user in &users {
        assert_untouched(user);
    }
    assert!(
        world.log().contains("none signed in last"),
        "{}",
        world.log()
    );
    assert!(!world.log().contains("Kuba"));
    assert_eq!(
        super::add_report(&SteamOutcome::AccountUnknown).1,
        super::add_exit::ACCOUNT_UNKNOWN
    );
}

/// A shared Windows PC: the install's last sign-in (`MostRecent`) was another Windows user's; this user's own Steam
/// signs in as `AccountName` "kuba_login" (`AutoLoginUser`), so the entry goes to that account only. With this user's
/// Steam signed in now (`ActiveUser`) that account wins. The registry is behind `SteamEnv::hints` (fixed here).
#[cfg(unix)]
#[tokio::test]
async fn this_windows_users_own_account_beats_the_installs_last_sign_in() {
    let mut world = World::new();
    let (kuba, ania, gosc) = (
        world.native("11111111"),
        world.native("22222222"),
        world.native("33333333"),
    );
    let config = world.at("home/.local/share/Steam/config");
    std::fs::create_dir_all(&config).unwrap();
    let base = pgl_core::steam::loginusers::STEAMID64_BASE;
    std::fs::write(
        config.join("loginusers.vdf"),
        format!(
            "\"users\"\n{{\n\t\"{}\"\n\t{{\n\t\t\"AccountName\"\t\t\"kuba_login\"\n\t\t\"MostRecent\"\t\t\"0\"\n\t}}\n\t\"{}\"\n\t{{\n\t\t\"AccountName\"\t\t\"ania_login\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}}\n}}\n",
            base + 11111111,
            base + 22222222
        ),
    )
    .unwrap();
    world.env.hints = steam::HintSource::Fixed(pgl_core::steam::loginusers::Hints {
        active_user: None,
        auto_login_user: Some("Kuba_Login".into()),
    });
    let (reports, _) = applied(world.add(false).await.unwrap());
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].user_dir, kuba);
    assert_untouched(&ania);
    assert_untouched(&gosc);
    world.env.hints = steam::HintSource::Fixed(pgl_core::steam::loginusers::Hints {
        active_user: Some(33333333),
        auto_login_user: Some("kuba_login".into()),
    });
    let (reports, _) = applied(world.add(false).await.unwrap());
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].user_dir, gosc);
    assert_untouched(&ania);
}

#[cfg(unix)]
#[tokio::test]
async fn a_lone_account_is_written_without_loginusers() {
    let world = World::new();
    let user = world.native("11111111");
    let (reports, _) = applied(world.add(false).await.unwrap());
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].user_dir, user);
    assert_eq!(shortcuts(&user).entries().len(), 1);
}

/// "Already in Steam" (the first start's offer skipped) is the target account's: an entry an older launcher wrote
/// into another person's account never stands for this one. That old entry still gets its pictures refreshed.
#[cfg(unix)]
#[tokio::test]
async fn the_entry_that_counts_is_the_target_accounts_and_old_entries_elsewhere_keep_their_pictures()
 {
    let world = World::new();
    let (mine, theirs) = (world.native("11111111"), world.native("22222222"));
    world.name_accounts(
        &[("11111111", "Blokowy Kuba"), ("22222222", "Ania_MC")],
        Some("22222222"),
    );
    // An older launcher wrote to every account: give both an entry.
    applied(world.add(false).await.unwrap());
    world.name_accounts(
        &[("11111111", "Blokowy Kuba"), ("22222222", "Ania_MC")],
        Some("11111111"),
    );
    applied(world.add(false).await.unwrap());
    assert!(steam::entry_exists(&world.env, &world.layout));
    // Now only theirs holds one (ours removed by hand): this account is not in Steam yet.
    std::fs::write(vdf_of(&mine), Shortcuts::empty().to_bytes().unwrap()).unwrap();
    assert!(!steam::entry_exists(&world.env, &world.layout));
    // Its pictures are still ours to keep fresh.
    let appid = shortcuts(&theirs).entries()[0].get_u32("appid").unwrap();
    std::fs::remove_dir_all(theirs.join("config/grid")).unwrap();
    world.refresh_artwork().await;
    assert_pictures(&theirs, appid);
    // The name the offer shows is the target's, and only with several accounts.
    assert_eq!(
        steam::target_name(&world.env).as_deref(),
        Some("Blokowy Kuba")
    );
    std::fs::remove_dir_all(&theirs).unwrap();
    assert_eq!(steam::target_name(&world.env), None);
}

/// The entry a stage 1 test build left behind (added by hand: its own name, its own place,
/// an appid Steam chose) becomes "Playergency Launcher" where it stands.
#[cfg(unix)]
#[tokio::test]
async fn an_old_entry_of_ours_is_renamed_in_place_never_duplicated() {
    let world = World::new();
    let user = world.native("11111111");
    let mut sc = Shortcuts::empty();
    sc.push(foreign("First")).unwrap();
    sc.push(vec![
        number("appid", OLD_APPID),
        text("AppName", "playergency-launcher"),
        text("Exe", "\"/home/someone/playergency-launcher\""),
        text("StartDir", "/home/someone/"),
        text("icon", ""),
        text("LaunchOptions", "--demo"),
        number("LastPlayTime", 1_732_000_000),
    ])
    .unwrap();
    sc.push(foreign("Last")).unwrap();
    let original = sc.to_bytes().unwrap();
    std::fs::write(vdf_of(&user), &original).unwrap();

    let (reports, _) = applied(world.add(false).await.unwrap());
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].problem, None);
    assert!(!reports[0].created, "updated, not added");
    assert_eq!(reports[0].appid, Some(OLD_APPID));

    let after = shortcuts(&user);
    assert_eq!(after.entries().len(), 3, "never a second entry of ours");
    let ours = &after.entries()[1];
    assert_eq!(ours.get_str("AppName"), Some(APP_NAME.as_bytes()));
    let bin = world.layout.bin_path();
    assert_eq!(
        ours.get_str("Exe"),
        Some(format!("\"{}\"", bin.display()).as_bytes())
    );
    // What Steam keyed on the entry stays: its appid, and with it the play time and the
    // launch options of the user.
    assert_eq!(ours.get_u32("appid"), Some(OLD_APPID));
    assert_eq!(ours.get_u32("LastPlayTime"), Some(1_732_000_000));
    assert_eq!(ours.get_str("LaunchOptions"), Some(&b"--demo"[..]));
    assert_pictures(&user, OLD_APPID);
    // The others are as they were, field for field, and the old file is kept beside.
    let before = Shortcuts::parse(&original).unwrap();
    for i in [0, 2] {
        assert_eq!(after.entries()[i].fields(), before.entries()[i].fields());
    }
    assert_eq!(
        std::fs::read(user.join("config/shortcuts.vdf.pgl-bak")).unwrap(),
        original
    );
    // And once it is ours by name, a further run finds it by its place and changes nothing.
    let renamed = std::fs::read(vdf_of(&user)).unwrap();
    applied(world.add(false).await.unwrap());
    assert_eq!(std::fs::read(vdf_of(&user)).unwrap(), renamed);
}

#[cfg(unix)]
#[tokio::test]
async fn a_running_steam_is_asked_about_first_and_nothing_is_written() {
    let world = World::new();
    let user = world.native("11111111");
    world.steam_runs();
    assert_eq!(world.add(false).await.unwrap(), SteamOutcome::NeedsRestart);
    assert!(!vdf_of(&user).exists());
    assert!(!user.join("config/grid").exists());
    assert_eq!(world.calls(), "", "Steam is not closed without a yes");
}

#[cfg(unix)]
#[tokio::test]
async fn a_restart_closes_steam_writes_and_starts_it_again() {
    let world = World::new();
    let user = world.native("11111111");
    world.steam_runs();
    let (reports, _) = applied(world.add(true).await.unwrap());
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].problem, None);
    assert_eq!(shortcuts(&user).entries().len(), 1);
    // Steam is started again without being waited for: the script says so in a moment.
    world.wait_for_calls("shutdown\nstart\n").await;
}

/// Steam that takes its time to exit: polled many times, and not a byte is written before
/// it has gone; then it is written and Steam is started again.
#[cfg(unix)]
#[tokio::test]
async fn nothing_is_written_until_a_slow_steam_has_exited() {
    let mut world = World::new();
    world.env.close_bound = Duration::from_secs(20);
    let user = world.native("11111111");
    world.steam_runs();
    world.steam_is_slow("0.4", &vdf_of(&user));
    let started = Instant::now();
    let SteamOutcome::Applied { restarted, .. } = world.add(true).await.unwrap() else {
        panic!("not applied");
    };
    assert!(restarted);
    assert!(started.elapsed() >= Duration::from_millis(400));
    assert_eq!(
        std::fs::read_to_string(world.at("at-exit")).unwrap(),
        "untouched\n",
        "written while Steam still ran"
    );
    assert_eq!(shortcuts(&user).entries().len(), 1);
    world.wait_for_calls("shutdown\nstart\n").await;
}

/// The launcher quits while Steam is closing (the backend's tasks are aborted): Steam, which
/// we asked to close, is started again, and nothing was written.
#[cfg(unix)]
#[tokio::test]
async fn an_aborted_flow_starts_steam_again() {
    let mut world = World::new();
    world.env.close_bound = Duration::from_secs(20);
    let world = Arc::new(world);
    let user = world.native("11111111");
    world.steam_runs();
    world.steam_is_slow("1", &vdf_of(&user));
    let flow = {
        let world = world.clone();
        tokio::spawn(async move { world.add(true).await })
    };
    world.wait_for_calls("shutdown\n").await;
    flow.abort();
    assert!(flow.await.unwrap_err().is_cancelled());
    world.wait_for_calls("shutdown\nstart\n").await;
    // Started only once the old Steam had exited (it notes its exit just before).
    assert!(
        world.at("at-exit").exists(),
        "started before the old Steam exited"
    );
    assert!(!vdf_of(&user).exists());
}

/// The guard starts Steam again on every way out: dropped, or unwound by a panic in the
/// middle of the writing; disarmed (Steam did not close) it does nothing.
#[cfg(unix)]
#[test]
fn the_restart_guard_starts_steam_on_drop_and_on_a_panic() {
    let world = World::new();
    // `steam` is started, not waited for: its line comes a moment later.
    let calls = |want: &str| {
        let started = Instant::now();
        while world.calls() != want {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{:?} log: {:?}",
                world.calls(),
                world.log.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    drop(steam::RestartSteam::new(&world.env, world.logger()));
    calls("start\n");
    let guard = steam::RestartSteam::new(&world.env, world.logger());
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _guard = guard;
        panic!("the writing failed");
    }));
    assert!(unwound.is_err());
    calls("start\nstart\n");
    steam::RestartSteam::new(&world.env, world.logger()).disarm();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(world.calls(), "start\nstart\n");
}

/// A guard dropped while Steam is still closing (an aborted flow) waits for its exit and
/// starts it only then; a Steam that never exits is started after the bound all the same.
#[cfg(unix)]
#[test]
fn the_restart_guard_waits_for_steam_to_exit() {
    let mut world = World::new();
    world.env.close_bound = Duration::from_secs(20);
    world.steam_runs();
    drop(steam::RestartSteam::new(&world.env, world.logger()));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(world.calls(), "", "started while the old Steam still ran");
    std::fs::remove_dir_all(world.at("proc").join(STEAM_PID)).unwrap();
    let started = Instant::now();
    while world.calls() != "start\n" {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{:?}",
            world.calls()
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    // The bound: a Steam that stays is not waited for forever.
    world.env.close_bound = Duration::from_millis(200);
    world.steam_runs();
    drop(steam::RestartSteam::new(&world.env, world.logger()));
    let started = Instant::now();
    while world.calls() != "start\nstart\n" {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{:?}",
            world.calls()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(started.elapsed() >= Duration::from_millis(200));
}

/// Set by [`the_restart_outlives_a_launcher_that_quits_at_once`] for the child it runs.
const GUARD_CHILD_ENV: &str = "PGL_TEST_RESTART_GUARD_CHILD";

/// The "launcher" of [`the_restart_outlives_a_launcher_that_quits_at_once`]: in a process of its
/// own it drops a guard while Steam still runs and exits at once. Does nothing otherwise.
#[cfg(unix)]
#[test]
#[ignore = "run as a child process by the_restart_outlives_a_launcher_that_quits_at_once"]
fn restart_guard_child() {
    let Some(dir) = std::env::var_os(GUARD_CHILD_ENV).map(PathBuf::from) else {
        return;
    };
    let env = SteamEnv {
        home: None,
        roots: Vec::new(),
        proc_root: dir.join("proc"),
        launched_by_steam: false,
        current_exe: PathBuf::from("/bin/sh"),
        program: Some(dir.join("fake-steam")),
        flatpak: false,
        close_poll: Duration::from_millis(20),
        close_bound: Duration::from_secs(20),
        hints: steam::HintSource::Fixed(Default::default()),
    };
    drop(steam::RestartSteam::new(&env, Arc::new(|_: &str| {})));
    std::process::exit(0);
}

/// The launcher quits while Steam is still closing: the guard drops and the process exits at
/// once. Steam is started all the same, after it has exited, by a waiter that outlives the
/// launcher.
#[cfg(unix)]
#[test]
fn the_restart_outlives_a_launcher_that_quits_at_once() {
    let world = World::new();
    world.steam_runs();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "backend::steam_tests::restart_guard_child",
            "--test-threads=1",
        ])
        .env(GUARD_CHILD_ENV, world.dir.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "{status:?}");
    // The "launcher" is gone; the old Steam still runs: not started yet.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(world.calls(), "", "started while the old Steam still ran");
    std::fs::remove_dir_all(world.at("proc").join(STEAM_PID)).unwrap();
    let started = Instant::now();
    while world.calls() != "start\n" {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{:?}",
            world.calls()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// An older entry of ours beside the exact one is never deleted: the answer counts it, so the
/// screen can ask for it to be removed by hand.
#[cfg(unix)]
#[tokio::test]
async fn an_old_entry_beside_ours_is_kept_and_counted() {
    let world = World::new();
    let user = world.native("11111111");
    let bin = world.layout.bin_path();
    let mut sc = Shortcuts::empty();
    sc.push(vec![
        number("appid", OLD_APPID),
        text("AppName", APP_NAME),
        text("Exe", &format!("\"{}\"", bin.display())),
    ])
    .unwrap();
    sc.push(foreign("Other")).unwrap();
    sc.push(vec![
        number("appid", 2_900_000_002),
        text("AppName", "playergency-launcher"),
        text("Exe", "\"/home/someone/old/playergency-launcher\""),
    ])
    .unwrap();
    std::fs::write(vdf_of(&user), sc.to_bytes().unwrap()).unwrap();
    let SteamOutcome::Applied { accounts, .. } = world.add(false).await.unwrap() else {
        panic!("not applied");
    };
    assert_eq!(accounts[0].report.problem, None);
    assert_eq!(accounts[0].duplicates, 1);
    let after = shortcuts(&user);
    assert_eq!(after.entries().len(), 3, "nothing deleted");
    assert_eq!(after.entries()[0].get_u32("appid"), Some(OLD_APPID));
    assert_eq!(
        after.entries()[2].get_str("Exe"),
        Some(&b"\"/home/someone/old/playergency-launcher\""[..])
    );
    // A clean account has none.
    let clean = world.native("22222222");
    world.name_accounts(&[("22222222", "Blokowy Kuba")], Some("22222222"));
    let SteamOutcome::Applied { accounts, .. } = world.add(false).await.unwrap() else {
        panic!("not applied");
    };
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].report.user_dir, clean);
    assert_eq!(accounts[0].duplicates, 0);
}

/// Each account comes with the name Steam shows for it (a fixture name here), which is
/// never written into the log.
#[cfg(unix)]
#[tokio::test]
async fn accounts_carry_their_steam_name_never_logged() {
    let world = World::new();
    world.native("11");
    world.native("22");
    world.name_accounts(&[("11", "Blokowy Kuba")], Some("11"));
    let SteamOutcome::Applied { accounts, .. } = world.add(false).await.unwrap() else {
        panic!("not applied");
    };
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].name.as_deref(), Some("Blokowy Kuba"));
    // A target Steam names nothing for: no name.
    world.name_accounts(&[("11", "Blokowy Kuba"), ("22", "")], Some("22"));
    let SteamOutcome::Applied { accounts, .. } = world.add(false).await.unwrap() else {
        panic!("not applied");
    };
    assert_eq!(accounts[0].name, None);
    assert!(!format!("{accounts:?}").contains("Kuba"));
    assert!(!world.log().contains("Kuba"), "{}", world.log());
}

#[cfg(unix)]
#[tokio::test]
async fn a_steam_that_does_not_close_times_out_and_nothing_is_written() {
    let world = World::new();
    let user = world.native("11111111");
    world.steam_runs();
    world.steam_is_stubborn();
    let started = Instant::now();
    assert_eq!(
        world.add(true).await.unwrap(),
        SteamOutcome::ShutdownTimedOut
    );
    assert!(started.elapsed() >= world.env.close_bound);
    assert!(!vdf_of(&user).exists());
    assert!(!user.join("config/grid").exists());
    // Asked to close once; a Steam that is still there is not started a second time.
    assert_eq!(world.calls(), "shutdown\n");
    assert!(
        world.log().contains("did not close in time"),
        "{}",
        world.log()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn without_a_steam_program_nobody_waits_a_minute() {
    let mut world = World::new();
    world.native("11111111");
    world.steam_runs();
    world.env.program = Some(world.at("no-such-program"));
    world.env.close_bound = Duration::from_secs(60);
    let started = Instant::now();
    assert_eq!(
        world.add(true).await.unwrap(),
        SteamOutcome::ShutdownTimedOut
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(world.log().contains("cannot ask Steam to close"));
}

#[cfg(unix)]
#[tokio::test]
async fn started_by_steam_or_without_steam_nothing_is_written() {
    let mut world = World::new();
    assert_eq!(world.add(false).await.unwrap(), SteamOutcome::NoSteam);
    let user = world.native("11111111");
    world.env.launched_by_steam = true;
    assert_eq!(world.add(false).await.unwrap(), SteamOutcome::DesktopOnly);
    assert!(!vdf_of(&user).exists());
    assert_eq!(world.calls(), "");
    // A machine whose home folder is not known has no Steam either.
    world.env.launched_by_steam = false;
    world.env.home = None;
    assert_eq!(world.add(false).await.unwrap(), SteamOutcome::NoSteam);
}

/// A Flatpak Steam is not supported: nothing is written under it. Alone it is an answer of
/// its own (with the launcher's place, for adding it by hand); beside a native Steam, that one
/// is done and the answer says a Flatpak one is there too. A Flatpak Steam that runs is not
/// closed for it.
#[cfg(unix)]
#[tokio::test]
async fn a_flatpak_steam_is_named_and_left_alone() {
    let world = World::new();
    let flatpak_user = world.flatpak("33333333");
    world.steam_runs();
    assert_eq!(
        world.add(false).await.unwrap(),
        SteamOutcome::FlatpakOnly {
            exe: world.layout.bin_path()
        }
    );
    assert_eq!(world.calls(), "");

    // Beside a native Steam: that one is done (it does not run now).
    std::fs::remove_dir_all(world.at("proc").join(STEAM_PID)).unwrap();
    let user = world.native("11111111");
    let SteamOutcome::Applied {
        accounts,
        flatpak,
        restarted,
        exe,
    } = world.add(false).await.unwrap()
    else {
        panic!("not applied");
    };
    assert!(flatpak && !restarted);
    assert_eq!(exe, world.layout.bin_path());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].report.user_dir, user);
    assert_eq!(shortcuts(&user).entries().len(), 1);
    assert!(!vdf_of(&flatpak_user).exists());
    assert!(!flatpak_user.join("config/grid").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_damaged_file_is_reported_logged_and_left_and_no_other_account_stands_in() {
    let world = World::new();
    let (bad, other) = (world.native("11111111"), world.native("22222222"));
    world.name_accounts(&[("11111111", "a"), ("22222222", "b")], Some("11111111"));
    std::fs::write(vdf_of(&bad), b"not a shortcuts file").unwrap();
    let (reports, _) = applied(world.add(false).await.unwrap());
    assert_eq!(reports.len(), 1);
    assert!(matches!(
        reports[0].problem,
        Some(UserProblem::CorruptVdf(_))
    ));
    assert_eq!(
        std::fs::read(vdf_of(&bad)).unwrap(),
        b"not a shortcuts file"
    );
    assert!(!bad.join("config/grid").exists());
    assert_untouched(&other);
    assert!(world.log().contains("cannot be read"), "{}", world.log());
}

#[cfg(unix)]
#[tokio::test]
async fn a_launcher_that_cannot_be_copied_is_a_failure() {
    let mut world = World::new();
    let user = world.native("11111111");
    world.env.current_exe = world.at("gone");
    assert!(world.add(false).await.is_err());
    assert!(!vdf_of(&user).exists());
}

/// Started from the Steam entry: the pictures are put right, also while Steam runs, and
/// `shortcuts.vdf` is never written.
#[cfg(unix)]
#[tokio::test]
async fn artwork_is_refreshed_for_an_existing_entry_only() {
    let world = World::new();
    let with_entry = world.native("11111111");
    applied(world.add(false).await.unwrap());
    let without_entry = world.native("22222222");
    let appid = shortcuts(&with_entry).entries()[0]
        .get_u32("appid")
        .unwrap();
    let vdf = std::fs::read(vdf_of(&with_entry)).unwrap();
    let hero = with_entry.join(format!("config/grid/{appid}_hero.png"));
    std::fs::write(&hero, b"an older picture").unwrap();
    std::fs::remove_file(with_entry.join(format!("config/grid/{appid}_logo.png"))).unwrap();

    world.steam_runs();
    world.refresh_artwork().await;
    assert_pictures(&with_entry, appid);
    assert_eq!(std::fs::read(vdf_of(&with_entry)).unwrap(), vdf);
    assert!(!vdf_of(&without_entry).exists());
    assert!(!without_entry.join("config/grid").exists());
    assert_eq!(world.calls(), "");
    let log = world.log();
    assert!(log.contains("no entry of ours"), "{log}");
    assert!(log.contains("artwork checked on 1 of 2 accounts"), "{log}");
}

/// `--steam-artwork` right after SteamOS's "Add to Steam": an entry Steam made by itself (its own appid, the
/// installed binary by its file name) gets the five pictures under that appid, `shortcuts.vdf` stays as Steam wrote
/// it, an account without our entry is named, and with no entry anywhere it says so and reports no success.
#[cfg(unix)]
#[test]
fn steam_artwork_now_fills_an_entry_steam_made_itself() {
    let world = World::new();
    let user = world.native("11111111");
    let other = world.native("22222222");
    let (lines, any) = steam::artwork_now(&world.env, &world.layout.bin_path(), &ARTWORK);
    assert!(!any, "{lines:?}");
    assert!(
        lines.iter().all(|l| l.contains("no entry of ours")),
        "{lines:?}"
    );

    let mut sc = Shortcuts::empty();
    sc.push(foreign("Other game")).unwrap();
    sc.push(vec![
        number("appid", OLD_APPID),
        text("AppName", APP_NAME),
        text(
            "Exe",
            &format!(
                "\"/home/steamos/.local/share/{}/bin/playergency-launcher\"",
                crate::IDENTITY.data_dir
            ),
        ),
        text(
            "StartDir",
            &format!(
                "\"/home/steamos/.local/share/{}/bin/\"",
                crate::IDENTITY.data_dir
            ),
        ),
    ])
    .unwrap();
    let bytes = sc.to_bytes().unwrap();
    std::fs::write(vdf_of(&user), &bytes).unwrap();

    world.steam_runs();
    let (lines, any) = steam::artwork_now(&world.env, &world.layout.bin_path(), &ARTWORK);
    assert!(any, "{lines:?}");
    assert_pictures(&user, OLD_APPID);
    assert_eq!(std::fs::read(vdf_of(&user)).unwrap(), bytes);
    assert!(!other.join("config/grid").exists());
    assert!(
        lines
            .iter()
            .any(|l| l.contains(&format!("shortcut {OLD_APPID}"))),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("no entry of ours")),
        "{lines:?}"
    );
    assert_eq!(world.calls(), "");
}

/// An entry of ours whose pictures cannot be written (here `config/grid` is a file) is still "already in Steam": the
/// answer comes from the read-only entry check, so install.sh never hands the menu entry to SteamOS's "Add to Steam"
/// a second time (a second shortcut).
#[cfg(unix)]
#[test]
fn steam_artwork_now_counts_an_entry_whose_pictures_fail_as_there() {
    let world = World::new();
    let user = world.native("11111111");
    let mut sc = Shortcuts::empty();
    sc.push(vec![
        number("appid", OLD_APPID),
        text("AppName", APP_NAME),
        text(
            "Exe",
            &format!(
                "\"/home/steamos/.local/share/{}/bin/playergency-launcher\"",
                crate::IDENTITY.data_dir
            ),
        ),
    ])
    .unwrap();
    std::fs::write(vdf_of(&user), sc.to_bytes().unwrap()).unwrap();
    std::fs::write(user.join("config/grid"), b"not a folder").unwrap();
    let (lines, any) = steam::artwork_now(&world.env, &world.layout.bin_path(), &ARTWORK);
    assert!(any, "{lines:?}");
    assert!(
        !lines.iter().any(|l| l.contains("shortcut ")),
        "pictures reported written: {lines:?}"
    );
}

/// Windows: Steam's folder comes from the registry (`roots`; here a temp folder in its place), the entry runs
/// the copied `playergency-launcher.exe` by its Windows path, the pictures go to every account's grid folder, and a
/// hand-added entry of an older copy (any case, `.exe`) is updated in place, never duplicated.
#[cfg(windows)]
#[tokio::test]
async fn windows_adds_the_shortcut_with_windows_paths() {
    let mut world = World::new();
    let root = world.at(r"Program Files (x86)\Steam");
    let users = ["11111111", "22222222"].map(|id| {
        let user = root.join("userdata").join(id);
        std::fs::create_dir_all(user.join("config")).unwrap();
        user
    });
    let mut sc = Shortcuts::empty();
    sc.push(foreign("First")).unwrap();
    sc.push(vec![
        number("appid", OLD_APPID),
        text("AppName", "Playergency"),
        text("Exe", r#""D:\Old\Playergency-Launcher.EXE""#),
        text("StartDir", r#""D:\Old\""#),
        text("icon", ""),
        number("LastPlayTime", 1_732_000_000),
    ])
    .unwrap();
    std::fs::write(vdf_of(&users[1]), sc.to_bytes().unwrap()).unwrap();
    world.env.roots = vec![root.clone()];
    // Steam's loginusers.vdf in its folder: `last` signed in last; only that account is written to.
    let signed_in = |last: &str| {
        std::fs::create_dir_all(root.join("config")).unwrap();
        let id: u64 = last.parse().unwrap();
        let text = format!(
            "\"users\"\n{{\n\t\"{}\"\n\t{{\n\t\t\"MostRecent\"\t\t\"1\"\n\t}}\n}}\n",
            id + pgl_core::steam::loginusers::STEAMID64_BASE
        );
        std::fs::write(root.join("config").join("loginusers.vdf"), text).unwrap();
    };

    signed_in("22222222");
    let (second, flatpak) = applied(world.add(false).await.unwrap());
    assert!(!flatpak);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].user_dir, users[1]);
    assert!(second[0].problem.is_none() && !second[0].created);
    assert!(
        !vdf_of(&users[0]).exists(),
        "the other account is not written to"
    );
    signed_in("11111111");
    let (first, _) = applied(world.add(false).await.unwrap());
    assert_eq!(first.len(), 1);
    assert!(first[0].problem.is_none() && first[0].created);
    let reports = [first[0].clone(), second[0].clone()];
    let bin = world.layout.bin_path();
    assert!(
        bin.ends_with(r"bin\playergency-launcher.exe"),
        "{}",
        bin.display()
    );
    assert_eq!(std::fs::read(&bin).unwrap(), b"launcher build 1");
    let exe = format!("\"{}\"", bin.display());
    assert!(!exe.contains('/'), "a Windows path: {exe}");
    let start_dir = format!("\"{}\"", bin.parent().unwrap().display());
    for (user, report) in users.iter().zip(&reports) {
        let after = shortcuts(user);
        let ours: Vec<_> = (after.entries().iter())
            .filter(|e| e.get_str("AppName") == Some(APP_NAME.as_bytes()))
            .collect();
        assert_eq!(ours.len(), 1, "one entry of ours");
        let entry = ours[0];
        assert_eq!(entry.get_str("Exe"), Some(exe.as_bytes()));
        assert_eq!(entry.get_str("StartDir"), Some(start_dir.as_bytes()));
        let appid = entry.get_u32("appid").unwrap();
        assert_eq!(report.appid, Some(appid));
        let icon = (user.join("config").join("grid")).join(format!("{appid}_icon.png"));
        assert_eq!(
            entry.get_str("icon"),
            Some(icon.as_os_str().as_encoded_bytes())
        );
        assert_pictures(user, appid);
    }
    // The hand-added entry kept what Steam keyed on it.
    let second = shortcuts(&users[1]);
    assert_eq!(second.entries().len(), 2);
    assert_eq!(second.entries()[1].get_u32("appid"), Some(OLD_APPID));
    assert_eq!(
        second.entries()[1].get_u32("LastPlayTime"),
        Some(1_732_000_000)
    );
    // Steam was not running: it is neither asked to close nor started.
    assert_eq!(world.calls(), "");
}

/// `--add-to-steam`'s lines and exit codes: 0 only when an account has our entry, a running Steam is its own code
/// (install.sh leaves it to the first start), and no account name is ever printed.
#[test]
fn add_to_steam_cli_reports_each_outcome() {
    use super::{SteamAccount, add_exit, add_report};
    use pgl_core::steam::shortcut::UserReport;
    let account = |created, problem| SteamAccount {
        report: UserReport {
            user_dir: PathBuf::from("/h/.steam/steam/userdata/1"),
            appid: Some(42),
            created,
            problem,
        },
        name: Some("Secret Persona".into()),
        duplicates: 0,
    };
    let applied = |accounts| SteamOutcome::Applied {
        accounts,
        flatpak: false,
        restarted: false,
        exe: PathBuf::from("/x/bin/playergency-launcher"),
    };
    let (lines, code) = add_report(&applied(vec![account(true, None)]));
    assert_eq!(code, 0);
    assert_eq!(
        lines,
        ["steam: /h/.steam/steam/userdata/1: added (shortcut 42)"]
    );
    let (lines, code) = add_report(&applied(vec![account(false, None)]));
    assert_eq!(code, 0);
    assert!(
        lines[0].contains("already there (shortcut 42)"),
        "{lines:?}"
    );
    let (lines, code) = add_report(&applied(vec![account(
        false,
        Some(UserProblem::CorruptVdf("bad".into())),
    )]));
    assert_eq!(code, 1);
    assert!(lines[0].contains("left untouched"), "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains("Secret Persona")));
    assert_eq!(
        add_report(&SteamOutcome::NeedsRestart).1,
        add_exit::STEAM_RUNNING
    );
    assert_eq!(add_report(&SteamOutcome::NoSteam).1, add_exit::NO_STEAM);
    assert_eq!(add_report(&SteamOutcome::DesktopOnly).1, add_exit::NOT_NOW);
    let (lines, code) = add_report(&SteamOutcome::FlatpakOnly {
        exe: PathBuf::from("/x/bin/playergency-launcher"),
    });
    assert_eq!(code, add_exit::FLATPAK_ONLY);
    assert!(
        lines[0].contains("/x/bin/playergency-launcher"),
        "{lines:?}"
    );
}

/// The test build's old entries (the old place's program, and SteamOS's entry of the old menu file): while Steam runs
/// they only get this build's pictures and the step is tried again; with Steam closed they become this build's own.
#[cfg(unix)]
#[test]
fn the_old_place_s_entries_wait_for_steam_to_close_then_become_ours() {
    let world = World::new();
    let old_exe = "/home/deck/.local/share/playergency-launcher/bin/playergency-launcher";
    let old_desk = "/home/deck/.local/share/applications/playergency-launcher.desktop";
    let new_exe =
        Path::new("/home/deck/.local/share/playergency-launcher-test/bin/playergency-launcher");
    let users = [world.native("11111111"), world.native("22222222")];
    for (user, exe) in users.iter().zip([old_exe, old_desk]) {
        let mut sc = Shortcuts::empty();
        sc.push(vec![
            number("appid", OLD_APPID),
            text("AppName", pgl_core::identity::STABLE.name),
            text("Exe", &format!("\"{exe}\"")),
            text(
                "StartDir",
                "\"/home/deck/.local/share/playergency-launcher/bin/\"",
            ),
            number("LastPlayTime", 1_700_000_000),
        ])
        .unwrap();
        std::fs::write(vdf_of(user), sc.to_bytes().unwrap()).unwrap();
    }
    let legacy = [Path::new(old_exe), Path::new(old_desk)];

    world.steam_runs();
    let r = steam::migrate_legacy_entry(&world.env, &legacy, new_exe);
    assert!(r.is_err(), "{r:?}");
    for (user, exe) in users.iter().zip([old_exe, old_desk]) {
        let sc = shortcuts(user);
        assert_eq!(sc.entries().len(), 1);
        assert_eq!(
            sc.entries()[0].get_str("Exe"),
            Some(format!("\"{exe}\"").as_bytes()),
            "untouched while Steam runs"
        );
        // This build's pictures are there at once.
        assert_pictures(user, OLD_APPID);
    }
    assert_eq!(world.calls(), "", "Steam is never asked to close for it");

    std::fs::remove_dir_all(world.env.proc_root.join(STEAM_PID)).unwrap();
    let r = steam::migrate_legacy_entry(&world.env, &legacy, new_exe);
    assert!(r.is_ok(), "{r:?}");
    for user in &users {
        let sc = shortcuts(user);
        assert_eq!(
            sc.entries().len(),
            1,
            "rewritten in place, never a second entry"
        );
        let e = &sc.entries()[0];
        assert_eq!(
            e.get_str("Exe"),
            Some(format!("\"{}\"", new_exe.display()).as_bytes())
        );
        assert_eq!(e.get_str("AppName"), Some(APP_NAME.as_bytes()));
        assert_eq!(
            e.get_u32("LastPlayTime"),
            Some(1_700_000_000),
            "play time kept"
        );
        let appid = e.get_u32("appid").unwrap();
        assert_pictures(user, appid);
    }
    assert!(!pgl_core::steam::shortcut::legacy_exe_entry_in(
        &world.env.installs(),
        &legacy
    ));
}
