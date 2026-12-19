//! How this copy was installed, which decides who updates it, and the release channels.

use std::path::Path;

/// Who updates this copy of the launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// Inside a Flatpak: the Flatpak portal (stage 4b; until then "not available yet").
    Flatpak,
    /// A distribution package (under `/usr`, e.g. the AUR's): only "a new version is available"; the package
    /// manager installs it.
    Package,
    /// Our install script's copy in the data folder (`install.toml` says `kind = "own"`): our own updater.
    Own,
    /// Anything else (a build run from its target folder, the rig, a copy in Downloads): no updates.
    Unmanaged,
}

/// What [`detect`] reads, injectable for tests.
pub struct Probe<'a> {
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub exists: &'a dyn Fn(&Path) -> bool,
    /// The running binary (canonical).
    pub exe: &'a Path,
    /// Where our install script puts the binary (canonical when it exists).
    pub own_bin: &'a Path,
    /// The install record's `kind`, if the record exists and can be read.
    pub record_kind: Option<&'a str>,
}

/// Flatpak first (`/.flatpak-info`, `FLATPAK_ID`), then a package (a binary under `/usr`), then our own install
/// (the binary is the data folder's copy and the install record says `own`), else unmanaged.
pub fn detect(p: &Probe<'_>) -> InstallKind {
    if (p.exists)(Path::new("/.flatpak-info"))
        || (p.env)("FLATPAK_ID").is_some_and(|v| !v.is_empty())
    {
        return InstallKind::Flatpak;
    }
    if p.exe.starts_with("/usr") {
        return InstallKind::Package;
    }
    if p.exe == p.own_bin && p.record_kind == Some("own") {
        return InstallKind::Own;
    }
    InstallKind::Unmanaged
}

/// A release channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    #[default]
    Stable,
    Test,
}

impl Channel {
    pub fn code(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Test => "test",
        }
    }

    pub fn from_code(code: &str) -> Option<Channel> {
        match code.trim() {
            "stable" => Some(Channel::Stable),
            "test" => Some(Channel::Test),
            _ => None,
        }
    }
}

/// When updates are installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// „Pytaj”: the banner offers it.
    #[default]
    Ask,
    /// „Automatycznie”: downloaded and installed in the background; the new version runs from the next start.
    Auto,
    /// „Tylko ręcznie”: only „Sprawdź aktualizacje” in Settings.
    Manual,
}

impl Mode {
    pub fn code(self) -> &'static str {
        match self {
            Mode::Ask => "ask",
            Mode::Auto => "auto",
            Mode::Manual => "manual",
        }
    }

    pub fn from_code(code: &str) -> Option<Mode> {
        match code.trim() {
            "ask" => Some(Mode::Ask),
            "auto" => Some(Mode::Auto),
            "manual" => Some(Mode::Manual),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn kind(
        env: &[(&str, &str)],
        flatpak_info: bool,
        exe: &str,
        record: Option<&str>,
    ) -> InstallKind {
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let lookup = move |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let exists = move |p: &Path| flatpak_info && p == Path::new("/.flatpak-info");
        let own =
            PathBuf::from("/home/u/.local/share/playergency-launcher/bin/playergency-launcher");
        detect(&Probe {
            env: &lookup,
            exists: &exists,
            exe: Path::new(exe),
            own_bin: &own,
            record_kind: record,
        })
    }

    #[test]
    fn detects_who_updates_this_copy() {
        let own = "/home/u/.local/share/playergency-launcher/bin/playergency-launcher";
        assert_eq!(kind(&[], false, own, Some("own")), InstallKind::Own);
        // Inside a Flatpak, whatever the path says.
        assert_eq!(kind(&[], true, own, Some("own")), InstallKind::Flatpak);
        assert_eq!(
            kind(
                &[("FLATPAK_ID", "com.playergency.Launcher")],
                false,
                "/app/bin/x",
                None
            ),
            InstallKind::Flatpak
        );
        assert_eq!(
            kind(&[("FLATPAK_ID", "")], false, "/app/bin/x", None),
            InstallKind::Unmanaged
        );
        assert_eq!(
            kind(&[], false, "/usr/bin/playergency-launcher", None),
            InstallKind::Package
        );
        // The data folder's copy without the install record (install-dev.sh, the Steam self-install): unmanaged.
        assert_eq!(kind(&[], false, own, None), InstallKind::Unmanaged);
        assert_eq!(kind(&[], false, own, Some("dev")), InstallKind::Unmanaged);
        // A build run from its target folder, even with a record.
        assert_eq!(
            kind(
                &[],
                false,
                "/home/u/src/target/release/playergency-launcher",
                Some("own")
            ),
            InstallKind::Unmanaged
        );
    }

    #[test]
    fn codes_round_trip() {
        for c in [Channel::Stable, Channel::Test] {
            assert_eq!(Channel::from_code(c.code()), Some(c));
        }
        for m in [Mode::Ask, Mode::Auto, Mode::Manual] {
            assert_eq!(Mode::from_code(m.code()), Some(m));
        }
        assert_eq!(Channel::from_code("beta"), None);
        assert_eq!(Mode::from_code(""), None);
    }
}
