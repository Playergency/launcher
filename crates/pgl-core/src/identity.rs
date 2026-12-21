//! Which launcher this build is: the production launcher („Playergency Launcher”, the `stable` channel) or the
//! side-by-side test build („Playergency Launcher Test”, the `test` channel).
//!
//! Chosen at BUILD time by `PGL_IDENTITY` (`stable`, the default, or `test`; scripts/release.sh sets it from the
//! channel it publishes to and refuses a binary whose identity is not its channel's), so a stable build can never pick
//! the test identity up at run time, and the other way round. Both identities are plain values, so both compile,
//! lint and are unit-tested in every build; only [`current`] picks one.
//!
//! The two never share anything on disk: their own data folder (accounts, instances, caches, config), their own menu
//! entry and window class (docks group them apart), their own Steam shortcut and artwork, on Windows their own program
//! folder, "Installed apps" entry, Start menu shortcut and AppUserModelID. The program's file name stays
//! `playergency-launcher` in both (the updater's assets, install.sh and every old updater's preflight name it so),
//! and so does the `--version` line.

/// Everything that tells one launcher from the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    /// `stable` or `test`: the release channel this build updates from, and the only one.
    pub channel: &'static str,
    /// The name the OS lists: window title, menu entry, Steam shortcut, Start menu, "Installed apps".
    pub name: &'static str,
    /// The data folder's name under `$XDG_DATA_HOME` (Linux).
    pub data_dir: &'static str,
    /// The data folder's name under `%LOCALAPPDATA%`, and the program folder's under `Programs` (Windows).
    pub windows_dir: &'static str,
    /// The Wayland app id and X11 class (`StartupWMClass`), also the menu entry's file name (`<id>.desktop`) and the
    /// icon's name.
    pub app_id: &'static str,
    /// The Windows AppUserModelID (taskbar grouping, the shortcuts').
    pub windows_aumid: &'static str,
    /// The "Installed apps" key under `HKCU\…\Uninstall`.
    pub uninstall_key: &'static str,
    /// The Flatpak app id.
    pub flatpak_id: &'static str,
}

/// The production launcher.
pub const STABLE: Identity = Identity {
    channel: "stable",
    name: "Playergency Launcher",
    data_dir: "playergency-launcher",
    windows_dir: "Playergency Launcher",
    app_id: "playergency-launcher",
    windows_aumid: "bwitek.dev.PlayergencyLauncher",
    uninstall_key: "PlayergencyLauncher",
    flatpak_id: "com.playergency.Launcher",
};

/// The test build, side by side with production.
pub const TEST: Identity = Identity {
    channel: "test",
    name: "Playergency Launcher Test",
    data_dir: "playergency-launcher-test",
    windows_dir: "Playergency Launcher Test",
    app_id: "playergency-launcher-test",
    windows_aumid: "bwitek.dev.PlayergencyLauncherTest",
    uninstall_key: "PlayergencyLauncherTest",
    flatpak_id: "com.playergency.Launcher.Test",
};

/// What `PGL_IDENTITY` at build time names; anything but `stable`, `test` or unset stops the build.
const fn from_build(value: Option<&str>) -> Identity {
    match value {
        None => STABLE,
        Some(v) => match v.as_bytes() {
            b"" | b"stable" => STABLE,
            b"test" => TEST,
            _ => panic!("PGL_IDENTITY must be `stable` or `test`"),
        },
    }
}

const CURRENT: Identity = from_build(option_env!("PGL_IDENTITY"));

/// A string only this identity's builds carry (the other literal is never compiled in): release.sh and
/// release-windows.sh look for it in a binary they cannot run (aarch64, Windows) and refuse one of the wrong identity
/// for its channel. `--identity` prints it too.
pub const MARK: &str = if CURRENT.is_test() {
    "pgl-identity-is-test"
} else {
    "pgl-identity-is-stable"
};

/// This build's identity.
pub const fn current() -> Identity {
    CURRENT
}

/// The identity a channel's builds carry.
pub fn for_channel(channel: &str) -> Option<Identity> {
    match channel {
        "stable" => Some(STABLE),
        "test" => Some(TEST),
        _ => None,
    }
}

impl Identity {
    pub const fn is_test(&self) -> bool {
        matches!(self.channel.as_bytes(), b"test")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_value_picks_one() {
        assert_eq!(from_build(None), STABLE);
        assert_eq!(from_build(Some("")), STABLE);
        assert_eq!(from_build(Some("stable")), STABLE);
        assert_eq!(from_build(Some("test")), TEST);
        assert!(std::panic::catch_unwind(|| from_build(Some("beta"))).is_err());
    }

    #[test]
    fn the_two_share_nothing() {
        let (s, t) = (STABLE, TEST);
        assert_ne!(s.name, t.name);
        assert_ne!(s.data_dir, t.data_dir);
        assert_ne!(s.app_id, t.app_id);
        assert_ne!(s.windows_dir, t.windows_dir);
        assert_ne!(s.windows_aumid, t.windows_aumid);
        assert_ne!(s.uninstall_key, t.uninstall_key);
        assert_ne!(s.flatpak_id, t.flatpak_id);
        assert!(!s.is_test() && t.is_test());
        assert_eq!(for_channel("test"), Some(TEST));
        assert_eq!(for_channel("stable"), Some(STABLE));
        assert_eq!(for_channel("beta"), None);
        // A test and dev build is the production identity unless the release asks otherwise.
        if option_env!("PGL_IDENTITY").is_none() {
            assert_eq!(current(), STABLE);
        }
    }
}
