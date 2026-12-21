//! What the installer decides, without touching the system: which mode a start is, where the program goes, what the
//! install record and the "Installed apps" entry say, what may be deleted. Unit-tested on every system; `sys` does
//! the Windows side.

use std::path::{Path, PathBuf};

use pgl_update::{Channel, Version};

use crate::i18n::Lang;

/// The product's name: the program folder, the shortcut, the "Installed apps" entry, the version resource. The test
/// build's („Playergency Launcher Test”, `pgl_core::identity`) is its own everywhere, so the two install side by side.
pub const PRODUCT: &str = crate::IDENTITY.name;
/// The program folder's name (`Programs\<this>`): the identity's own.
pub const PROGRAM_DIR: &str = crate::IDENTITY.windows_dir;
/// Who publishes it ("Installed apps", the version resource): the footer's name.
pub const PUBLISHER: &str = "Bogusław Witek bwitek.dev";
/// The AppUserModelID of the launcher's window and of its shortcuts, so the taskbar groups the running launcher with
/// its pinned shortcut (CompanyName.ProductName, as Microsoft's guidance asks).
pub const APP_USER_MODEL_ID: &str = crate::IDENTITY.windows_aumid;
/// The program's own file in the install folder (the same name the updater swaps and Steam starts).
pub const EXE: &str = "playergency-launcher.exe";
/// The install record beside the program: the self-updater reads `kind` and `channel` from it.
pub const RECORD: &str = "install.toml";
/// The licence texts laid down beside the program (GPL section 4/6: the licence goes with every copy).
pub const LICENCE_FILE: &str = "LICENSE.txt";
pub const TRADEMARKS_FILE: &str = "TRADEMARKS.txt";
/// Every third-party part's licence (THIRD-PARTY-NOTICES.md): a Windows build is a GUI program, so `--licenses` prints
/// nothing there and the notices go beside the program as a file (goal 1's gap).
pub const NOTICES_FILE: &str = "THIRD-PARTY-NOTICES.txt";
/// The updater's folder in the install folder (state, staging, cached channel files).
pub const UPDATE_DIR: &str = ".update";
/// The Start menu's and the desktop's shortcut: the identity's own name.
pub const SHORTCUT: &str = if crate::IDENTITY.is_test() {
    TEST_SHORTCUT
} else {
    STABLE_SHORTCUT
};
/// The test build's shortcut.
pub const TEST_SHORTCUT: &str = "Playergency Launcher Test.lnk";
/// Production's shortcut (the test build's old place had it until 1.0.0-test.10; `crate::testsplit_win`).
pub const STABLE_SHORTCUT: &str = "Playergency Launcher.lnk";
/// Under HKCU: the "Installed apps" entry, the identity's own.
pub const UNINSTALL_KEY: &str = if crate::IDENTITY.is_test() {
    TEST_UNINSTALL_KEY
} else {
    STABLE_UNINSTALL_KEY
};
/// The test build's entry.
pub const TEST_UNINSTALL_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PlayergencyLauncherTest";
/// Production's entry (the test build's old place had it until 1.0.0-test.10; `crate::testsplit_win`).
pub const STABLE_UNINSTALL_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PlayergencyLauncher";
/// The site "Installed apps" links to.
pub const ABOUT_URL: &str = "https://playergency.com";
/// What a download of the installer is called (`Playergency-Launcher-Setup-0.1.1.exe`); a start of a file whose
/// stem begins so, with no arguments, is the installer.
pub const SETUP_STEM: &str = "playergency-launcher-setup";

/// The files the installer writes into the install folder; the uninstaller deletes these and the updater's (`.prev`,
/// [`UPDATE_DIR`]), never anything else, then the folder only if it is empty.
pub const FILES: [&str; 5] = [EXE, RECORD, LICENCE_FILE, TRADEMARKS_FILE, NOTICES_FILE];

/// The updater's kept previous binary (`pgl_update::install::Paths::prev`).
pub fn prev_name() -> String {
    format!("{EXE}.prev")
}

/// What this start of the program is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    Setup(SetupArgs),
    Uninstall(UninstallArgs),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SetupArgs {
    /// No window: the defaults or the flags, exit code for the result.
    pub silent: bool,
    pub dir: Option<PathBuf>,
    /// `None`: the window's default (on), or silent: on.
    pub desktop: Option<bool>,
    pub channel: Option<Channel>,
    /// Start the launcher after a silent install.
    pub launch: bool,
    pub lang: Option<Lang>,
    /// Shows one screen with sample state and does nothing (the rig's screenshots).
    pub preview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UninstallArgs {
    pub silent: bool,
    /// Also the data folder (games, worlds, accounts). Silent only; the window asks.
    pub remove_data: bool,
    /// The copy in %TEMP% that does the work, named by the installed copy: the install folder.
    pub handoff: Option<PathBuf>,
    pub lang: Option<Lang>,
    pub preview: Option<String>,
}

/// Whether `stem` (a file name without `.exe`) is the installer's download name: `Playergency-Launcher-Setup-0.1.1`,
/// a browser's `Playergency-Launcher-Setup-0.1.1 (1)`, spaces or underscores for the dashes. Case is ignored.
pub fn is_setup_name(stem: &str) -> bool {
    let norm: String = stem
        .chars()
        .map(|c| match c {
            ' ' | '_' | '.' => '-',
            c => c.to_ascii_lowercase(),
        })
        .collect();
    norm.starts_with(SETUP_STEM)
}

/// The mode of a start, or `None` for the launcher itself (whose own arguments `parse_args` reads). Explicit flags
/// decide first; the file name only for a double click (no arguments at all), and never for a copy with an install
/// record beside it (an installed program, whatever it is called).
pub fn invocation(
    args: &[String],
    exe: &Path,
    record_beside: bool,
) -> Result<Option<Invocation>, String> {
    let first = args.first().map(String::as_str);
    match first {
        Some("--setup") => setup_args(&args[1..]).map(|a| Some(Invocation::Setup(a))),
        Some("--uninstall") => uninstall_args(&args[1..]).map(|a| Some(Invocation::Uninstall(a))),
        Some(_) => Ok(None),
        None => {
            let named = exe
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(is_setup_name);
            Ok((named && !record_beside).then(|| Invocation::Setup(SetupArgs::default())))
        }
    }
}

fn lang_arg(v: &str) -> Result<Lang, String> {
    match v {
        "pl" => Ok(Lang::Pl),
        "en" => Ok(Lang::En),
        _ => Err(format!("--lang pl|en, not {v}")),
    }
}

fn setup_args(args: &[String]) -> Result<SetupArgs, String> {
    let mut a = SetupArgs::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--silent" => a.silent = true,
            "--dir" => a.dir = Some(PathBuf::from(value("--dir")?)),
            "--desktop-shortcut" => a.desktop = Some(true),
            "--no-desktop-shortcut" => a.desktop = Some(false),
            "--channel" => {
                let v = value("--channel")?;
                a.channel = Some(
                    Channel::from_code(&v)
                        .ok_or_else(|| format!("--channel stable|test, not {v}"))?,
                );
            }
            "--launch" => a.launch = true,
            "--lang" => a.lang = Some(lang_arg(&value("--lang")?)?),
            "--preview" => a.preview = Some(value("--preview")?),
            other => return Err(format!("setup: unknown argument {other}")),
        }
    }
    Ok(a)
}

fn uninstall_args(args: &[String]) -> Result<UninstallArgs, String> {
    let mut a = UninstallArgs::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--silent" => a.silent = true,
            "--remove-data" => a.remove_data = true,
            "--handoff" => a.handoff = Some(PathBuf::from(value("--handoff")?)),
            "--lang" => a.lang = Some(lang_arg(&value("--lang")?)?),
            "--preview" => a.preview = Some(value("--preview")?),
            other => return Err(format!("uninstall: unknown argument {other}")),
        }
    }
    Ok(a)
}

/// The default install folder: `%LOCALAPPDATA%\Programs\Playergency Launcher` (per user, no UAC; where Windows'
/// own per-user installs go).
pub fn default_dir(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Programs").join(PROGRAM_DIR)
}

/// The install folder for a folder the player picked: the product's own folder inside it, unless the pick already
/// is one (so picking `D:\Games` never spreads our files over `D:\Games`).
pub fn chosen_dir(picked: &Path) -> PathBuf {
    let named = picked
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(PROGRAM_DIR));
    if named {
        picked.to_path_buf()
    } else {
        picked.join(PROGRAM_DIR)
    }
}

/// What setup does, given what is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Install,
    Upgrade {
        from: Version,
    },
    Repair,
    /// A newer version is installed: setup refuses (the launcher updates itself).
    Newer {
        installed: Version,
    },
}

pub fn decide(ours: &Version, installed: Option<&Version>) -> Action {
    match installed {
        None => Action::Install,
        Some(v) if v < ours => Action::Upgrade { from: v.clone() },
        Some(v) if v == ours => Action::Repair,
        Some(v) => Action::Newer {
            installed: v.clone(),
        },
    }
}

/// The install record: the self-updater's `kind = "own"` and channel, and what wrote it.
pub fn record_text(channel: Channel, version: &str) -> String {
    format!(
        "# Written by the Playergency Launcher installer. The self-updater reads kind and channel.\n\
         kind = \"own\"\nchannel = \"{}\"\ninstalled_by = \"setup {version}\"\n",
        channel.code()
    )
}

/// The channel an existing record names (setup keeps it over an upgrade).
pub fn record_channel(text: &str) -> Option<Channel> {
    let table: toml::Table = toml::from_str(text).ok()?;
    table
        .get("channel")
        .and_then(|c| c.as_str())
        .and_then(Channel::from_code)
}

/// Whether a record says the folder is our own install.
pub fn record_is_own(text: &str) -> bool {
    toml::from_str::<toml::Table>(text)
        .ok()
        .and_then(|t| t.get("kind").and_then(|k| k.as_str()).map(|k| k == "own"))
        .unwrap_or(false)
}

/// A value of the "Installed apps" entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Str(String),
    Dword(u32),
}

/// The "Installed apps" entry (HKCU Uninstall key) for a program in `dir`.
pub fn entry_values(
    dir: &Path,
    version: &str,
    size_bytes: u64,
    date_yyyymmdd: &str,
) -> Vec<(&'static str, Value)> {
    let exe = dir.join(EXE);
    let exe = exe.display();
    let s = |v: String| Value::Str(v);
    vec![
        ("DisplayName", s(PRODUCT.into())),
        ("DisplayVersion", s(version.into())),
        ("Publisher", s(PUBLISHER.into())),
        ("DisplayIcon", s(format!("\"{exe}\",0"))),
        ("InstallLocation", s(dir.display().to_string())),
        ("InstallDate", s(date_yyyymmdd.into())),
        ("EstimatedSize", Value::Dword(size_kb(size_bytes))),
        ("UninstallString", s(format!("\"{exe}\" --uninstall"))),
        (
            "QuietUninstallString",
            s(format!("\"{exe}\" --uninstall --silent")),
        ),
        ("ModifyPath", s(format!("\"{exe}\" --setup"))),
        ("NoRepair", Value::Dword(1)),
        ("URLInfoAbout", s(ABOUT_URL.into())),
        ("HelpLink", s(ABOUT_URL.into())),
        (
            "Comments",
            s("Minecraft launcher with gamepad play and split screen".into()),
        ),
    ]
}

/// EstimatedSize is in KiB, rounded up.
pub fn size_kb(bytes: u64) -> u32 {
    u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX)
}

/// A size as the "where" screen shows it: `48 MB`.
pub fn shown_size(bytes: u64) -> String {
    format!("{}\u{a0}MB", bytes.div_ceil(1024 * 1024))
}

/// The data folder may be deleted only when it is a folder of its own: never a drive or a top folder, never one that
/// holds the install folder or the user's profile.
pub fn data_removable(data: &Path, install: &Path, profile: Option<&Path>) -> Result<(), String> {
    let depth = data.components().count();
    if depth < 3 {
        return Err(format!("{} is too near the root", data.display()));
    }
    if install.starts_with(data) && install != data {
        return Err(format!(
            "{} holds the install folder {}",
            data.display(),
            install.display()
        ));
    }
    if let Some(p) = profile
        && p.starts_with(data)
    {
        return Err(format!(
            "{} holds the profile {}",
            data.display(),
            p.display()
        ));
    }
    Ok(())
}

/// The UI language for the installer: Polish when Windows' first display language is Polish, English for any other,
/// Polish when Windows says nothing (the launcher's own default).
pub fn lang_of(ui_langs: &[String]) -> Lang {
    match ui_langs.iter().find(|l| !l.trim().is_empty()) {
        None => Lang::Pl,
        Some(l) if l.trim().to_ascii_lowercase().starts_with("pl") => Lang::Pl,
        Some(_) => Lang::En,
    }
}

/// `20261204` for the "Installed apps" entry, from days since 1970-01-01 (civil-from-days, H. Hinnant).
pub fn yyyymmdd(days_since_epoch: i64) -> String {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}")
}

/// Why an install or an uninstall failed, in words the player can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailCause {
    /// Windows refused access (ERROR_ACCESS_DENIED): a protected folder, an antivirus.
    Denied,
    /// A file is held by another program (ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION): a launcher still running.
    InUse,
    /// ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL.
    DiskFull,
    /// An older test install still in production's place ([`OLD_TEST_INSTALL`]).
    OldTestInstall,
    Other,
}

/// The start of setup's refusal while an older test install (1.0.0-test.10 and older, in production's place) has not
/// moved to the test build's own place yet (`crate::testsplit_win`): production would take its data over, a test
/// setup would make a second install beside it.
pub const OLD_TEST_INSTALL: &str = "an older test install is in production's place";

/// Whether the install in `dir` (production's place) is an older test install that has not moved yet: its record says
/// the test channel or its program is a test build, and no switch was committed there.
pub fn is_old_test_install(dir: &Path) -> bool {
    let exe = dir.join(EXE);
    if !exe.is_file() || dir.join(crate::testsplit_win::MOVED).is_file() {
        return false;
    }
    let record = std::fs::read_to_string(dir.join(RECORD)).unwrap_or_default();
    match pgl_core::testsplit::exe_identity(&exe) {
        Some(c) => c == pgl_core::identity::TEST.channel,
        None => record_channel(&record) == Some(Channel::Test),
    }
}

/// The cause of a failure from its text: the `(os error N)` std writes after the system's (localized) message, or the
/// HRESULT a registry call reports (`0x80070005`). The numbers are the same in every language.
pub fn fail_cause(error: &str) -> FailCause {
    if error.starts_with(OLD_TEST_INSTALL) {
        return FailCause::OldTestInstall;
    }
    let code = error.rsplit_once("(os error ").and_then(|(_, rest)| {
        rest.split(')')
            .next()
            .and_then(|n| n.trim().parse::<i64>().ok())
    });
    let hresult = |n: u32| {
        error
            .to_ascii_lowercase()
            .contains(&format!("0x8007{n:04x}"))
    };
    match code {
        Some(5) => FailCause::Denied,
        Some(32 | 33) => FailCause::InUse,
        Some(39 | 112) => FailCause::DiskFull,
        _ if hresult(5) => FailCause::Denied,
        _ if hresult(32) || hresult(33) => FailCause::InUse,
        _ if hresult(39) || hresult(112) => FailCause::DiskFull,
        _ => FailCause::Other,
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;

    #[test]
    fn an_older_test_install_in_production_s_place_is_known() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let rec = |c: &str| {
            std::fs::write(
                dir.join(RECORD),
                record_text(Channel::from_code(c).unwrap(), "1"),
            )
            .unwrap()
        };
        assert!(!is_old_test_install(dir), "nothing installed");
        // 1.0.0-test.10: no mark, the record says test.
        std::fs::write(dir.join(EXE), b"MZ old").unwrap();
        rec("test");
        assert!(is_old_test_install(dir));
        rec("stable");
        assert!(!is_old_test_install(dir), "an older production install");
        // test.11 swapped in (its mark), whatever the record says; production's mark never.
        std::fs::write(dir.join(EXE), b"MZ pgl-identity-is-test").unwrap();
        assert!(is_old_test_install(dir));
        std::fs::write(dir.join(EXE), b"MZ pgl-identity-is-stable").unwrap();
        rec("test");
        assert!(!is_old_test_install(dir));
        // Moved already (switch committed): the clean-up's business, not setup's.
        std::fs::write(dir.join(EXE), b"MZ pgl-identity-is-test").unwrap();
        std::fs::write(dir.join(crate::testsplit_win::MOVED), b"").unwrap();
        assert!(!is_old_test_install(dir));
        assert_eq!(
            fail_cause(&format!("{OLD_TEST_INSTALL}: C:\\x")),
            FailCause::OldTestInstall
        );
    }

    #[test]
    fn the_names_follow_the_identity() {
        let id = crate::IDENTITY;
        assert_eq!(PRODUCT, id.name);
        assert_eq!(SHORTCUT, format!("{}.lnk", id.windows_dir));
        assert!(UNINSTALL_KEY.ends_with(&format!(r"\{}", id.uninstall_key)));
        assert!(STABLE_UNINSTALL_KEY.ends_with(r"\PlayergencyLauncher"));
        assert_eq!(
            STABLE_SHORTCUT,
            format!("{}.lnk", pgl_core::identity::STABLE.windows_dir)
        );
        assert_eq!(
            default_dir(Path::new(r"C:\L")),
            Path::new(r"C:\L").join("Programs").join(id.windows_dir)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_names_its_cause_in_any_language() {
        let at = r"copy C:\Users\gracz\AppData\Local\Programs\Playergency Launcher\playergency-launcher.exe";
        assert_eq!(
            fail_cause(&format!("{at}: Odmowa dostępu. (os error 5)")),
            FailCause::Denied
        );
        assert_eq!(
            fail_cause(&format!(
                "{at}: The process cannot access the file because it is being used by another process. (os error 32)"
            )),
            FailCause::InUse
        );
        assert_eq!(
            fail_cause(&format!("{at}: Za mało miejsca na dysku. (os error 112)")),
            FailCause::DiskFull
        );
        assert_eq!(
            fail_cause("registry: Odmowa dostępu. (0x80070005)"),
            FailCause::Denied
        );
        assert_eq!(fail_cause("registry: (0x80070070)"), FailCause::DiskFull);
        assert_eq!(fail_cause(&format!("{at}: (os error 2)")), FailCause::Other);
        assert_eq!(fail_cause("payload: wrong size"), FailCause::Other);
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_download_name_starts_the_installer_only_without_arguments_and_without_a_record() {
        // A bare file name: a Windows path's backslashes are not separators when the tests run on Linux.
        let exe = Path::new("Playergency-Launcher-Setup-0.1.1 (1).exe");
        assert_eq!(
            invocation(&[], exe, false),
            Ok(Some(Invocation::Setup(SetupArgs::default())))
        );
        // An installed copy is never the installer by its name.
        assert_eq!(invocation(&[], exe, true), Ok(None));
        // Any launcher argument goes to the launcher: the updater's preflight runs `--version` on a staged file.
        assert_eq!(invocation(&s(&["--version"]), exe, false), Ok(None));
        assert_eq!(invocation(&s(&["--handover-probe"]), exe, false), Ok(None));
        // The program's own names and the rig's builds are the launcher.
        for name in [
            r"C:\p\playergency-launcher.exe",
            r"C:\pgl\src\target\rig-authmock\release\playergency-launcher.exe",
            r"C:\x\.update\staging\0.1.2",
            r"C:\x\setup.exe",
            r"C:\x\my-playergency-launcher-setup.exe",
        ] {
            assert_eq!(invocation(&[], Path::new(name), false), Ok(None), "{name}");
        }
        for name in [
            "playergency-launcher-setup",
            "Playergency Launcher Setup 0.2.0",
            "PLAYERGENCY_LAUNCHER_SETUP",
        ] {
            assert!(is_setup_name(name), "{name}");
        }
    }

    #[test]
    fn explicit_flags_decide_first() {
        let exe = Path::new(r"C:\p\playergency-launcher.exe");
        let got = invocation(
            &s(&[
                "--setup",
                "--silent",
                "--dir",
                r"D:\Games",
                "--no-desktop-shortcut",
                "--channel",
                "test",
                "--launch",
            ]),
            exe,
            true,
        );
        assert_eq!(
            got,
            Ok(Some(Invocation::Setup(SetupArgs {
                silent: true,
                dir: Some(PathBuf::from(r"D:\Games")),
                desktop: Some(false),
                channel: Some(Channel::Test),
                launch: true,
                ..Default::default()
            })))
        );
        assert_eq!(
            invocation(&s(&["--uninstall", "--silent", "--remove-data"]), exe, true),
            Ok(Some(Invocation::Uninstall(UninstallArgs {
                silent: true,
                remove_data: true,
                ..Default::default()
            })))
        );
        assert!(invocation(&s(&["--setup", "--bogus"]), exe, true).is_err());
        assert!(invocation(&s(&["--setup", "--dir"]), exe, true).is_err());
        assert!(invocation(&s(&["--setup", "--channel", "beta"]), exe, true).is_err());
    }

    #[test]
    fn the_place_is_the_products_own_folder() {
        let local = Path::new(r"C:\Users\a\AppData\Local");
        // The build's own folder name: „Playergency Launcher”, the test build's „Playergency Launcher Test”.
        assert_eq!(default_dir(local), local.join("Programs").join(PROGRAM_DIR));
        assert_eq!(
            chosen_dir(Path::new("/d/Games")),
            Path::new("/d/Games").join(PROGRAM_DIR)
        );
        let own = PathBuf::from(format!("/d/{}", PROGRAM_DIR.to_lowercase()));
        assert_eq!(chosen_dir(&own), own);
    }

    #[test]
    fn setup_upgrades_repairs_and_refuses_a_downgrade() {
        let v = |s: &str| s.parse::<Version>().unwrap();
        assert_eq!(decide(&v("0.1.1"), None), Action::Install);
        assert_eq!(
            decide(&v("0.1.1"), Some(&v("0.1.1-test.25"))),
            Action::Upgrade {
                from: v("0.1.1-test.25")
            }
        );
        assert_eq!(decide(&v("0.1.1"), Some(&v("0.1.1"))), Action::Repair);
        assert_eq!(
            decide(&v("0.1.1-test.3"), Some(&v("0.1.1"))),
            Action::Newer {
                installed: v("0.1.1")
            }
        );
    }

    #[test]
    fn the_record_is_what_the_updater_reads() {
        let text = record_text(Channel::Test, "0.1.2");
        assert!(record_is_own(&text));
        assert_eq!(record_channel(&text), Some(Channel::Test));
        assert!(!record_is_own("kind = \"package\""));
        assert!(!record_is_own("not toml ["));
    }

    #[test]
    fn the_entry_names_the_program_and_its_commands() {
        let dir = Path::new(r"C:\P\Playergency Launcher");
        let values = entry_values(dir, "0.1.2", 40 * 1024 * 1024 + 1, "20261204");
        let get = |k: &str| values.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        assert_eq!(get("DisplayName"), Some(Value::Str(PRODUCT.into())));
        assert_eq!(get("Publisher"), Some(Value::Str(PUBLISHER.into())));
        assert_eq!(get("EstimatedSize"), Some(Value::Dword(40 * 1024 + 1)));
        let exe = dir.join(EXE).display().to_string();
        assert_eq!(
            get("UninstallString"),
            Some(Value::Str(format!("\"{exe}\" --uninstall")))
        );
        assert_eq!(
            get("ModifyPath"),
            Some(Value::Str(format!("\"{exe}\" --setup")))
        );
        assert_eq!(get("DisplayIcon"), Some(Value::Str(format!("\"{exe}\",0"))));
    }

    #[test]
    fn data_is_deleted_only_from_a_folder_of_its_own() {
        let data = Path::new("/c/Users/a/AppData/Local/Playergency Launcher");
        assert!(
            data_removable(
                data,
                Path::new("/c/Users/a/AppData/Local/Programs/Playergency Launcher"),
                None
            )
            .is_ok()
        );
        assert!(data_removable(Path::new("/c"), Path::new("/d/x"), None).is_err());
        assert!(data_removable(data, &data.join("bin/x"), None).is_err());
        assert!(
            data_removable(
                Path::new("/c/Users/a"),
                Path::new("/d/x"),
                Some(Path::new("/c/Users/a"))
            )
            .is_err()
        );
        // The install folder may be the data folder itself (a player's pick): the program's files go by their list.
        assert!(data_removable(data, data, None).is_ok());
    }

    #[test]
    fn polish_windows_gets_polish_everything_else_english() {
        assert_eq!(lang_of(&s(&["pl-PL"])), Lang::Pl);
        assert_eq!(lang_of(&s(&["en-US", "pl-PL"])), Lang::En);
        assert_eq!(lang_of(&s(&["de-DE"])), Lang::En);
        assert_eq!(lang_of(&[]), Lang::Pl);
    }

    #[test]
    fn dates_and_sizes() {
        assert_eq!(yyyymmdd(0), "19700101");
        assert_eq!(yyyymmdd(20_791), "20261204");
        assert_eq!(yyyymmdd(11_015), "20000228");
        assert_eq!(yyyymmdd(11_016), "20000229");
        assert_eq!(size_kb(1), 1);
        assert_eq!(shown_size(48 * 1024 * 1024 - 5), "48\u{a0}MB");
    }
}
